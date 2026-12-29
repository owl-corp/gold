//! Chat commands: paste text into the game's chat box..
use crate::{clipboard, hypr};
use anyhow::{anyhow, Result};
use std::time::Duration;

const PLACEHOLDER_LAST: &str = "@last";
/// Typing one of these first makes the game clear the chat box itself.
const AUTO_CLEAR: [char; 6] = ['#', '%', '@', '$', '&', '/'];
/// The game must read the clipboard within this time; after that the old contents come back.
const RESTORE_AFTER: Duration = Duration::from_millis(120);
const CTRL: &str = "Control_L";

pub async fn type_in_chat(game: gold_core::Game, text: &str, send: bool) -> Result<()> {
    let _guard = clipboard::BUSY
        .try_lock()
        .ok()
        .ok_or_else(|| anyhow!("the clipboard is busy with another command"))?;
    let saved = clipboard::read_text().await;

    let result = keys(game, text, send).await;

    // After a sent message the old clipboard stays replaced: if the game is slow and pastes
    // late, that must not put what the user had copied (a password, say) into public chat.
    // This is also avoided by not restoring the clipboard by default.
    if !send {
        tokio::time::sleep(RESTORE_AFTER).await;
        clipboard::restore(saved).await;
    }
    result
}

async fn keys(game: gold_core::Game, text: &str, send: bool) -> Result<()> {
    if let Some(rest) = text.strip_prefix(PLACEHOLDER_LAST) {
        // the character after "@last" (normally a space) is dropped
        clipboard::write_text(rest.get(1..).unwrap_or("")).await?;
        hypr::send_combo(game, CTRL, "Return").await?;
    } else if let Some(rest) = text.strip_suffix(PLACEHOLDER_LAST) {
        clipboard::write_text(rest).await?;
        hypr::send_combo(game, CTRL, "Return").await?;
        hypr::tap(game, "Home").await?;
        // pressed twice because a controller needs a second press to focus the input
        hypr::tap(game, "Home").await?;
        hypr::tap(game, "Delete").await?;
    } else {
        clipboard::write_text(text).await?;
        hypr::tap(game, "Return").await?;
        if !text.starts_with(AUTO_CLEAR) {
            hypr::send_combo(game, CTRL, "a").await?;
        }
    }

    hypr::send_combo(game, CTRL, "v").await?;

    if send {
        hypr::tap(game, "Return").await?;
        // restore the last chat
        hypr::tap(game, "Return").await?;
        hypr::tap(game, "Up").await?;
        hypr::tap(game, "Up").await?;
        hypr::tap(game, "Escape").await?;
    }
    Ok(())
}
