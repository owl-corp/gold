//! `PoE` 2 stash valuation: CLI (`gold stash ...`) and overlay (`gold ctl stash`).
use crate::app::App;
use crate::config::{self, Config};
use crate::flow;
use crate::hypr;
use crate::ui::{Action, Ui};
use crate::view::{self, Placement, StashRowView, StashView, View};
use anyhow::{anyhow, bail, Context, Result};
use gold_core::leagues;
use gold_core::price_check::ninja::{display_rounding, NinjaDb};
use gold_core::price_check::trade::client::TradeClient;
use gold_core::stash::sync::{sync_stash, SyncOptions, SyncOutcome, SyncPhase, SyncProgress};
use gold_core::stash::{
    cache_slug, format_elapsed, format_signed_value, format_value, now_unix, summarize, StashState, StashSummary,
};
use gold_core::Game;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StashMode {
    #[default]
    Tabs,
    Categories,
    Items,
}

impl StashMode {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Tabs => "tabs",
            Self::Categories => "categories",
            Self::Items => "items",
        }
    }

    fn parse(s: &str) -> Option<Self> {
        match s {
            "tabs" => Some(Self::Tabs),
            "categories" => Some(Self::Categories),
            "items" => Some(Self::Items),
            _ => None,
        }
    }
}

pub struct StashSession {
    pub epoch: u64,
    pub league: String,
    pub account: String,
    pub cache_path: PathBuf,
    pub state: StashState,
    pub ninja: Option<Result<Arc<NinjaDb>, String>>,
    pub mode: StashMode,
    pub status: String,
    pub syncing: bool,
    pub sync_gen: u64,
    pub prompt_session: bool,
    pub note: Option<String>,
    pub place: Placement,
}

fn cache_path(league: &str, account: &str) -> Result<PathBuf> {
    let dir = config::stash_state_dir().ok_or_else(|| anyhow!("no HOME or XDG_STATE_HOME"))?;
    Ok(dir.join(cache_slug(league, account)))
}

fn format_progress(p: &SyncProgress) -> String {
    match p.phase {
        SyncPhase::Searching => format!(
            "Searching {} ({} searches, {} found)...",
            p.bucket, p.searches_done, p.discovered
        ),
        SyncPhase::Fetching => format!(
            "Fetching {}/{} new listings ({} cached)...",
            p.fetched, p.to_fetch, p.cached_hits
        ),
        SyncPhase::Done => format!("Synced {} listings ({} searches)", p.discovered, p.searches_done),
        SyncPhase::RateLimited => p.retry_after_secs.map_or_else(
            || "Rate limited; partial progress saved".into(),
            |s| format!("Rate limited; retry in {s}s (partial progress saved)"),
        ),
    }
}

fn format_delta(summary: &StashSummary) -> String {
    let Some(d) = &summary.delta else {
        return String::new();
    };
    let change = format_signed_value(d.delta_core, summary.divine_rate, summary.core_unit);
    let elapsed = format_elapsed(d.elapsed_secs);
    d.per_hour_core.map_or_else(
        || format!("{change} over {elapsed}"),
        |rate| {
            let per_h = format_signed_value(rate, summary.divine_rate, summary.core_unit);
            format!("{change} ({per_h}/h over {elapsed})")
        },
    )
}

fn format_secondary(summary: &StashSummary) -> String {
    let primary_is_div = summary
        .divine_rate
        .is_some_and(|r| summary.total_core.abs() >= r * 0.95);
    if primary_is_div {
        format!("{} {}", display_rounding(summary.total_core, false), summary.core_unit)
    } else if let Some(div) = summary.total_div {
        format!("{} div", display_rounding(div, false))
    } else {
        String::new()
    }
}

// ---------------------------------------------------------------------------
// CLI: `gold stash [sync|show|history] [flags]`
// ---------------------------------------------------------------------------

struct CliOpts {
    subcmd: &'static str,
    full: bool,
    json_out: bool,
    sections: Vec<StashMode>,
    limit: usize,
}

