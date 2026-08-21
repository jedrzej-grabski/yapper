//! Reads Claude Code transcripts and distils them into a top-level digest of a
//! single day: what you asked for, in which repo, on which branch.
//!
//! Transcripts live at `~/.claude/projects/<slugified-cwd>/<session-uuid>.jsonl`,
//! one JSON object per line. Only a few line shapes matter here:
//!
//! - `type: "user"` with `origin.kind == "human"` — a prompt you actually typed.
//!   Everything else under `type: "user"` is tool output, hook noise or task
//!   notifications, which would drown the signal.
//! - `type: "ai-title"` — Claude Code's own one-line title for the session.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::Deserialize;

use crate::paths;

/// Long prompts get clipped; a digest is meant to convey intent, not replay it.
const MAX_PROMPT_CHARS: usize = 600;
/// Guards against one runaway session dominating the whole summary.
pub(crate) const MAX_PROMPTS_PER_SESSION: usize = 40;

/// Where a session came from. The two read differently — a Claude Code session is
/// scoped to a repo and branch, a Claude Desktop one usually is not — so a brief
/// should not treat them alike.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ClaudeCode,
    ClaudeDesktop,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Session {
    pub source: Source,
    pub project: String,
    /// The raw working directory, kept so a filter can be applied to it.
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub title: Option<String>,
    pub prompts: Vec<String>,
    pub first_at: DateTime<Local>,
}

#[derive(Debug, Clone, Default)]
pub struct Digest {
    pub sessions: Vec<Session>,
    /// Transcript files opened after the mtime prefilter, for the status line.
    pub files_scanned: usize,
    /// Sessions that had prompts on the day but sat outside the repo filter.
    pub filtered_out: usize,
}

