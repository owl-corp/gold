//! The HTTP client shared by every request to GGG and poe.ninja.
use anyhow::{bail, Result};
use std::sync::Arc;
use std::time::Duration;

pub use reqwest::Client;

/// Validates that `id` is a safe `POESESSID` cookie token (non-empty ASCII alphanumeric, `-`, or `_`).
#[must_use]
pub fn is_valid_poesessid(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Live cookie jar for updating `POESESSID` on an already-running `Client`.
#[derive(Clone)]
pub struct SessionJar(Arc<reqwest::cookie::Jar>);

impl SessionJar {
    /// Updates `POESESSID` scoped strictly to `www.pathofexile.com`.
    pub fn set_poesessid(&self, poesessid: &str) -> Result<()> {
        let id = poesessid.trim();
        if id.is_empty() {
            return Ok(());
        }
        if !is_valid_poesessid(id) {
            bail!("invalid POESESSID");
        }
        let site = reqwest::Url::parse("https://www.pathofexile.com/")?;
        // Omit `Domain=` so the cookie is strictly host-only (RFC 6265 §5.3).
        self.0.add_cookie_str(&format!("POESESSID={id}; Path=/; Secure"), &site);
        Ok(())
    }
}

/// `contact` goes into the User-Agent, because GGG asks API clients to identify themselves.
///
/// `poesessid` (optional) logs the client in on pathofexile.com; the cookie is tied to
/// that domain, so it is never sent to poe.ninja.
pub fn client(contact: &str, poesessid: Option<&str>) -> Result<Client> {
    Ok(client_with_jar(contact, poesessid)?.0)
}

/// Like [`client`], also returning a [`SessionJar`] so `POESESSID` can be updated at runtime.
pub fn client_with_jar(contact: &str, poesessid: Option<&str>) -> Result<(Client, SessionJar)> {
    let agent = format!("gold-native/{} (contact: {contact})", env!("CARGO_PKG_VERSION"));
    let jar = SessionJar(Arc::new(reqwest::cookie::Jar::default()));
    if let Some(id) = poesessid {
        jar.set_poesessid(id)?;
    }
    // reqwest has no timeouts by default; without them a server that accepts the
    // connection but never answers would stall every price check
    let client = Client::builder()
        .user_agent(agent)
        .cookie_provider(jar.0.clone())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(20))
        .build()?;
    Ok((client, jar))
}