fn parse_cli(args: &[String]) -> Result<CliOpts> {
    let (subcmd, flags) = match args.first().map(String::as_str) {
        Some("sync") => ("sync", args.get(1..).unwrap_or_default()),
        Some("show") => ("show", args.get(1..).unwrap_or_default()),
        Some("history") => ("history", args.get(1..).unwrap_or_default()),
        _ => ("sync", args),
    };
    let mut opts = CliOpts {
        subcmd,
        full: false,
        json_out: false,
        sections: Vec::new(),
        limit: 20,
    };
    let mut i = 0;
    while i < flags.len() {
        match flags.get(i).map(String::as_str) {
            Some("--full") => opts.full = true,
            Some("--json") => opts.json_out = true,
            Some("--tabs") => opts.sections.push(StashMode::Tabs),
            Some("--categories") => opts.sections.push(StashMode::Categories),
            Some("--items") => opts.sections.push(StashMode::Items),
            Some("--limit") => {
                i += 1;
                opts.limit = flags
                    .get(i)
                    .ok_or_else(|| anyhow!("--limit requires a number"))?
                    .parse()
                    .context("invalid --limit")?;
            }
            Some(other) => bail!("unknown flag: {other}\nusage: gold stash [sync|show|history] [--full] [--tabs] [--categories] [--items] [--limit N] [--json]"),
            None => break,
        }
        i += 1;
    }
    if opts.sections.is_empty() {
        opts.sections = vec![StashMode::Tabs, StashMode::Items];
    }
    Ok(opts)
}

pub async fn cli(args: &[String]) -> Result<()> {
    let opts = parse_cli(args)?;
    let config = Config::load();
    let account = config.account_name.as_deref().ok_or_else(|| {
        anyhow!("account_name is not set in ~/.config/gold/config.toml (e.g. account_name = \"Name#1234\")")
    })?;
    let contact = config.contact.clone().unwrap_or_else(|| "unset".into());
    let poesessid = config.effective_poesessid();
    let client = gold_core::http::client(&contact, poesessid.as_deref())?;

    let league = if let Some(l) = &config.poe2.league {
        l.clone()
    } else {
        let all = leagues::load_for(&client, Game::Poe2).await?;
        leagues::default_league_for(&all, Game::Poe2)
            .context("no PoE 2 trade leagues")?
            .to_string()
    };

    let path = cache_path(&league, account)?;
    let mut state = StashState::load_or_new(&path, &league, account);

    if opts.subcmd == "history" {
        print_history(&state, config.poe2.core_currency.as_deref().unwrap_or("exalted"));
        return Ok(());
    }

    let ninja = NinjaDb::fetch_for(Game::Poe2, &client, &league, config.poe2.core_currency.as_deref())
        .await
        .context("fetching poe.ninja PoE 2 prices")?;

    if opts.subcmd == "sync" {
        if poesessid.is_none() {
            eprintln!("note: POESESSID is not set; GGG may require login for whole-stash searches");
        }
        let trade = TradeClient::for_game(Game::Poe2, client.clone(), Duration::from_secs(2));
        let sync_opts = SyncOptions {
            full: opts.full,
            ..SyncOptions::default()
        };
        let outcome = sync_stash(&trade, &league, account, &mut state, sync_opts, |p, _| {
            if !opts.json_out {
                eprintln!("{}", format_progress(p));
            }
        })
        .await?;

        let now = now_unix();
        let summary = summarize(&state, &ninja, now);
        if matches!(outcome, SyncOutcome::Completed { truncated: false, .. }) {
            state.record_snapshot(&summary, now);
        }
        state.save(&path)?;

        if let SyncOutcome::RateLimited {
            retry_after_secs,
            message,
            ..
        } = outcome
        {
            if !opts.json_out {
                eprintln!(
                    "rate limited ({message}){}; saved partial cache to {}",
                    retry_after_secs.map_or_else(String::new, |s| format!(" — retry in {s}s")),
                    path.display()
                );
            }
        }
    }

    let summary = summarize(&state, &ninja, now_unix());
    if opts.json_out {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        print_summary(
            &state,
            &summary,
            opts.sections.contains(&StashMode::Tabs),
            opts.sections.contains(&StashMode::Categories),
            opts.sections.contains(&StashMode::Items),
            opts.limit,
        );
    }
    Ok(())
}

