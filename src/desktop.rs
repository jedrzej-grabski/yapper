//! Reads Claude Desktop's agent-mode sessions.
//!
//! Ordinary Claude Desktop chats live on the server, not on disk — the app's
//! IndexedDB holds no message text at all — so there is nothing local to read for
//! those. What *is* on disk is one JSON file per agent-mode session:
//!
//! ```text
//! ~/Library/Application Support/Claude/local-agent-mode-sessions/
//!     <org>/<account>/local_<uuid>.json
//! ```
//!
//! Each records the session title, the opening message, and created/last-active
//! timestamps in epoch milliseconds. Follow-up turns are not kept, so a desktop
//! session contributes one prompt where a Claude Code session contributes many.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate, TimeZone};
use serde::Deserialize;

use crate::harvest::{Digest, Filter, Session, Source, clean};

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
    #[serde(rename = "userSelectedFolders", default)]
    folders: Vec<String>,
}

/// macOS is the only platform this has been verified on; elsewhere the directory
/// simply will not exist and the harvest comes back empty.
pub fn default_dir() -> Result<PathBuf> {
    Ok(crate::paths::home()?
        .join("Library")
        .join("Application Support")
        .join("Claude")
        .join("local-agent-mode-sessions"))
}

/// Collects the agent-mode sessions that were started or worked on during `date`.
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
    let record: Record = serde_json::from_str(&raw).ok()?;

    let created = record.created_at.and_then(from_millis);
    let touched = record.last_activity_at.and_then(from_millis);

    // A session counts for the day if it was opened then or worked on then: a
    // long-running one started on Monday is still Tuesday's work on Tuesday.
    let started_today = created.is_some_and(|at| at.date_naive() == date);
    let touched_today = touched.is_some_and(|at| at.date_naive() == date);
    if !started_today && !touched_today {
        return None;
    }

    let prompt = clean(record.initial_message.as_deref().unwrap_or_default());
    let title = record.title.filter(|title| !title.trim().is_empty());
    // With neither a title nor an opening message there is nothing to summarise.
    if prompt.is_empty() && title.is_none() {
        return None;
    }

    // Order by whichever timestamp put it in this day, so it lands sensibly among
    // the day's other sessions.
    let first_at = if started_today {
        created?
    } else {
        touched.or(created)?
    };

    let session = Session {
        source: Source::ClaudeDesktop,
        project: project_label(&record.folders),
        cwd: record.folders.first().cloned(),
        branch: None,
        title,
        prompts: if prompt.is_empty() {
            Vec::new()
        } else {
            vec![prompt]
        },
        first_at,
    };
    Some((session, record.folders))
}

fn from_millis(millis: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(millis).single()
}

fn project_label(folders: &[String]) -> String {
    match folders.first() {
        Some(folder) => {
            let shortened = crate::paths::abbreviate(Path::new(folder));
            format!("Claude Desktop · {shortened}")
        }
        None => "Claude Desktop".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_session(dir: &Path, name: &str, body: &str) {
        let nested = dir.join("org-1").join("account-1");
        fs::create_dir_all(&nested).unwrap();
        let mut file = fs::File::create(nested.join(name)).unwrap();
        file.write_all(body.as_bytes()).unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("yapper-desktop-{name}"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Epoch millis for a given local date at noon.
    fn noon(year: i32, month: u32, day: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, 12, 0, 0)
            .single()
            .unwrap()
            .timestamp_millis()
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
            &format!(
                r#"{{"title":"Fix the deploy","initialMessage":"prisma cannot reach the database",
                    "createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 8, 5),
                noon(2026, 8, 5)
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
    fn a_session_worked_on_later_counts_for_that_later_day() {
        let dir = scratch("spanning");
        write_session(
            &dir,
            "local_b.json",
            &format!(
                r#"{{"title":"Server migration","initialMessage":"it worked",
                    "createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 7, 24),
                noon(2026, 7, 30)
            ),
        );
        for day in [24, 30] {
            let digest = harvest(&dir, date(2026, 7, day), &Filter::default()).unwrap();
            assert_eq!(digest.sessions.len(), 1, "day {day}");
        }
        // A day in the middle it was not touched does not count.
        let digest = harvest(&dir, date(2026, 7, 27), &Filter::default()).unwrap();
        assert!(digest.is_empty());
    }

    #[test]
    fn sessions_from_other_days_are_skipped() {
        let dir = scratch("otherday");
        write_session(
            &dir,
            "local_c.json",
            &format!(
                r#"{{"title":"Old work","initialMessage":"hello","createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 4, 23),
                noon(2026, 4, 23)
            ),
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
            "local_d.json",
            &format!(
                r#"{{"title":"Invoice fixes","initialMessage":"correct these",
                    "createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 8, 5),
                noon(2026, 8, 5)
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
            "local_e.json",
            &format!(
                r#"{{"title":"Side project","initialMessage":"tinkering",
                    "userSelectedFolders":["/Users/someone/Repositories/Hobby"],
                    "createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 8, 5),
                noon(2026, 8, 5)
            ),
        );
        let kept = harvest(&dir, date(2026, 8, 5), &Filter::new(["Delve"])).unwrap();
        assert!(kept.is_empty(), "a named folder outside the filter is dropped");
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
            "local_f.json",
            &format!(
                r#"{{"title":"   ","initialMessage":"","createdAt":{},"lastActivityAt":{}}}"#,
                noon(2026, 8, 5),
                noon(2026, 8, 5)
            ),
        );
        let digest = harvest(&dir, date(2026, 8, 5), &Filter::default()).unwrap();
        assert!(digest.is_empty());
    }
}
