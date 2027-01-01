//! `PoE` 2 stash valuation CLI (`gold stash ...`) and shared sync helpers.
use crate::config::{self, Config};
use anyhow::{anyhow, bail, Context, Result};
use gold_core::leagues;
use gold_core::price_check::ninja::{display_rounding, NinjaDb};
use gold_core::price_check::trade::client::TradeClient;
use gold_core::stash::sync::{sync_stash, SyncOptions, SyncOutcome, SyncPhase, SyncProgress};
use gold_core::stash::{
    cache_slug, format_elapsed, format_signed_value, format_value, now_unix, summarize, StashState, StashSummary,
};
use gold_core::Game;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Section {
    Tabs,
    Categories,
    Items,
}

pub fn cache_path(league: &str, account: &str) -> Result<PathBuf> {
    let dir = config::stash_state_dir().ok_or_else(|| anyhow!("no HOME or XDG_STATE_HOME"))?;
    Ok(dir.join(cache_slug(league, account)))
}

pub fn format_progress(p: &SyncProgress) -> String {
    match p.phase {
        SyncPhase::Searching | SyncPhase::Searched => format!(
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

pub fn format_search_log(p: &SyncProgress) -> Option<String> {
    if p.phase != SyncPhase::Searched {
        return None;
    }
    let step = p.last_search.as_ref()?;
    let detail = if step.split_into > 0 {
        format!(" -> split into {} (queued: {})", step.split_into, step.queued)
    } else if step.unsplittable {
        format!(" -> CAPPED unsplittable (queued: {})", step.queued)
    } else {
        format!(" (queued: {})", step.queued)
    };
    Some(format!(
        "stash sync: [{}] {} -> {}/{} (+{} new, {} total){detail}",
        p.searches_done, p.bucket, step.returned, step.total, step.new_ids, p.discovered
    ))
}

pub fn finish_sync(
    outcome: Result<SyncOutcome>,
    mut state: StashState,
    path: &Path,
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
            remaining_buckets,
            capped_buckets,
        }) => {
            if discovered > 0 {
                if let Some(db) = ninja {
                    let now = now_unix();
                    let summary = summarize(&state, db, now);
                    state.record_snapshot(&summary, now);
                }
            }
            let save_err = state.save(path).err().map(|e| format!("{e:#}"));
            let msg = if truncated {
                let mut reasons = Vec::new();
                if remaining_buckets > 0 {
                    reasons.push(format!("hit search cap ({remaining_buckets} buckets left)"));
                }
                if !capped_buckets.is_empty() {
                    reasons.push(format!("capped buckets: {}", capped_buckets.join(", ")));
                }
                let reason = if reasons.is_empty() {
                    "hit search cap".to_string()
                } else {
                    reasons.join("; ")
                };
                format!("Partial sync: {discovered} items ({searches_done} searches) — {reason}")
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

struct CliOpts {
    subcmd: &'static str,
    full: bool,
    json_out: bool,
    sections: Vec<Section>,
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
            Some("--tabs") => opts.sections.push(Section::Tabs),
            Some("--categories") => opts.sections.push(Section::Categories),
            Some("--items") => opts.sections.push(Section::Items),
            Some("--limit") => {
                i += 1;
                opts.limit = flags
                    .get(i)
                    .ok_or_else(|| anyhow!("--limit requires a number"))?
                    .parse()
                    .context("invalid --limit")?;
            }
            Some(other) => bail!(
                "unknown flag: {other}\nusage: gold stash [sync|show|history] [--full] [--tabs] [--categories] [--items] [--limit N] [--json]"
            ),
            None => break,
        }
        i += 1;
    }
    if opts.sections.is_empty() {
        opts.sections = vec![Section::Tabs, Section::Items];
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
                if let Some(line) = format_search_log(p) {
                    eprintln!("{line}");
                } else if p.phase != SyncPhase::Searching {
                    eprintln!("{}", format_progress(p));
                }
            }
        })
        .await?;

        let now = now_unix();
        let summary = summarize(&state, &ninja, now);
        if matches!(outcome, SyncOutcome::Completed { truncated: false, .. }) {
            state.record_snapshot(&summary, now);
        }
        state.save(&path)?;

        match &outcome {
            SyncOutcome::Completed {
                truncated: true,
                remaining_buckets,
                capped_buckets,
                ..
            } if !opts.json_out => {
                eprintln!("partial sync: remaining_buckets={remaining_buckets}, capped_buckets={capped_buckets:?}");
            }
            SyncOutcome::RateLimited {
                retry_after_secs,
                message,
                ..
            } if !opts.json_out => {
                eprintln!(
                    "rate limited ({message}){}; saved partial cache to {}",
                    retry_after_secs.map_or_else(String::new, |s| format!(" — retry in {s}s")),
                    path.display()
                );
            }
            _ => {}
        }
    }

    let summary = summarize(&state, &ninja, now_unix());
    if opts.json_out {
        println!("{}", serde_json::to_string_pretty(&summary)?);
    } else {
        print_summary(
            &state,
            &summary,
            opts.sections.contains(&Section::Tabs),
            opts.sections.contains(&Section::Categories),
            opts.sections.contains(&Section::Items),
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
