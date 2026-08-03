use anyhow::{Context, Result, bail};
use serde_json::json;

/// Posts to a Slack incoming webhook. Callers must confirm with the user first —
/// a webhook post is immediate and cannot be recalled.
pub async fn post(webhook: &str, text: &str) -> Result<()> {
    let response = reqwest::Client::new()
        .post(webhook)
        .json(&json!({ "text": text }))
        .send()
        .await
        .context("posting to the Slack webhook")?;

    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        bail!("Slack returned {status}: {}", body.trim());
    }
    Ok(())
}

pub fn looks_like_webhook(url: &str) -> bool {
    url.starts_with("https://hooks.slack.com/")
}
