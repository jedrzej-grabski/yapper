mod clip;
mod config;
mod day;
mod desktop;
mod harvest;
mod onboarding;
mod paths;
mod slack;
mod store;
mod summary;
mod ui;

use anyhow::{Context, Result};
use chrono::NaiveDate;
use clap::{Parser, Subcommand};
use tokio::sync::mpsc;

use config::Config;

#[derive(Parser)]
#[command(
    name = "yapper",
    version,
    about = "Yap about your work all day. Get a Slack-ready summary at the end of it.",
    long_about = None
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Which>,
}

#[derive(Subcommand)]
enum Which {
    /// Append a note without opening the TUI.
    Log {
        /// The note. Quoting is optional.
        #[arg(required = true, trailing_var_arg = true)]
        words: Vec<String>,
    },
    /// Write the day's summary to stdout.
    Summarize {
        /// Which day, as YYYY-MM-DD. Defaults to today.
        #[arg(long)]
        date: Option<NaiveDate>,
        /// Copy it to the clipboard as well.
        #[arg(long)]
        copy: bool,
        /// Post it to the configured Slack webhook. Cannot be undone.
        #[arg(long)]
        post: bool,
    },
    /// Show what yapper found in your Claude Code and Claude Desktop sessions.
    Harvest {
        /// Which day, as YYYY-MM-DD. Defaults to today.
        #[arg(long)]
        date: Option<NaiveDate>,
        /// Ignore the repo filter and show every session on that day.
        #[arg(long)]
        all: bool,
    },
    /// Rerun the setup questions, or show where things live.
    Config {
        /// Print the current configuration and paths instead of asking anything.
        #[arg(long)]
        show: bool,
    },
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        None => {
            let config = load_or_onboard()?;
            ui::run(config).await
        }
        Some(Which::Log { words }) => log(&words.join(" ")),
        Some(Which::Summarize { date, copy, post }) => {
            summarize(date.unwrap_or_else(today), copy, post).await
        }
        Some(Which::Harvest { date, all }) => show_harvest(date.unwrap_or_else(today), all),
        Some(Which::Config { show }) => {
            if show {
                show_config()
            } else {
                onboarding::run().map(|_| ())
            }
        }
    }
}

/// The workday, not the calendar day: before 5am this is still "yesterday", so
/// late-night yaps and summaries stay with the evening they belong to.
fn today() -> NaiveDate {
    day::today()
}

/// The TUI is useless without a backend, so first run drops into setup.
fn load_or_onboard() -> Result<Config> {
    match Config::load()? {
        Some(config) => Ok(config),
        None => onboarding::run(),
    }
}

fn log(text: &str) -> Result<()> {
    let text = text.trim();
    if text.is_empty() {
        anyhow::bail!("nothing to log");
    }
    let entry = store::Entry::now(text);
    store::append(&entry, today())?;
    println!("swallowed: {text}");
    Ok(())
}

async fn summarize(date: NaiveDate, copy: bool, post: bool) -> Result<()> {
    let config = load_or_onboard()?;
    config.check_ready()?;
    if post && config.slack_webhook_url.is_none() {
        anyhow::bail!("--post needs a Slack webhook — run `yapper config`");
    }

    let system = config::load_system_prompt()?;
    let (entries, digest) = summary::gather(&config, date)?;
    if entries.is_empty() && digest.is_empty() {
        anyhow::bail!("nothing recorded for {date} — no notes and no Claude sessions");
    }
    let user = summary::build_prompt(date, &entries, &digest);

    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(summary::run(
        config.clone(),
        system,
        user,
        summary::Sink::new(tx),
    ));

    let mut body = String::new();
    while let Some(chunk) = rx.recv().await {
        match chunk {
            summary::Chunk::Text(text) => {
                print!("{text}");
                use std::io::Write;
                let _ = std::io::stdout().flush();
                body.push_str(&text);
            }
            summary::Chunk::Done => break,
            summary::Chunk::Failed(err) => anyhow::bail!(err),
        }
    }
    println!();

    let body = body.trim().to_string();
    if config.save_summaries {
        let path = store::save_summary(date, &body)?;
        eprintln!("saved to {}", paths::abbreviate(&path));
    }
    if copy {
        clip::copy(&body)?;
        eprintln!("copied to the clipboard");
    }
    if post {
        let webhook = config
            .slack_webhook_url
            .as_deref()
            .context("no Slack webhook configured")?;
        slack::post(webhook, &body).await?;
        eprintln!("posted to Slack");
    }
    Ok(())
}

fn show_harvest(date: NaiveDate, all: bool) -> Result<()> {
    let config = Config::load()?.unwrap_or_default();
    let filter = if all {
        harvest::Filter::default()
    } else {
        config.repo_filter()
    };
    let digest = harvest::everything(
        &config.claude_projects()?,
        &config.claude_desktop()?,
        date,
        &filter,
    )?;
    println!(
        "{date}: {} sessions, {} prompts ({} transcripts read)",
        digest.sessions.len(),
        digest.prompt_count(),
        digest.files_scanned
    );
    if digest.filtered_out > 0 {
        println!(
            "{} session(s) outside {:?} — `--all` to see them",
            digest.filtered_out, config.only_repos
        );
    }
    for session in &digest.sessions {
        let branch = session
            .branch
            .as_deref()
            .map(|b| format!(" on {b}"))
            .unwrap_or_default();
        println!(
            "\n{} {}{}  [{}]",
            session.first_at.format("%H:%M"),
            session.project,
            branch,
            session.source.label()
        );
        if let Some(title) = &session.title {
            println!("  {title}");
        }
        for prompt in &session.prompts {
            println!("  › {prompt}");
        }
    }
    Ok(())
}

fn show_config() -> Result<()> {
    println!("config          {}", paths::abbreviate(&paths::config_file()?));
    println!(
        "system prompt   {}",
        paths::abbreviate(&paths::system_prompt_file()?)
    );
    println!("notes           {}", paths::abbreviate(&paths::entries_dir()?));
    println!(
        "summaries       {}",
        paths::abbreviate(&paths::summaries_dir()?)
    );
    match Config::load()? {
        None => println!("\nNot set up yet. Run `yapper config`."),
        Some(config) => {
            println!();
            println!("backend         {}", config.backend.label());
            println!("model           {}", config.model);
            println!(
                "api key         {}",
                match config.api_key() {
                    Some(_) => "set",
                    None => "not set",
                }
            );
            println!(
                "slack webhook   {}",
                match config.slack_webhook_url {
                    Some(_) => "set",
                    None => "not set",
                }
            );
            println!(
                "repos           {}",
                if config.only_repos.is_empty() {
                    "everything".to_string()
                } else {
                    config.only_repos.join(", ")
                }
            );
            println!(
                "transcripts     {}",
                paths::abbreviate(&config.claude_projects()?)
            );
            println!(
                "desktop         {}",
                paths::abbreviate(&config.claude_desktop()?)
            );
        }
    }
    Ok(())
}
