use anyhow::{Context, Result};

/// Copies to the system clipboard. On macOS the pasteboard keeps the text after
/// yapper exits; under bare X11 the selection dies with the process, which is a
/// property of X11 rather than something we can fix here.
pub fn copy(text: &str) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new().context("opening the system clipboard")?;
    clipboard
        .set_text(text.to_owned())
        .context("writing to the system clipboard")
}
