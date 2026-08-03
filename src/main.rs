mod clip;
mod config;
mod harvest;
mod paths;
mod slack;
mod store;
mod summary;

use anyhow::Result;
use tokio::sync::mpsc;

#[tokio::main]
async fn main() -> Result<()> {
    let cfg = config::Config::load()?.unwrap_or_default();
    cfg.check_ready()?;
    let date = chrono::Local::now().date_naive();
    let (entries, digest) = summary::gather(&cfg, date)?;
    let system = config::load_system_prompt()?;
    let user = summary::build_prompt(date, &entries, &digest);

    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(summary::run(cfg, system, user, summary::Sink::new(tx)));

    while let Some(chunk) = rx.recv().await {
        match chunk {
            summary::Chunk::Text(text) => print!("{text}"),
            summary::Chunk::Done => break,
            summary::Chunk::Failed(err) => anyhow::bail!(err),
        }
    }
    Ok(())
}
