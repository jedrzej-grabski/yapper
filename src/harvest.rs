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
const MAX_PROMPTS_PER_SESSION: usize = 40;

#[derive(Debug, Clone)]
pub struct Session {
    pub project: String,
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
}

impl Digest {
    pub fn prompt_count(&self) -> usize {
        self.sessions.iter().map(|s| s.prompts.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.sessions.is_empty()
    }
}

#[derive(Deserialize)]
struct Origin {
    kind: Option<String>,
}

#[derive(Deserialize)]
struct Message {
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

/// Collects every session that saw a human prompt on `date`.
pub fn harvest(projects_dir: &Path, date: NaiveDate) -> Result<Digest> {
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
            if let Some(session) = read_session(&path, date) {
                digest.sessions.push(session);
            }
        }
    }

    digest.sessions.sort_by_key(|session| session.first_at);
    Ok(digest)
}

pub fn harvest_default(date: NaiveDate) -> Result<Digest> {
    harvest(&paths::default_claude_projects_dir()?, date)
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
                if at.date_naive() != date {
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
        project: project_label(cwd.as_deref(), path),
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

fn extract_text(message: Message) -> Option<String> {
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
fn clean(raw: &str) -> String {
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
    if let Some(cwd) = cwd.filter(|c| !c.is_empty()) {
        let path = Path::new(cwd);
        let display = paths::abbreviate(path);
        let trimmed = display
            .strip_prefix("~/")
            .unwrap_or(&display)
            .trim_start_matches('/');
        let without_root = trimmed
            .strip_prefix("Repositories/")
            .or_else(|| trimmed.strip_prefix("repos/"))
            .or_else(|| trimmed.strip_prefix("src/"))
            .unwrap_or(trimmed);
        if !without_root.is_empty() {
            return without_root.to_string();
        }
        return display;
    }
    // No cwd recorded: fall back to the slugified directory name.
    transcript
        .parent()
        .and_then(|dir| dir.file_name())
        .map(|name| name.to_string_lossy().trim_start_matches('-').to_string())
        .unwrap_or_else(|| "unknown".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn shortens_repository_paths() {
        let label = project_label(Some("/Users/jed/Repositories/Delve/platform"), Path::new("/tmp/x.jsonl"));
        assert_eq!(label, "Delve/platform");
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
