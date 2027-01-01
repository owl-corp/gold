//! `~/.config/gold/config.toml`. Hotkeys are not here: they live in the Hyprland config.
use serde::Deserialize;
use std::path::PathBuf;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Poe2Config {
    /// `PoE` 2 trade league. Default: the current challenge league.
    pub league: Option<String>,
    /// Directory holding `poe2/en/{items,stats}.ndjson` and `client_strings.json`.
    pub data_dir: Option<PathBuf>,
    /// Price `PoE` 2 listings in this currency (e.g. "exalted" or "divine"); default: any.
    pub default_currency: Option<String>,
    /// Base currency for `PoE` 2 poe.ninja prices: "exalted" (default) or "chaos".
    pub core_currency: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Config {
    /// How GGG can reach you if the client misbehaves; goes into the User-Agent.
    pub contact: Option<String>,
    /// Trade league. Default: the current challenge league.
    pub league: Option<String>,
    /// Directory holding `en/{items,stats}.ndjson` and `client_strings.json`.
    pub data_dir: Option<PathBuf>,
    /// Session cookie, only needed for searches the site restricts to logged-in users.
    pub poesessid: Option<String>,
    /// Price listings in this currency (a trade site currency id such as "divine"); default: any.
    pub default_currency: Option<String>,
    /// "api" (the trade site collapses duplicate listings, default) or "app" (no collapsing).
    pub collapse_listings: Option<String>,
    /// Turn on the stack size filter for stacked currency items.
    pub activate_stock_filter: bool,
    /// Your account name; your own listings are marked in the results.
    pub account_name: Option<String>,
    /// Optional Path of Exile 2 overrides.
    pub poe2: Poe2Config,
}

/// `$<var>`, else `$HOME/<home_rel>` (an XDG base directory).
pub fn xdg_dir(var: &str, home_rel: &str) -> Option<PathBuf> {
    std::env::var_os(var)
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(home_rel)))
}

/// `$XDG_RUNTIME_DIR`, which has no `$HOME` fallback.
pub fn xdg_runtime_dir() -> anyhow::Result<PathBuf> {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow::anyhow!("XDG_RUNTIME_DIR not set"))
}

fn config_path() -> Option<PathBuf> {
    Some(xdg_dir("XDG_CONFIG_HOME", ".config")?.join("gold/config.toml"))
}

impl Config {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        let Ok(text) = std::fs::read_to_string(&path) else {
            return Self::default();
        };
        let config: Self = toml::from_str(&text).unwrap_or_else(|e| {
            // toml errors quote the offending line, which may hold the session id
            eprintln!(
                "{}: invalid config ({})",
                path.display(),
                e.span()
                    .map_or_else(|| "unknown position".into(), |s| format!("bytes {}-{}", s.start, s.end))
            );
            Self::default()
        });
        if config.poesessid.is_some() && is_readable_by_others(&path) {
            eprintln!(
                "warning: {} holds your session id; run `chmod 600` on it",
                path.display()
            );
        }
        config
    }

    /// Config, then `$GOLD_DATA_DIR`, then the data next to the installed binary,
    /// then the checkout this was built from.
    pub fn data_dir(&self) -> PathBuf {
        if let Some(d) = &self.data_dir {
            return d.clone();
        }
        if let Some(d) = std::env::var_os("GOLD_DATA_DIR") {
            return d.into();
        }
        if let Some(d) = std::env::current_exe()
            .ok()
            .and_then(|e| Some(e.parent()?.parent()?.join("share/gold/data")))
        {
            if d.is_dir() {
                return d;
            }
        }
        PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"))
    }

    pub fn data_dir_for(&self, game: gold_core::Game) -> PathBuf {
        if game == gold_core::Game::Poe2 {
            if let Some(d) = &self.poe2.data_dir {
                return d.clone();
            }
        }
        self.data_dir()
    }

    /// Runtime `POESESSID`: prefers the synced `$XDG_STATE_HOME/gold/poesessid` over `config.toml`.
    pub fn effective_poesessid(&self) -> Option<String> {
        load_saved_poesessid().or_else(|| self.poesessid.clone())
    }
}

/// Where `gold data update` writes the extra data: `$XDG_DATA_HOME/gold/data`.
pub fn extra_data_dir() -> Option<PathBuf> {
    Some(xdg_dir("XDG_DATA_HOME", ".local/share")?.join("gold/data"))
}

/// Where `gold stash` caches synced `PoE` 2 stash state and snapshots: `$XDG_STATE_HOME/gold/stash`.
pub fn stash_state_dir() -> Option<PathBuf> {
    Some(xdg_dir("XDG_STATE_HOME", ".local/state")?.join("gold/stash"))
}

/// Where synced or overlay-entered `POESESSID` is stored (`0600`): `$XDG_STATE_HOME/gold/poesessid`.
pub fn poesessid_path() -> Option<PathBuf> {
    Some(xdg_dir("XDG_STATE_HOME", ".local/state")?.join("gold/poesessid"))
}

/// Reads `$XDG_STATE_HOME/gold/poesessid` if present and non-empty.
pub fn load_saved_poesessid() -> Option<String> {
    let text = std::fs::read_to_string(poesessid_path()?).ok()?;
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

/// Writes `POESESSID` atomically with `0600` permissions to `$XDG_STATE_HOME/gold/poesessid`.
pub fn save_poesessid(value: &str) -> anyhow::Result<PathBuf> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

    let id = value.trim();
    if !gold_core::http::is_valid_poesessid(id) {
        anyhow::bail!("invalid POESESSID");
    }
    let path = poesessid_path().ok_or_else(|| anyhow::anyhow!("no HOME or XDG_STATE_HOME"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
    let tmp = path.with_file_name(format!(".poesessid.tmp.{}.{n}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&tmp)?;
    let write_res = file.write_all(id.as_bytes()).and_then(|()| file.sync_all());
    drop(file);
    if let Err(e) = write_res.and_then(|()| std::fs::rename(&tmp, &path)) {
        drop(std::fs::remove_file(&tmp));
        return Err(e.into());
    }
    Ok(path)
}

fn is_readable_by_others(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o077 != 0)
}