impl Digest {
    pub fn prompt_count(&self) -> usize {
        self.sessions.iter().map(|s| s.prompts.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }

    pub fn sessions_from(&self, source: Source) -> impl Iterator<Item = &Session> {
        self.sessions
            .iter()
            .filter(move |session| session.source == source)
    }

    /// Folds another harvest of the same day into this one, keeping the combined
    /// sessions in the time order the rest of the app relies on.
    pub fn absorb(&mut self, other: Digest) {
        self.sessions.extend(other.sessions);
        self.files_scanned += other.files_scanned;
        self.filtered_out += other.filtered_out;
        self.sessions.sort_by_key(|session| session.first_at);
    }
}

/// Everything yapper can read for one day: Claude Code transcripts and Claude
/// Desktop agent-mode sessions, folded into a single digest.
pub fn everything(
    projects_dir: &Path,
    desktop_dir: &Path,
    date: NaiveDate,
    filter: &Filter,
) -> Result<Digest> {
    let mut digest = harvest(projects_dir, date, filter)?;
    digest.absorb(crate::desktop::harvest(desktop_dir, date, filter)?);
    Ok(digest)
}

/// Restricts the harvest to chosen repositories, so unrelated work — side
/// projects, dotfiles, whatever else you opened that day — stays out of a work
/// summary.
///
/// A pattern matches on whole path components rather than a raw substring: `Delve`
/// matches `~/Repositories/Delve/platform` but never `~/src/Delvers`. Patterns
/// with a slash must match consecutively, so `Delve/platform` accepts that subtree
/// and rejects `Delve/ai`.
#[derive(Debug, Clone, Default)]
pub struct Filter {
    patterns: Vec<Vec<String>>,
}

impl Filter {
    pub fn new<I, S>(patterns: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let patterns = patterns
            .into_iter()
            .map(|pattern| {
                pattern
                    .as_ref()
                    .split('/')
                    .filter(|part| !part.is_empty())
                    .map(|part| part.to_lowercase())
                    .collect::<Vec<_>>()
            })
            .filter(|parts: &Vec<String>| !parts.is_empty())
            .collect();
        Self { patterns }
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// A session with no recorded working directory cannot be placed, so once a
    /// filter is set it is excluded rather than guessed at.
    pub fn accepts(&self, cwd: Option<&str>) -> bool {
        if self.is_empty() {
            return true;
        }
        let Some(cwd) = cwd.filter(|cwd| !cwd.is_empty()) else {
            return false;
        };
        let components: Vec<String> = Path::new(cwd)
            .components()
            .filter_map(|part| match part {
                std::path::Component::Normal(part) => {
                    Some(part.to_string_lossy().to_lowercase())
                }
                _ => None,
            })
            .collect();
        self.patterns
            .iter()
            .any(|pattern| contains_run(&components, pattern))
    }
}

fn contains_run(haystack: &[String], needle: &[String]) -> bool {
    if needle.len() > haystack.len() {
        return false;
    }
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

#[derive(Deserialize)]
struct Origin {
    kind: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Message {
    content: Option<Content>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Blocks(Vec<Block>),
}

#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: Option<String>,
    text: Option<String>,
}

#[derive(Deserialize)]
struct Record {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    origin: Option<Origin>,
    message: Option<Message>,
    cwd: Option<String>,
    #[serde(rename = "gitBranch")]
    git_branch: Option<String>,
    #[serde(rename = "aiTitle")]
    ai_title: Option<String>,
    #[serde(rename = "isSidechain")]
    is_sidechain: Option<bool>,
}

/// Collects every session that saw a human prompt on `date`, keeping only those
/// the filter accepts.
pub fn harvest(projects_dir: &Path, date: NaiveDate, filter: &Filter) -> Result<Digest> {
    let cutoff = day_start(date);
    let mut digest = Digest::default();

    let project_dirs = match fs::read_dir(projects_dir) {
        Ok(entries) => entries,
        // No transcripts at all is a perfectly good answer, not an error.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(digest),
        Err(err) => {
            return Err(err).with_context(|| format!("reading {}", projects_dir.display()));
        }
    };

    for project in project_dirs.flatten() {
        if !project.path().is_dir() {
            continue;
        }
        let Ok(files) = fs::read_dir(project.path()) else {
            continue;
        };
        for file in files.flatten() {
            let path = file.path();
            if path.extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }
            // A transcript untouched since before the day began cannot contain
            // messages from it. This skips the overwhelming majority of files.
            if !touched_since(&file, cutoff) {
                continue;
            }
            digest.files_scanned += 1;
            match read_session(&path, date) {
                Some(session) if filter.accepts(session.cwd.as_deref()) => {
                    digest.sessions.push(session)
                }
                Some(_) => digest.filtered_out += 1,
                None => {}
            }
        }
    }

    digest.sessions.sort_by_key(|session| session.first_at);
    Ok(digest)
}

fn day_start(date: NaiveDate) -> Option<SystemTime> {
    let local = date.and_hms_opt(0, 0, 0)?;
    let stamp = Local.from_local_datetime(&local).earliest()?.timestamp();
    u64::try_from(stamp)
        .ok()
        .map(|secs| UNIX_EPOCH + Duration::from_secs(secs))
}

fn touched_since(entry: &fs::DirEntry, cutoff: Option<SystemTime>) -> bool {
    let Some(cutoff) = cutoff else {
        return true;
    };
    match entry.metadata().and_then(|meta| meta.modified()) {
        Ok(modified) => modified >= cutoff,
        // If the filesystem will not say, read it rather than silently drop it.
        Err(_) => true,
    }
}

fn read_session(path: &Path, date: NaiveDate) -> Option<Session> {
    let file = fs::File::open(path).ok()?;
    let reader = BufReader::new(file);

    let mut title = None;
    let mut cwd = None;
    let mut branch = None;
    let mut first_at: Option<DateTime<Local>> = None;
    let mut prompts: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<Record>(&line) else {
            continue;
        };

        match record.kind.as_deref() {
            Some("ai-title") => {
                // Later titles supersede earlier ones as the session evolves.
                if let Some(text) = record.ai_title.filter(|t| !t.trim().is_empty()) {
                    title = Some(text);
                }
            }
            Some("user") => {
                if record.is_sidechain.unwrap_or(false) {
                    continue;
                }
                if record.origin.and_then(|o| o.kind).as_deref() != Some("human") {
                    continue;
                }
                let Some(at) = record.timestamp.as_deref().and_then(parse_timestamp) else {
                    continue;
                };
                // Workdays, not calendar days: a prompt at 00:12 belongs to the
                // evening's session it was part of.
                if crate::day::workday(at) != date {
                    continue;
                }
                let Some(text) = record.message.and_then(extract_text) else {
                    continue;
                };
                let text = clean(&text);
                if text.is_empty() || !seen.insert(text.clone()) {
                    continue;
                }
                if first_at.is_none_or(|earliest| at < earliest) {
                    first_at = Some(at);
                }
                if cwd.is_none() {
                    cwd = record.cwd;
                }
                if branch.is_none() {
                    branch = record.git_branch.filter(|b| !b.is_empty() && b != "HEAD");
                }
                if prompts.len() < MAX_PROMPTS_PER_SESSION {
                    prompts.push(text);
                }
            }
            _ => {}
        }
    }

    if prompts.is_empty() {
        return None;
    }

    Some(Session {
        source: Source::ClaudeCode,
        project: project_label(cwd.as_deref(), path),
        cwd,
        branch,
        title,
        prompts,
        first_at: first_at?,
    })
}

fn parse_timestamp(raw: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.with_timezone(&Local))
}

