use std::process::Stdio;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

use super::Sink;

/// Drives `claude -p` in headless mode. The prompt goes over stdin rather than as
/// an argument: a day's digest can run to tens of kilobytes, past the point where
/// argv is comfortable.
pub async fn stream(model: &str, system: &str, user: &str, sink: &Sink) -> Result<()> {
    let mut child = Command::new("claude")
        .arg("--print")
        .arg("--model")
        .arg(model)
        .arg("--system-prompt")
        .arg(system)
        // Without this, Claude Code prepends its own environment preamble and the
        // model starts behaving like a coding agent instead of a summariser.
        .arg("--exclude-dynamic-system-prompt-sections")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("could not run `claude` — is the Claude Code CLI on your PATH?")?;

    let mut stdin = child.stdin.take().context("claude stdin was not piped")?;
    let payload = user.to_string();
    // Writing on a task keeps a large prompt from deadlocking against a child
    // that is already producing output.
    let writer = tokio::spawn(async move {
        stdin.write_all(payload.as_bytes()).await?;
        stdin.shutdown().await
    });

    let mut stdout = child.stdout.take().context("claude stdout was not piped")?;
    let mut stderr = child.stderr.take().context("claude stderr was not piped")?;
    let errors = tokio::spawn(async move {
        let mut buf = String::new();
        let _ = stderr.read_to_string(&mut buf).await;
        buf
    });

    let mut pending: Vec<u8> = Vec::new();
    let mut buf = [0u8; 4096];
    let mut produced = false;
    loop {
        let read = stdout.read(&mut buf).await.context("reading claude output")?;
        if read == 0 {
            break;
        }
        pending.extend_from_slice(&buf[..read]);
        // A read can split a multi-byte character, so only emit the valid prefix
        // and carry the remainder into the next round.
        let valid = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(err) => err.valid_up_to(),
        };
        if valid > 0 {
            let text = String::from_utf8_lossy(&pending[..valid]).to_string();
            pending.drain(..valid);
            produced = true;
            sink.text(text);
        }
    }

    let status = child.wait().await.context("waiting for claude")?;
    let _ = writer.await;
    let stderr = errors.await.unwrap_or_default();

    if !status.success() {
        let detail = stderr.trim();
        if detail.is_empty() {
            bail!("claude exited with {status}");
        }
        bail!("claude exited with {status}: {detail}");
    }
    if !produced {
        bail!("claude produced no output");
    }
    Ok(())
}
