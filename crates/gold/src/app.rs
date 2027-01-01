//! State shared by every command: game data, HTTP client, league and cached prices.
use crate::config::Config;
use crate::session::Session;
use anyhow::{anyhow, Context, Result};
use gold_core::data::GameData;
use gold_core::leagues;
use gold_core::price_check::filters::presets::PresetOptions;
use gold_core::price_check::ninja::NinjaDb;
use gold_core::price_check::trade::client::TradeClient;
use gold_core::Game;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::Mutex;

pub struct GameState {
    pub data: Arc<GameData>,
    pub trade: TradeClient,
    league: Mutex<Option<String>>,
    ninja: Mutex<Option<Arc<NinjaDb>>>,
}

impl GameState {
    fn new(game: Game, data: GameData, client: &gold_core::http::Client) -> Self {
        Self {
            data: Arc::new(data),
            trade: TradeClient::for_game(game, client.clone(), std::time::Duration::from_secs(2)),
            league: Mutex::new(None),
            ninja: Mutex::new(None),
        }
    }
}

pub struct App {
    pub client: gold_core::http::Client,
    jar: gold_core::http::SessionJar,
    session_lock: parking_lot::Mutex<()>,
    has_session: AtomicBool,
    pub session: parking_lot::Mutex<Option<Session>>,
    poe1: GameState,
    poe2: Option<GameState>,
    config: Config,
    /// Bumped whenever the overlay is replaced or closed, so late results are dropped.
    epoch: AtomicU64,
}

impl App {
    pub fn new(config: Config) -> Result<Self> {
        let extra = crate::config::extra_data_dir();
        let dir1 = config.data_dir_for(Game::Poe1);
        let data1 = GameData::load_for(Game::Poe1, &dir1, extra.as_deref())
            .with_context(|| format!("loading PoE 1 game data from {}", dir1.display()))?;

        let contact = config.contact.clone().unwrap_or_else(|| "unset".into());
        let sess = config.effective_poesessid();
        let has_session = AtomicBool::new(sess.is_some());
        let (client, jar) = gold_core::http::client_with_jar(&contact, sess.as_deref())?;

        let dir2 = config.data_dir_for(Game::Poe2);
        let poe2 = match GameData::load_for(Game::Poe2, &dir2, extra.as_deref()) {
            Ok(data2) => Some(GameState::new(Game::Poe2, data2, &client)),
            Err(e) => {
                eprintln!("warning: PoE 2 game data not loaded from {}: {e:#}", dir2.display());
                None
            }
        };

        Ok(Self {
            poe1: GameState::new(Game::Poe1, data1, &client),
            poe2,
            client,
            jar,
            session_lock: parking_lot::Mutex::new(()),
            has_session,
            session: parking_lot::Mutex::new(None),
            config,
            epoch: AtomicU64::new(0),
        })
    }

    pub fn game(&self, game: Game) -> Result<&GameState> {
        match game {
            Game::Poe1 => Ok(&self.poe1),
            Game::Poe2 => self
                .poe2
                .as_ref()
                .ok_or_else(|| anyhow!("PoE 2 game data is not installed")),
        }
    }

    /// Starts a new overlay generation and returns its id.
    pub fn next_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn is_current(&self, epoch: u64) -> bool {
        self.epoch.load(Ordering::SeqCst) == epoch
    }

    pub async fn league(&self, game: Game) -> Result<String> {
        let state = self.game(game)?;
        let mut cached = state.league.lock().await;
        if let Some(l) = cached.as_ref() {
            return Ok(l.clone());
        }
        let configured = match game {
            Game::Poe1 => self.config.league.as_ref(),
            Game::Poe2 => self.config.poe2.league.as_ref(),
        };
        let league = if let Some(l) = configured {
            l.clone()
        } else {
            let all = leagues::load_for(&self.client, game).await?;
            leagues::default_league_for(&all, game)
                .context("no trade leagues")?
                .to_string()
        };
        *cached = Some(league.clone());
        drop(cached);
        Ok(league)
    }

    /// Your trade account name, to mark your own listings.
    pub fn account_name(&self) -> Option<&str> {
        self.config.account_name.as_deref()
    }

    pub fn has_poesessid(&self) -> bool {
        self.has_session.load(Ordering::SeqCst)
    }

    /// Updates `POESESSID` on the live HTTP client (and persists it to `$XDG_STATE_HOME/gold/poesessid`).
    pub fn update_poesessid(&self, poesessid: &str) -> Result<()> {
        let _guard = self.session_lock.lock();
        crate::config::save_poesessid(poesessid)?;
        self.jar.set_poesessid(poesessid)?;
        self.has_session.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Search defaults from the config.
    pub fn preset_options(&self, game: Game, league: String) -> PresetOptions {
        let currency = match game {
            Game::Poe1 => self.config.default_currency.clone(),
            Game::Poe2 => self.config.poe2.default_currency.clone(),
        };
        PresetOptions {
            league,
            currency,
            collapse_listings: if self.config.collapse_listings.as_deref() == Some("app") {
                "app"
            } else {
                "api"
            },
            activate_stock_filter: self.config.activate_stock_filter,
        }
    }

    /// poe.ninja prices for the league, refreshed when they get old.
    pub async fn ninja(&self, game: Game) -> Result<Arc<NinjaDb>> {
        let league = self.league(game).await?;
        let state = self.game(game)?;
        let mut cached = state.ninja.lock().await;
        if let Some(db) = cached.as_ref().filter(|db| db.league() == league && !db.is_stale()) {
            return Ok(db.clone());
        }
        let core_currency = match game {
            Game::Poe1 => None,
            Game::Poe2 => self.config.poe2.core_currency.as_deref(),
        };
        let db = Arc::new(NinjaDb::fetch_for(game, &self.client, &league, core_currency).await?);
        *cached = Some(db.clone());
        drop(cached);
        Ok(db)
    }
}
