mod app;
mod draw;
mod frog;
mod input;

use std::time::Duration;

use anyhow::{Context, Result};
use ratatui::crossterm::event;
use tokio::sync::mpsc;

use crate::config::Config;
use crate::summary::{self, Chunk, Sink};
use crate::{config as cfg, slack};

use app::{App, Command};

/// One tick per 100ms. Fast enough for the animations, slow enough to idle at
/// effectively no CPU.
const TICK: Duration = Duration::from_millis(100);

pub async fn run(config: Config) -> Result<()> {
    let mut terminal = ratatui::try_init().context("could not take over the terminal")?;
    let result = event_loop(&mut terminal, config).await;
    // Restore the terminal even if the loop failed, or the shell is left unusable.
    ratatui::try_restore().context("could not hand the terminal back")?;
    result
}

async fn event_loop(terminal: &mut ratatui::DefaultTerminal, config: Config) -> Result<()> {
    let (command_tx, mut commands) = mpsc::unbounded_channel::<Command>();
    let (chunk_tx, mut chunks) = mpsc::unbounded_channel::<Chunk>();
    let (notice_tx, mut notices) = mpsc::unbounded_channel::<Result<()>>();

    let mut app = App::new(config, command_tx)?;

    // crossterm's reader is blocking, so it lives on its own thread and feeds the
    // async loop through a channel.
    let (key_tx, mut keys) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        while let Ok(event) = event::read() {
            if key_tx.send(event).is_err() {
                break;
            }
        }
    });

    // Count today's sessions up front so the panel is populated on first paint.
    if let (Ok(projects), Ok(desktop)) = (app.config.claude_projects(), app.config.claude_desktop())
    {
        let filter = app.config.repo_filter();
        if let Ok(digest) = crate::harvest::everything(&projects, &desktop, app.date, &filter) {
            app.set_sessions(&digest);
        }
    }

    let mut ticker = tokio::time::interval(TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        terminal.draw(|frame| draw::draw(frame, &mut app))?;
        if app.should_quit {
            return Ok(());
        }

        tokio::select! {
            Some(event) = keys.recv() => app.on_event(event),
            Some(chunk) = chunks.recv() => app.on_chunk(chunk),
            Some(notice) = notices.recv() => app.report(notice, "posted to Slack"),
            Some(command) = commands.recv() => {
                dispatch(command, &app.config, app.date, chunk_tx.clone(), notice_tx.clone());
            }
            _ = ticker.tick() => app.tick(),
        }
    }
}

fn dispatch(
    command: Command,
    config: &Config,
    date: chrono::NaiveDate,
    chunks: mpsc::UnboundedSender<Chunk>,
    notices: mpsc::UnboundedSender<Result<()>>,
) {
    match command {
        Command::Summarize => {
            let config = config.clone();
            tokio::spawn(async move {
                let sink = Sink::new(chunks);
                // Reading transcripts is blocking work; keep it off the UI thread.
                let gathered = {
                    let config = config.clone();
                    tokio::task::spawn_blocking(move || {
                        let prompt = cfg::load_system_prompt()?;
                        let (entries, digest) = summary::gather(&config, date)?;
                        Ok::<_, anyhow::Error>((
                            prompt,
                            summary::build_prompt(date, &entries, &digest),
                        ))
                    })
                    .await
                };
                match gathered {
                    Ok(Ok((system, user))) => summary::run(config, system, user, sink).await,
                    Ok(Err(err)) => sink.fail(format!("{err:#}")),
                    Err(err) => sink.fail(format!("gathering your day panicked: {err}")),
                }
            });
        }
        Command::Post(text) => {
            let webhook = config.slack_webhook_url.clone();
            tokio::spawn(async move {
                let result = match webhook {
                    Some(url) => slack::post(&url, &text).await,
                    None => Err(anyhow::anyhow!("no Slack webhook configured")),
                };
                let _ = notices.send(result);
            });
        }
    }
}
