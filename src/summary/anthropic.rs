use anyhow::{Context, Result, bail};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;

use super::Sink;

const ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2023-06-01";
const MAX_TOKENS: u32 = 2048;

#[derive(Deserialize)]
struct Event {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    delta: Option<Delta>,
    #[serde(default)]
    error: Option<ApiError>,
}

#[derive(Deserialize)]
struct Delta {
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
struct ApiError {
    #[serde(default)]
    message: Option<String>,
}

pub async fn stream(
    api_key: &str,
    model: &str,
    system: &str,
    user: &str,
    sink: &Sink,
) -> Result<()> {
    let body = json!({
        "model": model,
        "max_tokens": MAX_TOKENS,
        "system": system,
        "stream": true,
        "messages": [{ "role": "user", "content": user }],
    });

    let response = reqwest::Client::new()
        .post(ENDPOINT)
        .header("x-api-key", api_key)
        .header("anthropic-version", API_VERSION)
        .header("content-type", "application/json")
        .json(&body)
        .send()
        .await
        .context("calling the Anthropic API")?;

    let status = response.status();
    if !status.is_success() {
        let detail = response.text().await.unwrap_or_default();
        bail!("Anthropic API returned {status}: {}", detail.trim());
    }

    let mut stream = response.bytes_stream();
    let mut buffer = String::new();
    let mut produced = false;

    while let Some(chunk) = stream.next().await {
        let chunk = chunk.context("reading the Anthropic response stream")?;
        buffer.push_str(&String::from_utf8_lossy(&chunk));

        // Server-sent events arrive as newline-delimited `field: value` lines; an
        // event can straddle chunks, so only consume up to the last newline.
        while let Some(newline) = buffer.find('\n') {
            let line = buffer[..newline].trim_end_matches('\r').to_string();
            buffer.drain(..=newline);

            let Some(payload) = line.strip_prefix("data:") else {
                continue;
            };
            let payload = payload.trim();
            if payload.is_empty() || payload == "[DONE]" {
                continue;
            }
            let Ok(event) = serde_json::from_str::<Event>(payload) else {
                continue;
            };
            match event.kind.as_str() {
                "content_block_delta" => {
                    if let Some(text) = event.delta.and_then(|delta| delta.text) {
                        produced = true;
                        sink.text(text);
                    }
                }
                "error" => {
                    let message = event
                        .error
                        .and_then(|err| err.message)
                        .unwrap_or_else(|| "unknown streaming error".to_string());
                    bail!("Anthropic API error: {message}");
                }
                _ => {}
            }
        }
    }

    if !produced {
        bail!("the Anthropic API returned no text");
    }
    Ok(())
}
