mod anthropic;
mod claude_cli;
mod prompt;

use anyhow::Result;
use chrono::NaiveDate;
use tokio::sync::mpsc::UnboundedSender;

use crate::config::{Backend, Config};
use crate::harvest::Digest;
use crate::store::Entry;

pub use prompt::build as build_prompt;

/// What the UI receives while a summary is being produced.
#[derive(Debug, Clone)]
pub enum Chunk {
    Text(String),
    Done,
    Failed(String),
}

/// Where a backend writes its output. Dropping the receiving end (the user quit
/// mid-summary) makes sends fail silently, which is exactly what we want.
#[derive(Clone)]
pub struct Sink(UnboundedSender<Chunk>);

impl Sink {
    pub fn new(tx: UnboundedSender<Chunk>) -> Self {
        Self(tx)
    }

    pub fn text(&self, text: impl Into<String>) {
        let _ = self.0.send(Chunk::Text(text.into()));
    }

    /// Reports a failure that happened before a backend ever started.
    pub fn fail(&self, message: impl Into<String>) {
        let _ = self.0.send(Chunk::Failed(message.into()));
    }

    fn finish(&self, result: Result<()>) {
        let message = match result {
            Ok(()) => Chunk::Done,
            Err(err) => Chunk::Failed(format!("{err:#}")),
        };
        let _ = self.0.send(message);
    }
}

/// Runs the configured backend to completion, reporting the outcome through the
/// sink rather than returning it, so callers can stay in their event loop.
pub async fn run(config: Config, system: String, user: String, sink: Sink) {
    let result = match config.backend {
        Backend::ClaudeCli => claude_cli::stream(&config.model, &system, &user, &sink).await,
        Backend::Anthropic => match config.api_key() {
            Some(key) => anthropic::stream(&key, &config.model, &system, &user, &sink).await,
            None => Err(anyhow::anyhow!(
                "no Anthropic API key configured — set ANTHROPIC_API_KEY or run `yapper config`"
            )),
        },
    };
    sink.finish(result);
}

/// Gathers everything a summary needs for `date`: your notes plus the session
/// digest. File reads are blocking, so this is the piece to run off the UI thread.
pub fn gather(config: &Config, date: NaiveDate) -> Result<(Vec<Entry>, Digest)> {
    let entries = crate::store::load(date)?;
    let digest = crate::harvest::everything(
        &config.claude_projects()?,
        &config.claude_desktop()?,
        date,
        &config.repo_filter(),
    )?;
    Ok((entries, digest))
}