/// Message content arrives either as a bare string or as typed blocks. Anything
/// that is not text — tool results, images — contributes nothing.
pub(crate) fn extract_text(message: Message) -> Option<String> {
    match message.content? {
        Content::Text(text) => Some(text),
        Content::Blocks(blocks) => {
            let joined = blocks
                .into_iter()
                .filter(|block| block.kind.as_deref().is_none_or(|kind| kind == "text"))
                .filter_map(|block| block.text)
                .collect::<Vec<_>>()
                .join("\n");
            Some(joined)
        }
    }
}

/// Strips the machinery Claude Code wraps around prompts, then collapses the
/// result to a single readable line.
pub(crate) fn clean(raw: &str) -> String {
    let mut text = raw.to_string();
    for tag in [
        "system-reminder",
        "command-name",
        "command-message",
        "command-args",
        "local-command-stdout",
        "local-command-stderr",
    ] {
        text = strip_tag(&text, tag);
    }
    let collapsed = text.split_whitespace().collect::<Vec<_>>().join(" ");
    truncate(&collapsed, MAX_PROMPT_CHARS)
}

fn strip_tag(text: &str, tag: &str) -> String {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find(&open) {
        out.push_str(&rest[..start]);
        let after = &rest[start + open.len()..];
        match after.find(&close) {
            Some(end) => rest = &after[end + close.len()..],
            // Unterminated tag: drop the remainder, it is all machinery.
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

fn truncate(text: &str, limit: usize) -> String {
    if text.chars().count() <= limit {
        return text.to_string();
    }
    let clipped: String = text.chars().take(limit).collect();
    // Prefer a word boundary so the clip does not land mid-token.
    let trimmed = match clipped.rsplit_once(' ') {
        Some((head, _)) if head.chars().count() > limit / 2 => head.to_string(),
        _ => clipped,
    };
    format!("{}…", trimmed.trim_end())
}

/// Turns a working directory into something worth reading in a summary:
/// `/Users/jed/Repositories/Delve/platform` becomes `Delve/platform`.
fn project_label(cwd: Option<&str>, transcript: &Path) -> String {
    if let Some(label) = cwd.and_then(label_cwd) {
        return label;
    }
    // No cwd recorded: fall back to the slugified directory name.
    transcript
        .parent()
        .and_then(|dir| dir.file_name())
        .map(|name| name.to_string_lossy().trim_start_matches('-').to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

/// Turns a working directory into a short label, or `None` when there is nothing
/// to work from. Shared with the Claude Desktop harvest so both read alike.
pub(crate) fn label_cwd(cwd: &str) -> Option<String> {
    if cwd.is_empty() {
        return None;
    }
    let display = paths::abbreviate(Path::new(cwd));
    let trimmed = display
        .strip_prefix("~/")
        .unwrap_or(&display)
        .trim_start_matches('/');
    let without_root = trimmed
        .strip_prefix("Repositories/")
        .or_else(|| trimmed.strip_prefix("repos/"))
        .or_else(|| trimmed.strip_prefix("src/"))
        .unwrap_or(trimmed);
    if without_root.is_empty() {
        return Some(display);
    }
    Some(without_root.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Timelike;

    #[test]
    fn strips_wrapped_machinery() {
        let raw = "real ask <system-reminder>ignore me</system-reminder> continues";
        assert_eq!(clean(raw), "real ask continues");
    }

    #[test]
    fn drops_unterminated_tags() {
        assert_eq!(clean("keep this <system-reminder>and lose the rest"), "keep this");
    }

    #[test]
    fn collapses_whitespace() {
        assert_eq!(clean("a\n\n  b\tc"), "a b c");
    }

    #[test]
    fn truncates_on_a_word_boundary() {
        let text = "alpha beta gamma delta epsilon";
        let out = truncate(text, 20);
        assert!(out.ends_with('…'), "{out}");
        assert!(!out.contains("epsilon"), "{out}");
    }

    #[test]
    fn keeps_short_text_intact() {
        assert_eq!(truncate("short", 20), "short");
    }

    /// Built from the real home directory rather than a literal, since the label
    /// is produced by collapsing `$HOME` — a hardcoded path only passes on the
    /// machine it was written on.
    #[test]
    fn shortens_repository_paths() {
        let home = directories::BaseDirs::new()
            .expect("a home directory")
            .home_dir()
            .to_path_buf();
        let cwd = home.join("Repositories").join("Delve").join("platform");
        let label = project_label(cwd.to_str(), Path::new("/tmp/x.jsonl"));
        assert_eq!(label, "Delve/platform");
    }

    /// Paths outside home keep their shape, minus the leading slash — the label is
    /// a heading in a summary, not something to paste back into a shell.
    #[test]
    fn keeps_paths_outside_home_recognisable() {
        let label = project_label(Some("/opt/work/service"), Path::new("/tmp/x.jsonl"));
        assert_eq!(label, "opt/work/service");
    }

    #[test]
    fn falls_back_to_the_transcript_directory_without_a_cwd() {
        let label = project_label(None, Path::new("/p/-Users-jed-Repositories-Delve/s.jsonl"));
        assert_eq!(label, "Users-jed-Repositories-Delve");
    }

    #[test]
    fn an_empty_filter_accepts_everything() {
        let filter = Filter::new(Vec::<String>::new());
        assert!(filter.is_empty());
        assert!(filter.accepts(Some("/anywhere/at/all")));
        assert!(filter.accepts(None));
    }

    #[test]
    fn a_filter_matches_whole_path_components() {
        let filter = Filter::new(["Delve"]);
        assert!(filter.accepts(Some("/Users/jed/Repositories/Delve")));
        assert!(filter.accepts(Some("/Users/jed/Repositories/Delve/platform")));
        assert!(filter.accepts(Some(
            "/Users/jed/Repositories/Delve/platform/.claude/worktrees/rbac-integration"
        )));
        assert!(!filter.accepts(Some("/Users/jed/Repositories/Thesis/declivity")));
        // A substring match would wrongly accept these.
        assert!(!filter.accepts(Some("/Users/jed/src/Delvers")));
        assert!(!filter.accepts(Some("/Users/jed/Delve-notes")));
    }

    #[test]
    fn a_slashed_filter_must_match_consecutively() {
        let filter = Filter::new(["Delve/platform"]);
        assert!(filter.accepts(Some("/Users/jed/Repositories/Delve/platform/apps/api")));
        assert!(!filter.accepts(Some("/Users/jed/Repositories/Delve/ai")));
        assert!(!filter.accepts(Some("/Users/jed/platform/Delve")));
    }

    #[test]
    fn filters_are_case_insensitive_and_tolerate_stray_slashes() {
        let filter = Filter::new(["/delve/PLATFORM/"]);
        assert!(filter.accepts(Some("/Users/jed/Repositories/Delve/platform")));
    }

    #[test]
    fn any_filter_matching_is_enough() {
        let filter = Filter::new(["Delve", "Thesis"]);
        assert!(filter.accepts(Some("/Users/jed/Repositories/Delve/ai")));
        assert!(filter.accepts(Some("/Users/jed/Repositories/Thesis/declivity")));
        assert!(!filter.accepts(Some("/Users/jed/Repositories/yapper")));
    }

    #[test]
    fn a_session_with_no_cwd_is_excluded_once_a_filter_is_set() {
        // It cannot be placed, so guessing would risk leaking unrelated work.
        assert!(!Filter::new(["Delve"]).accepts(None));
        assert!(!Filter::new(["Delve"]).accepts(Some("")));
    }

    fn at(hour: u32, source: Source) -> Session {
        Session {
            source,
            project: source.label().to_string(),
            cwd: None,
            branch: None,
            title: None,
            prompts: vec!["a prompt".to_string()],
            first_at: Local
                .with_ymd_and_hms(2026, 8, 5, hour, 0, 0)
                .single()
                .expect("a real local time"),
        }
    }

    /// The two harvests are read separately but the day is one timeline, so a
    /// desktop session at noon belongs between the morning and evening ones.
    #[test]
    fn absorbing_a_harvest_interleaves_it_by_time() {
        let mut code = Digest {
            sessions: vec![at(9, Source::ClaudeCode), at(17, Source::ClaudeCode)],
            files_scanned: 3,
            filtered_out: 1,
        };
        code.absorb(Digest {
            sessions: vec![at(12, Source::ClaudeDesktop)],
            files_scanned: 2,
            filtered_out: 4,
        });

        let hours: Vec<u32> = code
            .sessions
            .iter()
            .map(|session| session.first_at.hour())
            .collect();
        assert_eq!(hours, vec![9, 12, 17]);
        assert_eq!(code.files_scanned, 5);
        assert_eq!(code.filtered_out, 5);
        assert_eq!(code.sessions_from(Source::ClaudeDesktop).count(), 1);
        assert_eq!(code.prompt_count(), 3);
    }

    #[test]
    fn reads_blocks_as_well_as_plain_strings() {
        let message: Message =
            serde_json::from_str(r#"{"content":[{"type":"text","text":"hi"}]}"#).unwrap();
        assert_eq!(extract_text(message).as_deref(), Some("hi"));
        let message: Message = serde_json::from_str(r#"{"content":"hi"}"#).unwrap();
        assert_eq!(extract_text(message).as_deref(), Some("hi"));
    }
}
