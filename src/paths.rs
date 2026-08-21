use std::path::PathBuf;

use anyhow::{Context, Result};

fn home() -> Result<PathBuf> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .context("could not determine your home directory")
}

fn from_env(key: &str) -> Option<PathBuf> {
    std::env::var_os(key)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn config_dir() -> Result<PathBuf> {
    if let Some(dir) = from_env("YAPPER_CONFIG_DIR") {
        return Ok(dir);
    }
    if let Some(dir) = from_env("XDG_CONFIG_HOME") {
        return Ok(dir.join("yapper"));
    }
    Ok(home()?.join(".config").join("yapper"))
}

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = from_env("YAPPER_DATA_DIR") {
        return Ok(dir);
    }
    if let Some(dir) = from_env("XDG_DATA_HOME") {
        return Ok(dir.join("yapper"));
    }
    Ok(home()?.join(".local").join("share").join("yapper"))
}

pub fn config_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("config.toml"))
}

pub fn system_prompt_file() -> Result<PathBuf> {
    Ok(config_dir()?.join("system_prompt.md"))
}

pub fn entries_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("entries"))
}

pub fn summaries_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("summaries"))
}

pub fn default_claude_projects_dir() -> Result<PathBuf> {
    Ok(home()?.join(".claude").join("projects"))
}

/// Where Claude Desktop keeps one directory per agent-mode session. macOS only —
/// elsewhere the path simply will not exist and the harvest comes back empty.
pub fn default_claude_desktop_dir() -> Result<PathBuf> {
    Ok(home()?
        .join("Library")
        .join("Application Support")
        .join("Claude")
        .join("local-agent-mode-sessions"))
}

/// Renders a path for display, collapsing the home directory to `~`.
pub fn abbreviate(path: &std::path::Path) -> String {
    let Ok(home) = home() else {
        return path.display().to_string();
    };
    match path.strip_prefix(&home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}
