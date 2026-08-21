use std::fmt::Write as _;

use chrono::NaiveDate;

use crate::harvest::{Digest, Session, Source};
use crate::store::Entry;

/// Builds the user turn: your own notes first, since they carry intent, then the
/// session digest as corroborating detail.
pub fn build(date: NaiveDate, entries: &[Entry], digest: &Digest) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Date: {}", date.format("%A, %-d %B %Y"));

    out.push_str("\n## My notes, typed through the day\n\n");
    if entries.is_empty() {
        out.push_str("(none — I did not write anything down today)\n");
    } else {
        for entry in entries {
            let _ = writeln!(out, "- {} {}", entry.clock(), entry.text.trim());
        }
    }

    // Kept in separate sections because the two read differently: Claude Code
    // sessions are scoped to a repo and branch, desktop ones rarely are.
    section(
        &mut out,
        digest,
        Source::ClaudeCode,
        "## Claude Code sessions today",
    );
    section(
        &mut out,
        digest,
        Source::ClaudeDesktop,
        "## Claude Desktop sessions today (agent mode — not repo work unless a folder is named)",
    );

    out.push_str(
        "\nWrite the Slack summary for this day now, following your formatting rules exactly.\n",
    );
    out
}

fn section(out: &mut String, digest: &Digest, source: Source, heading: &str) {
    let _ = writeln!(out, "\n{heading}\n");
    let mut sessions = digest.sessions_from(source).peekable();
    if sessions.peek().is_none() {
        out.push_str("(none)\n");
        return;
    }
    for session in sessions {
        write_session(out, session);
    }
}

fn write_session(out: &mut String, session: &Session) {
    let branch = match &session.branch {
        Some(branch) => format!(" (branch `{branch}`)"),
        None => String::new(),
    };
    let _ = writeln!(out, "### {}{}", session.project, branch);
    if let Some(title) = &session.title {
        let _ = writeln!(out, "Session: {title}");
    }
    let _ = writeln!(out, "Started {}", session.first_at.format("%H:%M"));
    if !session.prompts.is_empty() {
        out.push_str("Prompts I sent:\n");
        for prompt in &session.prompts {
            let _ = writeln!(out, "- {prompt}");
        }
    }
    out.push('\n');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Entry;
    use chrono::Local;

    fn date() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 8, 3).unwrap()
    }

    #[test]
    fn notes_a_day_with_nothing_in_it() {
        let out = build(date(), &[], &Digest::default());
        assert!(out.contains("I did not write anything down today"));
        assert!(out.contains("## Claude Code sessions today\n\n(none)"));
        assert!(out.contains("## Claude Desktop sessions today"));
    }

    fn session(source: Source, project: &str, prompt: &str) -> Session {
        Session {
            source,
            project: project.into(),
            cwd: None,
            branch: None,
            title: None,
            prompts: vec![prompt.into()],
            first_at: Local::now(),
        }
    }

    /// The two sources go under their own headings, so the model is never invited
    /// to read a desktop chat as work on the repo above it.
    #[test]
    fn keeps_the_two_sources_apart() {
        let digest = Digest {
            sessions: vec![
                session(Source::ClaudeCode, "Delve/platform", "fix the redirect"),
                session(Source::ClaudeDesktop, "Claude Desktop", "move the site"),
            ],
            ..Digest::default()
        };
        let out = build(date(), &[], &digest);
        let code = out.find("## Claude Code sessions").unwrap();
        let desktop = out.find("## Claude Desktop sessions").unwrap();
        assert!(out[code..desktop].contains("fix the redirect"));
        assert!(out[desktop..].contains("move the site"));
        assert!(!out[desktop..].contains("fix the redirect"));
    }

    #[test]
    fn includes_notes_with_their_clock_time() {
        let entries = vec![Entry {
            at: Local::now(),
            text: "shipped the redirect fix".into(),
        }];
        let out = build(date(), &entries, &Digest::default());
        assert!(out.contains("shipped the redirect fix"));
    }
}
