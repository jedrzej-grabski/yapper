//! Reads Claude Desktop's agent-mode sessions.
//!
//! Ordinary Claude Desktop chats live on the server, not on disk — the app's
//! IndexedDB holds no message text at all — so there is nothing local to read for
//! those. Agent-mode sessions are different: each one gets a file and a directory
//! beside it.
//!
//! ```text
//! ~/Library/Application Support/Claude/local-agent-mode-sessions/
//!     <org>/<account>/local_<uuid>.json     — title, opening message, timestamps
//!     <org>/<account>/local_<uuid>/audit.jsonl — one line per turn
//! ```
//!
//! The JSON file on its own would yield a single prompt per session and no way to
//! tell which day a long-running one's work actually happened on. The audit log
//! beside it timestamps every turn, so the day's own prompts are read from there
//! when it exists, and the opening message is the fallback when it does not.

use std::collections::HashSet;
use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::Deserialize;

use crate::harvest::{
    Digest, Filter, MAX_PROMPTS_PER_SESSION, Message, Session, Source, clean, extract_text,
    label_cwd,
};

/// The per-session file: everything the app needs to reopen the session.
#[derive(Deserialize)]
struct Record {
    title: Option<String>,
    #[serde(rename = "initialMessage")]
    initial_message: Option<String>,
    #[serde(rename = "createdAt")]
    created_at: Option<i64>,
    #[serde(rename = "lastActivityAt")]
    last_activity_at: Option<i64>,
    /// Folders the user attached to the session — the only repo signal available.
    /// The session's own `cwd` points inside the sandbox, so it says nothing.
    #[serde(rename = "userSelectedFolders", default)]
    folders: Vec<String>,
}

/// One line of `audit.jsonl`.
#[derive(Deserialize)]
struct AuditRecord {
    #[serde(rename = "type")]
    kind: Option<String>,
    timestamp: Option<String>,
    message: Option<Message>,
    /// `desktop_app` on the turns typed into the app, absent on everything else.
    client_platform: Option<String>,
    origin: Option<AuditOrigin>,
    /// Present on the `user` lines that are really tool output.
    tool_use_result: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct AuditOrigin {
    kind: Option<String>,
}

/// What a session's audit log had to say about one day.
enum Turns {
    /// The turns typed on the day, and the earliest of them.
    Typed(Vec<String>, DateTime<Local>),
    /// The log reads fine and this day is not in it.
    Silent,
    /// No log, or nothing in it identifiable as typed — an older format.
    Unreadable,
}

/// Collects the agent-mode sessions worked on during `date`.
///
/// The filter is applied only to sessions that actually name a folder. A desktop
/// session with no folder is not repo-scoped work, so a repo filter has nothing to
/// say about it and it is kept — otherwise setting `only_repos` would silently
/// discard every desktop session, which is the overwhelmingly common case.
pub fn harvest(sessions_dir: &Path, date: NaiveDate, filter: &Filter) -> Result<Digest> {
    let mut digest = Digest::default();

    for path in session_files(sessions_dir)? {
        digest.files_scanned += 1;
        let Some((session, folders)) = read_session(&path, date) else {
            continue;
        };
        if folders.is_empty() || folders.iter().any(|dir| filter.accepts(Some(dir))) {
            digest.sessions.push(session);
        } else {
            digest.filtered_out += 1;
        }
    }

    digest.sessions.sort_by_key(|session| session.first_at);
    Ok(digest)
}

/// Sessions are two directories deep, under an organisation and an account.
fn session_files(sessions_dir: &Path) -> Result<Vec<PathBuf>> {
    let orgs = match fs::read_dir(sessions_dir) {
        Ok(entries) => entries,
        // Claude Desktop not installed, or never used in agent mode.
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => {
            return Err(err).with_context(|| format!("reading {}", sessions_dir.display()));
        }
    };

    let mut found = Vec::new();
    for org in orgs.flatten() {
        let Ok(accounts) = fs::read_dir(org.path()) else {
            continue;
        };
        for account in accounts.flatten() {
            let Ok(files) = fs::read_dir(account.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                let is_session = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| name.starts_with("local_") && name.ends_with(".json"));
                if is_session {
                    found.push(path);
                }
            }
        }
    }
    Ok(found)
}

