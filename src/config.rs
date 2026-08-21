use std::fs;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::paths;

pub const DEFAULT_SYSTEM_PROMPT: &str = include_str!("../assets/system_prompt.md");
pub const DEFAULT_MODEL: &str = "claude-sonnet-5";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Backend {
    /// Shell out to the `claude` CLI in headless mode. Needs no API key.
    ClaudeCli,
    /// Call the Anthropic Messages API directly with an API key.
    Anthropic,
}

impl Backend {
    pub fn label(self) -> &'static str {
        match self {
            Self::ClaudeCli => "claude CLI",
            Self::Anthropic => "Anthropic API",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    pub backend: Backend,
    #[serde(default = "default_model")]
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anthropic_api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slack_webhook_url: Option<String>,
    /// Overrides the directory yapper scans for Claude Code transcripts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_projects_dir: Option<PathBuf>,
    /// Overrides the directory yapper scans for Claude Desktop agent-mode sessions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_desktop_dir: Option<PathBuf>,
    /// Repositories worth summarising. Empty means everything you worked on.
    #[serde(default)]
    pub only_repos: Vec<String>,
    #[serde(default = "enabled")]
    pub save_summaries: bool,
}

fn default_model() -> String {
    DEFAULT_MODEL.to_string()
}

fn enabled() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            backend: Backend::ClaudeCli,
            model: default_model(),
            anthropic_api_key: None,
            slack_webhook_url: None,
            claude_projects_dir: None,
            claude_desktop_dir: None,
            only_repos: Vec::new(),
            save_summaries: true,
        }
    }
}

impl Config {
    /// Reads the config file, returning `None` when yapper has never been set up.
    pub fn load() -> Result<Option<Self>> {
        let path = paths::config_file()?;
        let raw = match fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(err).with_context(|| format!("reading {}", path.display()));
            }
        };
        let config = toml::from_str(&raw)
            .with_context(|| format!("parsing {} — fix it or delete it to start over", path.display()))?;
        Ok(Some(config))
    }

    pub fn save(&self) -> Result<()> {
        let path = paths::config_file()?;
        let dir = path
            .parent()
            .context("config path has no parent directory")?;
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        let body = toml::to_string_pretty(self).context("serializing config")?;
        fs::write(&path, body).with_context(|| format!("writing {}", path.display()))?;
        restrict(&path)?;
        Ok(())
    }

    /// The API key to use, preferring the environment over the config file.
    pub fn api_key(&self) -> Option<String> {
        std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|key| !key.trim().is_empty())
            .or_else(|| self.anthropic_api_key.clone())
    }

    pub fn repo_filter(&self) -> crate::harvest::Filter {
        crate::harvest::Filter::new(&self.only_repos)
    }

    pub fn claude_projects(&self) -> Result<PathBuf> {
        match &self.claude_projects_dir {
            Some(dir) => Ok(dir.clone()),
            None => paths::default_claude_projects_dir(),
        }
    }

    pub fn claude_desktop(&self) -> Result<PathBuf> {
        match &self.claude_desktop_dir {
            Some(dir) => Ok(dir.clone()),
            None => paths::default_claude_desktop_dir(),
        }
    }

    /// Fails early with an actionable message rather than mid-summary.
    pub fn check_ready(&self) -> Result<()> {
        match self.backend {
            Backend::ClaudeCli => Ok(()),
            Backend::Anthropic => {
                if self.api_key().is_none() {
                    bail!(
                        "the Anthropic backend needs an API key — set ANTHROPIC_API_KEY or put \
                         anthropic_api_key in {}",
                        paths::abbreviate(&paths::config_file()?)
                    );
                }
                Ok(())
            }
        }
    }
}

/// The config file can hold an API key and a Slack webhook, so keep it owner-only.
#[cfg(unix)]
fn restrict(path: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
        .with_context(|| format!("restricting permissions on {}", path.display()))
}

#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) -> Result<()> {
    Ok(())
}

/// Reads the editable system prompt, seeding it from the built-in default on first use.
pub fn load_system_prompt() -> Result<String> {
    let path = paths::system_prompt_file()?;
    match fs::read_to_string(&path) {
        Ok(body) => Ok(body),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            save_system_prompt(DEFAULT_SYSTEM_PROMPT)?;
            Ok(DEFAULT_SYSTEM_PROMPT.to_string())
        }
        Err(err) => Err(err).with_context(|| format!("reading {}", path.display())),
    }
}

pub fn save_system_prompt(body: &str) -> Result<()> {
    let path = paths::system_prompt_file()?;
    let dir = path.parent().context("prompt path has no parent directory")?;
    fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    fs::write(&path, body).with_context(|| format!("writing {}", path.display()))?;
    Ok(())
}
