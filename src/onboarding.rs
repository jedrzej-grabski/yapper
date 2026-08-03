//! First run. Collects the little that yapper needs, writes it down, and gets out
//! of the way. Deliberately a plain prompt rather than a TUI — if something here
//! is wrong you want to see the error, not have it painted over.

use std::io::{BufRead, Write};

use anyhow::{Context, Result};

use crate::config::{Backend, Config, DEFAULT_MODEL};
use crate::{paths, slack};

pub fn run() -> Result<Config> {
    let mut out = std::io::stdout();
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();

    writeln!(out)?;
    writeln!(out, "       .-.       .-.")?;
    writeln!(out, "      ( o )     ( o )     yapper")?;
    writeln!(out, "  .---------------------.")?;
    writeln!(out, " /                       \\    tell it what you are doing,")?;
    writeln!(out, "|       \\_________/       |   it tells Slack at 6pm.")?;
    writeln!(out, " \\                       /")?;
    writeln!(out, "  '---------------------'")?;
    writeln!(out, "    //               \\\\")?;
    writeln!(out)?;
    writeln!(out, "Nothing is configured yet. Four questions.")?;
    writeln!(out)?;

    let mut ask = |prompt: &str| -> Result<String> {
        write!(out, "{prompt}")?;
        out.flush()?;
        let line = lines
            .next()
            .transpose()
            .context("reading your answer")?
            .unwrap_or_default();
        Ok(line.trim().to_string())
    };

    // 1. Backend.
    println_boxed(
        "1/4  How should yapper write the summary?",
        &[
            "  [1] the claude CLI you already have (no API key, uses your subscription)",
            "  [2] the Anthropic API (needs a key, billed per token)",
        ],
    )?;
    let backend = loop {
        let answer = ask("     choice [1]: ")?;
        match answer.as_str() {
            "" | "1" => break Backend::ClaudeCli,
            "2" => break Backend::Anthropic,
            _ => eprintln!("     1 or 2."),
        }
    };

    let mut config = Config {
        backend,
        model: DEFAULT_MODEL.to_string(),
        ..Config::default()
    };

    if backend == Backend::ClaudeCli && which_claude().is_none() {
        eprintln!(
            "     warning: `claude` is not on your PATH. Install the Claude Code CLI, or\n\
             \x20             rerun `yapper config` and pick the API instead."
        );
    }

    // 2. API key, only when it is actually needed.
    if backend == Backend::Anthropic {
        if std::env::var("ANTHROPIC_API_KEY").is_ok() {
            println!("\n2/4  Found ANTHROPIC_API_KEY in your environment — using that.");
        } else {
            println_boxed(
                "2/4  Anthropic API key",
                &["  starts with sk-ant- · stored in the config file, owner-read-only"],
            )?;
            let key = ask("     key: ")?;
            if !key.is_empty() {
                config.anthropic_api_key = Some(key);
            }
        }
    } else {
        println!("\n2/4  No API key needed for the claude CLI. Skipping.");
    }

    // 3. Which repositories count as work.
    println_boxed(
        "3/4  Which repositories should the summary cover?",
        &[
            "  comma-separated, matched on path components: Delve, Delve/platform",
            "  leave blank for everything you worked on that day",
        ],
    )?;
    let repos = ask("     repos: ")?;
    config.only_repos = repos
        .split(',')
        .map(|repo| repo.trim().trim_matches('/').to_string())
        .filter(|repo| !repo.is_empty())
        .collect();

    // 4. Slack webhook, optional.
    println_boxed(
        "4/4  Slack incoming webhook (optional)",
        &[
            "  lets you post the summary from inside yapper with ^K",
            "  leave blank to copy-paste instead — you can add it later",
        ],
    )?;
    let webhook = ask("     webhook url: ")?;
    if !webhook.is_empty() {
        if slack::looks_like_webhook(&webhook) {
            config.slack_webhook_url = Some(webhook);
        } else {
            eprintln!("     that does not look like a hooks.slack.com URL — skipping it.");
        }
    }

    config.save()?;
    crate::config::load_system_prompt()?;

    println!();
    println!("Done. Config is at {}", paths::abbreviate(&paths::config_file()?));
    println!(
        "The prompt it writes with is at {} — editable in-app with ^P.",
        paths::abbreviate(&paths::system_prompt_file()?)
    );
    println!();
    println!("Run `yapper` and leave it open. Enter feeds the frog, ^S summarises.");
    println!();

    Ok(config)
}

fn println_boxed(title: &str, body: &[&str]) -> Result<()> {
    println!();
    println!("{title}");
    for line in body {
        println!("{line}");
    }
    Ok(())
}

fn which_claude() -> Option<std::path::PathBuf> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("claude"))
        .find(|candidate| candidate.is_file())
}