fn print_summary(
    state: &StashState,
    summary: &StashSummary,
    show_tabs: bool,
    show_cats: bool,
    show_items: bool,
    limit: usize,
) {
    let total = format_value(summary.total_core, summary.divine_rate, summary.core_unit);
    let secondary = format_secondary(summary);
    let delta = format_delta(summary);

    println!("PoE 2 Stash — {} ({})", state.league, state.account);
    if secondary.is_empty() {
        print!("Total: {total}");
    } else {
        print!("Total: {total} ({secondary})");
    }
    if !delta.is_empty() {
        print!(" | {delta}");
    }
    println!();

    let synced = state.last_sync.map_or_else(
        || "never synced".into(),
        |ts| format!("synced {} ago", format_elapsed(now_unix() - ts)),
    );
    let partial = if state.incomplete { " [partial]" } else { "" };
    println!(
        "Items: {} ({} priced) across {} tabs | {synced}{partial}",
        summary.item_count, summary.priced_count, summary.tab_count
    );

    if show_tabs && !summary.tabs.is_empty() {
        println!("\nTabs");
        for t in summary.tabs.iter().take(limit) {
            let val = format_value(t.total_core, summary.divine_rate, summary.core_unit);
            println!("  {:<28} {:>10}  ({} items)", t.name, val, t.item_count);
        }
    }

    if show_cats && !summary.categories.is_empty() {
        println!("\nCategories");
        for c in summary.categories.iter().take(limit) {
            let val = format_value(c.total_core, summary.divine_rate, summary.core_unit);
            println!("  {:<28} {:>10}  ({} items)", c.name, val, c.item_count);
        }
    }

    if show_items && !summary.items.is_empty() {
        println!("\nTop Items");
        for it in summary.items.iter().take(limit) {
            let val = format_value(it.total_core, summary.divine_rate, summary.core_unit);
            println!("  {:<32} x{:<5} {:>10}  [{}]", it.name, it.quantity, val, it.tab);
        }
    }
}

fn print_history(state: &StashState, core_currency: &str) {
    let unit = if core_currency == "chaos" { "c" } else { "ex" };
    if state.snapshots.is_empty() {
        println!(
            "No snapshots yet for {} ({}). Run `gold stash` first.",
            state.league, state.account
        );
        return;
    }
    println!("Stash History — {} ({})", state.league, state.account);
    let now = now_unix();
    let mut prev: Option<f64> = None;
    for snap in state.snapshots.iter().rev().take(30).rev() {
        let age = format_elapsed(now - snap.timestamp);
        let val = format_value(snap.total_core, snap.divine_rate, unit);
        let diff = prev.map_or_else(String::new, |p| {
            format!(
                " ({})",
                format_signed_value(snap.total_core - p, snap.divine_rate, unit)
            )
        });
        println!(
            "  {:>8} ago  {:>10}{:<14}  {} items / {} tabs",
            age, val, diff, snap.item_count, snap.tab_count
        );
        prev = Some(snap.total_core);
    }
}

// ---------------------------------------------------------------------------
// Daemon / Overlay: `gold ctl stash`
// ---------------------------------------------------------------------------

fn update<R>(app: &App, epoch: u64, f: impl FnOnce(&mut StashSession) -> R) -> Option<R> {
    let mut guard = app.stash.lock();
    guard.as_mut().filter(|s| s.epoch == epoch).map(f)
}

fn show(app: &App, ui: &Ui, epoch: u64) {
    let guard = app.stash.lock();
    if let Some(s) = guard.as_ref().filter(|s| s.epoch == epoch && app.is_current(epoch)) {
        ui.show(&render_view(s));
    }
}

pub async fn open_overlay(app: &Arc<App>, ui: &Ui, force: bool) -> Result<()> {
    if ui.clients() == 0 {
        bail!("no overlay connected (is the Quickshell overlay running?)");
    }
    if !force && hypr::active_game().await?.is_none() {
        bail!("Path of Exile is not the focused window");
    }
    let place = flow::placement().await?;
    let epoch = app.next_epoch();

    let Some(account) = app.account_name().map(str::to_string) else {
        let _guard = app.stash.lock();
        if app.is_current(epoch) {
            ui.show(&view::error_view(
                &place,
                "Account name not configured",
                vec![
                    "Set account_name = \"Name#1234\" in ~/.config/gold/config.toml".into(),
                    "Also set poesessid = \"...\" if GGG requires login for stash searches.".into(),
                ],
            ));
        }
        return Ok(());
    };

    let league = match app.league(Game::Poe2).await {
        Ok(l) => l,
        Err(e) => {
            let _guard = app.stash.lock();
            if app.is_current(epoch) {
                ui.show(&view::error_view(
                    &place,
                    "PoE 2 league unavailable",
                    vec![format!("{e:#}")],
                ));
            }
            return Ok(());
        }
    };

    let path = cache_path(&league, &account)?;
    let state = StashState::load_or_new(&path, &league, &account);
    let is_empty = state.items.is_empty();
    let has_sess = app.has_poesessid();
    let note = (!has_sess).then(|| "Paste POESESSID below so GGG allows whole-stash searches.".into());

    {
        let mut guard = app.stash.lock();
        if !app.is_current(epoch) {
            return Ok(());
        }
        *guard = Some(StashSession {
            epoch,
            league,
            account,
            cache_path: path,
            state,
            ninja: None,
            mode: StashMode::Tabs,
            status: if is_empty && has_sess {
                "Starting initial sync...".into()
            } else if is_empty {
                "Waiting for POESESSID".into()
            } else {
                "Loaded cached stash".into()
            },
            syncing: false,
            sync_gen: 0,
            prompt_session: !has_sess,
            note,
            place,
        });
    }
    show(app, ui, epoch);

    // Fetch poe.ninja prices in the background.
    let (a, u) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let ninja = a.ninja(Game::Poe2).await.map_err(|e| format!("{e:#}"));
        update(&a, epoch, |s| s.ninja = Some(ninja));
        show(&a, &u, epoch);
    });

    if is_empty && has_sess {
        start_sync(app, ui, epoch, false);
    }
    Ok(())
}