fn read_session(path: &Path, date: NaiveDate) -> Option<(Session, Vec<String>)> {
    let raw = fs::read_to_string(path).ok()?;
    let mut record: Record = serde_json::from_str(&raw).ok()?;

    let title = record.title.take().filter(|title| !title.trim().is_empty());
    let (prompts, first_at) = match turns_on(&audit_log(path), date) {
        // The audit log knows exactly what was said and when, so a session
        // spanning several days contributes only the day's own prompts.
        Turns::Typed(prompts, first_at) => (prompts, first_at),
        // Nothing was said on this day, whatever the session file's timestamps
        // suggest — reopening a session is not work on it.
        Turns::Silent => return None,
        // Fall back to the opening message, placed by the session's timestamps.
        Turns::Unreadable => (opening_message(&record), opened_or_touched(&record, date)?),
    };

    // With neither a title nor anything said there is nothing to summarise.
    if prompts.is_empty() && title.is_none() {
        return None;
    }

    let session = Session {
        source: Source::ClaudeDesktop,
        project: project_label(&record.folders),
        cwd: record.folders.first().cloned(),
        branch: None,
        title,
        prompts,
        first_at,
    };
    Some((session, record.folders))
}

/// The audit log lives in the directory named after the session file.
fn audit_log(session_file: &Path) -> PathBuf {
    session_file.with_extension("").join("audit.jsonl")
}

/// Reads the turns typed on `date` out of a session's audit log.
fn turns_on(audit: &Path, date: NaiveDate) -> Turns {
    let Ok(file) = fs::File::open(audit) else {
        return Turns::Unreadable;
    };
    let mut prompts = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut first_at: Option<DateTime<Local>> = None;
    let mut typed_at_all = false;

    for line in BufReader::new(file).lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Ok(record) = serde_json::from_str::<AuditRecord>(&line) else {
            continue;
        };
        if !is_typed_turn(&record) {
            continue;
        }
        let Some(at) = record.timestamp.as_deref().and_then(parse_timestamp) else {
            continue;
        };
        let Some(text) = record.message.and_then(extract_text).map(|t| clean(&t)) else {
            continue;
        };
        if text.is_empty() {
            continue;
        }
        typed_at_all = true;
        // Workdays, not calendar days, so a turn at 00:12 stays with the evening.
        if crate::day::workday(at) != date {
            continue;
        }
        // Every turn is logged twice, once as submitted and once as replayed.
        if !seen.insert(text.clone()) {
            continue;
        }
        if first_at.is_none_or(|earliest| at < earliest) {
            first_at = Some(at);
        }
        if prompts.len() < MAX_PROMPTS_PER_SESSION {
            prompts.push(text);
        }
    }

    match (first_at, typed_at_all) {
        (Some(first_at), _) => Turns::Typed(prompts, first_at),
        (None, true) => Turns::Silent,
        (None, false) => Turns::Unreadable,
    }
}

/// A turn the user actually typed. The rest of the `user` lines are tool output,
/// and older logs mark neither, which is what sends those back to the fallback.
fn is_typed_turn(record: &AuditRecord) -> bool {
    if record.kind.as_deref() != Some("user") || record.tool_use_result.is_some() {
        return false;
    }
    record.client_platform.as_deref() == Some("desktop_app")
        || record.origin.as_ref().and_then(|o| o.kind.as_deref()) == Some("human")
}

