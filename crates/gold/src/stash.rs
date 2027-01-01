//! Shared `PoE` 2 stash sync helpers for the localhost web UI.
use crate::config;
use anyhow::{anyhow, Result};
use gold_core::price_check::ninja::NinjaDb;
use gold_core::stash::sync::{SyncOutcome, SyncPhase, SyncProgress};
use gold_core::stash::{cache_slug, now_unix, summarize, StashState};
use std::path::{Path, PathBuf};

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
    state: &mut StashState,
    path: &Path,
    ninja: Option<&NinjaDb>,
) -> (bool, String) {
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
            if !truncated && discovered > 0 {
                if let Some(db) = ninja {
                    let now = now_unix();
                    let summary = summarize(state, db, now);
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
            (true, save_err.map_or(msg, |e| format!("Synced (save failed: {e})")))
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
            (true, msg)
        }
        Err(e) => (false, format!("Sync failed: {e:#}")),
    }
}