fn finish_sync(
    outcome: Result<SyncOutcome>,
    mut state: StashState,
    path: &std::path::Path,
    ninja: Option<&NinjaDb>,
) -> (Option<StashState>, String) {
    match outcome {
        Ok(SyncOutcome::Completed {
            searches_done,
            discovered,
            cached_hits,
            fetched,
            removed,
            truncated,
        }) => {
            if !truncated {
                if let Some(db) = ninja {
                    let now = now_unix();
                    let summary = summarize(&state, db, now);
                    state.record_snapshot(&summary, now);
                }
            }
            let save_err = state.save(path).err().map(|e| format!("{e:#}"));
            let msg = if truncated {
                format!("Partial sync: {discovered} items ({searches_done} searches) — hit search cap")
            } else {
                format!("Synced {discovered} items (+{fetched} new, {cached_hits} cached, -{removed} removed)")
            };
            (
                Some(state),
                save_err.map_or(msg, |e| format!("Synced (save failed: {e})")),
            )
        }
        Ok(SyncOutcome::RateLimited {
            retry_after_secs,
            message,
            ..
        }) => {
            let save_note = match state.save(path) {
                Ok(()) => "partial progress saved".into(),
                Err(e) => format!("save failed: {e:#}"),
            };
            let msg = retry_after_secs.map_or_else(
                || format!("Rate limited ({message}); {save_note}"),
                |secs| format!("Rate limited; retry in {secs}s ({save_note})"),
            );
            (Some(state), msg)
        }
        Err(e) => (None, format!("Sync failed: {e:#}")),
    }
}

fn start_sync(app: &Arc<App>, ui: &Ui, epoch: u64, full: bool) {
    let snapshot = {
        let mut guard = app.stash.lock();
        let Some(s) = guard.as_mut().filter(|s| s.epoch == epoch) else {
            return;
        };
        if s.syncing {
            return;
        }
        s.syncing = true;
        s.sync_gen += 1;
        s.status = "Starting sync...".into();
        let snap = (
            s.league.clone(),
            s.account.clone(),
            s.cache_path.clone(),
            s.state.clone(),
            s.sync_gen,
        );
        drop(guard);
        snap
    };
    show(app, ui, epoch);

    let (app, ui) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let (league, account, path, mut state, generation) = snapshot;
        let trade = match app.game(Game::Poe2) {
            Ok(g) => &g.trade,
            Err(e) => {
                update(&app, epoch, |s| {
                    if s.sync_gen == generation {
                        s.syncing = false;
                        s.status = format!("Error: {e:#}");
                    }
                });
                show(&app, &ui, epoch);
                return;
            }
        };

        let opts = SyncOptions {
            full,
            ..SyncOptions::default()
        };
        let outcome = sync_stash(trade, &league, &account, &mut state, opts, |progress, partial_state| {
            update(&app, epoch, |s| {
                if s.sync_gen == generation {
                    s.status = format_progress(progress);
                    s.state = partial_state.clone();
                }
            });
            show(&app, &ui, epoch);
        })
        .await;

        let ninja = app.ninja(Game::Poe2).await.ok();
        let (new_state, status) = finish_sync(outcome, state, &path, ninja.as_deref());
        let auth_error = status.contains("401")
            || status.contains("403")
            || status.to_lowercase().contains("unauthorized")
            || status.to_lowercase().contains("logged in");
        update(&app, epoch, |s| {
            if s.sync_gen == generation {
                s.syncing = false;
                if let Some(st) = new_state {
                    s.state = st;
                }
                if auth_error {
                    s.prompt_session = true;
                }
                s.status = status;
            }
        });
        show(&app, &ui, epoch);
    });
}

