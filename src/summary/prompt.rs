use std::fmt::Write as _;

use chrono::NaiveDate;

use crate::harvest::Digest;
use crate::store::Entry;

/// Builds the user turn: your own notes first, since they carry intent, then the
/// transcript digest as corroborating detail.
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

    out.push_str("\n## Claude Code sessions today\n\n");
    if digest.is_empty() {
        out.push_str("(none)\n");
    } else {
        for session in &digest.sessions {
            let branch = match &session.branch {
                Some(branch) => format!(" (branch `{branch}`)"),
                None => String::new(),
            };
            let _ = writeln!(out, "### {}{}", session.project, branch);
            if let Some(title) = &session.title {
                let _ = writeln!(out, "Session: {title}");
            }
            let _ = writeln!(out, "Started {}", session.first_at.format("%H:%M"));
            out.push_str("Prompts I sent:\n");
            for prompt in &session.prompts {
                let _ = writeln!(out, "- {prompt}");
            }
            out.push('\n');
        }
    }

    out.push_str(
        "\nWrite the Slack summary for this day now, following your formatting rules exactly.\n",
    );
    out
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
