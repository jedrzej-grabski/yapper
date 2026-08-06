use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

use anyhow::{Context, Result};
use chrono::{DateTime, Local, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::paths;

/// One thing you yapped about, in the order you yapped it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub at: DateTime<Local>,
    pub text: String,
}

impl Entry {
    pub fn now(text: impl Into<String>) -> Self {
        Self {
            at: Local::now(),
            text: text.into(),
        }
    }

    pub fn clock(&self) -> String {
        self.at.format("%H:%M").to_string()
    }
}

pub fn log_path(date: NaiveDate) -> Result<PathBuf> {
    Ok(paths::entries_dir()?.join(format!("{}.jsonl", date.format("%Y-%m-%d"))))
}

/// Appends one line of JSON to `date`'s log. The date is the caller's to name
/// rather than read off the entry's clock: a yap typed at 00:12 belongs to the
/// session it was typed in, not to the calendar's new day. Append-only means a
/// crash never costs more than the entry being written.
pub fn append(entry: &Entry, date: NaiveDate) -> Result<()> {
    let path = log_path(date)?;
    let dir = path.parent().context("entry path has no parent directory")?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;

    let line = serde_json::to_string(entry).context("serializing entry")?;
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .with_context(|| format!("opening {}", path.display()))?;
    writeln!(file, "{line}").with_context(|| format!("appending to {}", path.display()))?;
    Ok(())
}

/// Loads a day's entries. Unparseable lines are skipped rather than fatal — a
/// half-written line from a hard kill should not lock you out of your own notes.
pub fn load(date: NaiveDate) -> Result<Vec<Entry>> {
    let path = log_path(date)?;
    let raw = match fs::read_to_string(&path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).with_context(|| format!("reading {}", path.display())),
    };
    Ok(raw
        .lines()
        .filter(|line| !line.trim().is_empty())
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect())
}

/// Deletes a day's log outright. There is no undo: this backs the frog throwing
/// up, and what has been thrown up cannot be swallowed again.
pub fn clear(date: NaiveDate) -> Result<()> {
    let path = log_path(date)?;
    match fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("deleting {}", path.display())),
    }
}

pub fn save_summary(date: NaiveDate, body: &str) -> Result<PathBuf> {
    let dir = paths::summaries_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(format!("{}.md", date.format("%Y-%m-%d")));
    fs::write(&path, body).with_context(|| format!("writing {}", path.display()))?;
    Ok(path)
}