/// Handles stash-specific overlay actions. Returns `true` if handled.
pub fn handle_action(app: &Arc<App>, ui: &Ui, action: &Action) -> bool {
    match action {
        Action::StashSync { epoch, full } => {
            if app.is_current(*epoch) && app.stash.lock().as_ref().is_some_and(|s| s.epoch == *epoch) {
                start_sync(app, ui, *epoch, *full);
            }
            true
        }
        Action::StashMode { epoch, mode } => {
            if app.is_current(*epoch) {
                if let Some(parsed) = StashMode::parse(mode) {
                    update(app, *epoch, |s| s.mode = parsed);
                    show(app, ui, *epoch);
                }
            }
            true
        }
        Action::StashPromptSession { epoch } => {
            if app.is_current(*epoch) {
                update(app, *epoch, |s| s.prompt_session = !s.prompt_session);
                show(app, ui, *epoch);
            }
            true
        }
        Action::StashSetSession { epoch, poesessid } => {
            if app.is_current(*epoch) {
                match app.update_poesessid(poesessid) {
                    Ok(()) => {
                        update(app, *epoch, |s| {
                            s.prompt_session = false;
                            s.note = None;
                            s.status = "Saved POESESSID".into();
                        });
                        show(app, ui, *epoch);
                        start_sync(app, ui, *epoch, false);
                    }
                    Err(e) => {
                        update(app, *epoch, |s| s.status = format!("Invalid POESESSID: {e:#}"));
                        show(app, ui, *epoch);
                    }
                }
            }
            true
        }
        _ => false,
    }
}

pub fn render_view(s: &StashSession) -> View {
    let title = format!("PoE 2 Stash — {}", s.league);
    let subtitle = s.account.clone();

    let (total, secondary_total, delta, meta, rows) = match &s.ninja {
        None => (
            "Loading prices...".into(),
            String::new(),
            String::new(),
            format!("{} cached listings", s.state.items.len()),
            Vec::new(),
        ),
        Some(Err(e)) => (
            "poe.ninja unavailable".into(),
            String::new(),
            String::new(),
            e.clone(),
            Vec::new(),
        ),
        Some(Ok(ninja)) => {
            let summary = summarize(&s.state, ninja, now_unix());
            let total = format_value(summary.total_core, summary.divine_rate, summary.core_unit);
            let secondary = format_secondary(&summary);
            let delta = format_delta(&summary);
            let synced = s.state.last_sync.map_or_else(
                || "not synced yet".into(),
                |ts| format!("synced {} ago", format_elapsed(now_unix() - ts)),
            );
            let partial = if s.state.incomplete { " · partial" } else { "" };
            let meta = format!(
                "{} items ({} priced) · {} tabs · {synced}{partial}",
                summary.item_count, summary.priced_count, summary.tab_count
            );

            let rows = match s.mode {
                StashMode::Tabs => summary
                    .tabs
                    .iter()
                    .take(25)
                    .map(|t| StashRowView {
                        label: t.name.clone(),
                        detail: format!("{} items", t.item_count),
                        value: format_value(t.total_core, summary.divine_rate, summary.core_unit),
                    })
                    .collect(),
                StashMode::Categories => summary
                    .categories
                    .iter()
                    .take(25)
                    .map(|c| StashRowView {
                        label: c.name.clone(),
                        detail: format!("{} items", c.item_count),
                        value: format_value(c.total_core, summary.divine_rate, summary.core_unit),
                    })
                    .collect(),
                StashMode::Items => summary
                    .items
                    .iter()
                    .take(40)
                    .map(|it| StashRowView {
                        label: format!("{} × {}", it.name, it.quantity),
                        detail: it.tab.clone(),
                        value: format_value(it.total_core, summary.divine_rate, summary.core_unit),
                    })
                    .collect(),
            };
            (total, secondary, delta, meta, rows)
        }
    };

    View::Stash(Box::new(StashView {
        kind: "stash",
        epoch: s.epoch,
        title,
        subtitle,
        total,
        secondary_total,
        delta,
        meta,
        status: s.status.clone(),
        syncing: s.syncing,
        needs_session: s.prompt_session,
        mode: s.mode.as_str(),
        rows,
        note: s.note.clone(),
        place: s.place.clone(),
    }))
}