/// Places a session with no usable audit log: it counts for the day if it was
/// opened then or worked on then, since a long-running one started on Monday is
/// still Tuesday's work on Tuesday.
fn opened_or_touched(record: &Record, date: NaiveDate) -> Option<DateTime<Local>> {
    let created = record.created_at.and_then(from_millis);
    let touched = record.last_activity_at.and_then(from_millis);
    let on_day = |at: &DateTime<Local>| crate::day::workday(*at) == date;

    // Order by whichever timestamp put it in this day, so it lands sensibly among
    // the day's other sessions.
    created.filter(on_day).or_else(|| touched.filter(on_day))
}

fn parse_timestamp(raw: &str) -> Option<DateTime<Local>> {
    DateTime::parse_from_rfc3339(raw)
        .ok()
        .map(|at| at.with_timezone(&Local))
}

fn from_millis(millis: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(millis).single()
}

/// The one prompt a session yields without an audit log, if it has even that.
fn opening_message(record: &Record) -> Vec<String> {
    let opening = clean(record.initial_message.as_deref().unwrap_or_default());
    if opening.is_empty() {
        return Vec::new();
    }
    vec![opening]
}

/// Desktop sessions are usually not repo-scoped, so most carry the app's name
/// rather than a project. The ones that attached a folder read like the rest.
fn project_label(folders: &[String]) -> String {
    folders
        .first()
        .and_then(|folder| label_cwd(folder))
        .unwrap_or_else(|| Source::ClaudeDesktop.label().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn account(dir: &Path) -> PathBuf {
        let nested = dir.join("org-1").join("account-1");
        fs::create_dir_all(&nested).unwrap();
        nested
    }

    fn write_session(dir: &Path, name: &str, body: &str) {
        let path = account(dir).join(name);
        let mut file = fs::File::create(path).unwrap();
        file.write_all(body.as_bytes()).unwrap();
    }

    /// Writes the audit log for the session file of the same name.
    fn write_audit(dir: &Path, session: &str, lines: &[String]) {
        let session_dir = account(dir).join(session.trim_end_matches(".json"));
        fs::create_dir_all(&session_dir).unwrap();
        let mut file = fs::File::create(session_dir.join("audit.jsonl")).unwrap();
        for line in lines {
            writeln!(file, "{line}").unwrap();
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yapper-desktop-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Epoch millis for a given local date at noon.
    fn noon(year: i32, month: u32, day: u32) -> i64 {
        at(year, month, day, 12).timestamp_millis()
    }

    fn at(year: i32, month: u32, day: u32, hour: u32) -> DateTime<Local> {
        Local
            .with_ymd_and_hms(year, month, day, hour, 0, 0)
            .single()
            .expect("a real local time")
    }

    /// An audit line as the desktop app writes it, plus the replayed copy that
    /// always follows — real logs never carry one without the other.
    fn typed(year: i32, month: u32, day: u32, hour: u32, text: &str) -> Vec<String> {
        let stamp = at(year, month, day, hour).to_rfc3339();
        vec![
            format!(
                r#"{{"type":"user","client_platform":"desktop_app","timestamp":"{stamp}","message":{{"content":{}}}}}"#,
                serde_json::to_string(text).unwrap()
            ),
            format!(
                r#"{{"type":"user","isReplay":true,"origin":{{"kind":"human"}},"timestamp":"{stamp}","message":{{"content":{}}}}}"#,
                serde_json::to_string(text).unwrap()
            ),
        ]
    }

    fn session_json(title: &str, opening: &str, created: i64, touched: i64) -> String {
        format!(
            r#"{{"title":{},"initialMessage":{},"createdAt":{created},"lastActivityAt":{touched}}}"#,
            serde_json::to_string(title).unwrap(),
            serde_json::to_string(opening).unwrap()
        )
    }

    fn date(year: i32, month: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(year, month, day).unwrap()
    }

    #[test]
    fn a_missing_directory_is_not_an_error() {
        let digest = harvest(
            Path::new("/nonexistent/claude/desktop"),
            date(2026, 8, 5),
            &Filter::default(),
        )
        .unwrap();
        assert!(digest.is_empty());
        assert_eq!(digest.files_scanned, 0);
    }

    #[test]
    fn reads_a_session_started_on_the_day() {
        let dir = scratch("started");
        write_session(
            &dir,
            "local_a.json",
            &session_json(
                "Fix the deploy",
                "prisma cannot reach the database",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert_eq!(digest.sessions.len(), 1);
        let session = &digest.sessions[0];
        assert_eq!(session.source, Source::ClaudeDesktop);
        assert_eq!(session.title.as_deref(), Some("Fix the deploy"));
        assert_eq!(session.prompts, vec!["prisma cannot reach the database"]);
        assert_eq!(session.project, "Claude Desktop");
    }

    #[test]
    fn reads_every_typed_turn_from_the_audit_log() {
        let dir = scratch("audit");
        write_session(
            &dir,
            "local_b.json",
            &session_json(
                "Server migration",
                "the site needs moving",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        let mut lines = typed(2026, 8, 5, 9, "the site needs moving");
        lines.extend(typed(2026, 8, 5, 14, "point the DNS at the new box"));
        write_audit(&dir, "local_b.json", &lines);

        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        let session = &digest.sessions[0];
        // Each turn is logged twice; the duplicate does not reach the digest.
        assert_eq!(
            session.prompts,
            vec!["the site needs moving", "point the DNS at the new box"]
        );
        assert_eq!(session.first_at, at(2026, 8, 5, 9));
    }

    #[test]
    fn a_session_spanning_days_contributes_only_that_days_turns() {
        let dir = scratch("spanning");
        write_session(
            &dir,
            "local_c.json",
            &session_json(
                "Server migration",
                "the site needs moving",
                noon(2026, 7, 24),
                noon(2026, 7, 30),
            ),
        );
        let mut lines = typed(2026, 7, 24, 21, "the site needs moving");
        lines.extend(typed(2026, 7, 30, 19, "set up the tunnel"));
        write_audit(&dir, "local_c.json", &lines);

        let first = harvest(&dir, date(2026, 7, 24), &Filter::default()).unwrap();
        assert_eq!(first.sessions[0].prompts, vec!["the site needs moving"]);
        let later = harvest(&dir, date(2026, 7, 30), &Filter::default()).unwrap();
        assert_eq!(later.sessions[0].prompts, vec!["set up the tunnel"]);
        // A day in the middle it was not touched does not count.
        let quiet = harvest(&dir, date(2026, 7, 27), &Filter::default()).unwrap();
        assert!(quiet.is_empty());
    }

    #[test]
    fn a_turn_after_midnight_belongs_to_the_evening_before() {
        let dir = scratch("rollover");
        write_session(
            &dir,
            "local_d.json",
            &session_json(
                "Late night",
                "still going",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        write_audit(
            &dir,
            "local_d.json",
            &typed(2026, 8, 6, 1, "one more thing"),
        );

        let evening = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert_eq!(evening.sessions[0].prompts, vec!["one more thing"]);
    }

    #[test]
    fn tool_output_and_replies_are_not_prompts() {
        let dir = scratch("machinery");
        write_session(
            &dir,
            "local_e.json",
            &session_json(
                "Deploy",
                "check the logs",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        let stamp = at(2026, 8, 5, 10).to_rfc3339();
        let mut lines = typed(2026, 8, 5, 10, "check the logs");
        lines.push(format!(
            r#"{{"type":"user","timestamp":"{stamp}","tool_use_result":{{"ok":true}},"message":{{"content":[{{"type":"tool_result","text":"exit 0"}}]}}}}"#
        ));
        lines.push(format!(
            r#"{{"type":"assistant","timestamp":"{stamp}","message":{{"content":"here is what I found"}}}}"#
        ));
        write_audit(&dir, "local_e.json", &lines);

        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert_eq!(digest.sessions[0].prompts, vec!["check the logs"]);
    }

    /// Reopening an old session, or an agent finishing up in the background, moves
    /// `lastActivityAt` without anything being said. That is not the day's work.
    #[test]
    fn a_session_touched_but_not_typed_into_does_not_count() {
        let dir = scratch("touched");
        write_session(
            &dir,
            "local_k.json",
            &session_json(
                "Old work",
                "the migration fails",
                noon(2026, 7, 24),
                noon(2026, 8, 5),
            ),
        );
        write_audit(
            &dir,
            "local_k.json",
            &typed(2026, 7, 24, 9, "the migration fails"),
        );

        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert!(digest.is_empty());
        // The day it was actually typed into still counts.
        let then = harvest(&dir, date(2026, 7, 24), &Filter::default()).unwrap();
        assert_eq!(then.sessions.len(), 1);
    }

    #[test]
    fn an_unidentifiable_audit_log_falls_back_to_the_opening_message() {
        let dir = scratch("oldformat");
        write_session(
            &dir,
            "local_f.json",
            &session_json(
                "Old work",
                "the migration fails",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        // Early logs marked neither the platform nor the origin of a turn.
        write_audit(
            &dir,
            "local_f.json",
            &[r#"{"type":"user","message":{"content":"the migration fails"}}"#.to_string()],
        );

        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert_eq!(digest.sessions[0].prompts, vec!["the migration fails"]);
    }

    #[test]
    fn sessions_from_other_days_are_skipped() {
        let dir = scratch("otherday");
        write_session(
            &dir,
            "local_g.json",
            &session_json("Old work", "hello", noon(2026, 4, 23), noon(2026, 4, 23)),
        );
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert!(digest.is_empty());
        // It was still opened and read, which is what files_scanned reports.
        assert_eq!(digest.files_scanned, 1);
    }

    #[test]
    fn a_repo_filter_does_not_discard_sessions_with_no_folder() {
        let dir = scratch("unscoped");
        write_session(
            &dir,
            "local_h.json",
            &session_json(
                "Invoice fixes",
                "correct these",
                noon(2026, 8, 5),
                noon(2026, 8, 5),
            ),
        );
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::new(["Delve"])).unwrap();
        assert_eq!(digest.sessions.len(), 1, "unscoped session should survive");
        assert_eq!(digest.filtered_out, 0);
    }

    #[test]
    fn a_repo_filter_applies_when_the_session_names_a_folder() {
        let dir = scratch("scoped");
        write_session(
            &dir,
            "local_i.json",
            &format!(
                r#"{{"title":"Side project","initialMessage":"tinkering",
                    "userSelectedFolders":["/Users/someone/Repositories/Hobby"],
                    "createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 8, 5),
                noon(2026, 8, 5)
            ),
        );
        let kept = harvest(&dir, date(2026, 8, 5), &Filter::new(["Delve"])).unwrap();
        assert!(
            kept.is_empty(),
            "a named folder outside the filter is dropped"
        );
        assert_eq!(kept.filtered_out, 1);

        let matched = harvest(&dir, date(2026, 8, 5), &Filter::new(["Hobby"])).unwrap();
        assert_eq!(matched.sessions.len(), 1);
        assert!(matched.sessions[0].project.contains("Hobby"));
    }

    #[test]
    fn unreadable_and_unrelated_files_are_skipped() {
        let dir = scratch("junk");
        write_session(&dir, "local_bad.json", "{ this is not json");
        write_session(&dir, "cowork-gb-cache.json", r#"{"title":"not a session"}"#);
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert!(digest.is_empty());
        // Only the local_ file is a candidate; the cache file is never opened.
        assert_eq!(digest.files_scanned, 1);
    }

    #[test]
    fn a_session_with_nothing_to_say_is_dropped() {
        let dir = scratch("empty");
        write_session(
            &dir,
            "local_j.json",
            &session_json("   ", "", noon(2026, 8, 5), noon(2026, 8, 5)),
        );
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert!(digest.is_empty());
    }
}
