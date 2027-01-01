//! Incremental, rate-limit-aware stash sync over `/api/trade2/search` and `/api/trade2/fetch`.
use super::query::StashQuery;
use super::{now_unix, parse_fetched_listing, StashState};
use crate::price_check::trade::client::{RateLimited, TradeClient};
use anyhow::Result;
use std::collections::{HashMap, VecDeque};

const FETCH_BATCH_SIZE: usize = 10;

/// Options controlling one stash sync run.
#[derive(Clone, Copy, Debug)]
pub struct SyncOptions {
    /// Re-fetch every listing even if its ID is already in the local cache.
    pub full: bool,
    /// Upper bound on search requests per run to protect GGG's 6-hour search budget.
    pub max_searches: usize,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            full: false,
            max_searches: 80,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncPhase {
    Searching,
    Fetching,
    Done,
    RateLimited,
}

/// Live progress snapshot emitted during sync.
#[derive(Clone, Debug)]
pub struct SyncProgress {
    pub phase: SyncPhase,
    pub bucket: String,
    pub searches_done: usize,
    pub discovered: usize,
    pub cached_hits: usize,
    pub fetched: usize,
    pub to_fetch: usize,
    pub retry_after_secs: Option<u64>,
}

/// Final outcome of a sync call.
#[derive(Clone, Debug)]
pub enum SyncOutcome {
    Completed {
        searches_done: usize,
        discovered: usize,
        cached_hits: usize,
        fetched: usize,
        removed: usize,
        truncated: bool,
    },
    RateLimited {
        searches_done: usize,
        fetched: usize,
        retry_after_secs: Option<u64>,
        message: String,
    },
}

struct Discovery {
    /// `listing_id -> query_id`
    ids: HashMap<String, String>,
    searches_done: usize,
    truncated: bool,
}

enum Step<T> {
    Done(T),
    RateLimited(SyncOutcome),
}

async fn discover_listings<F>(
    trade: &TradeClient,
    league: &str,
    account: &str,
    state: &mut StashState,
    max_searches: usize,
    on_progress: &mut F,
) -> Result<Step<Discovery>>
where
    F: FnMut(&SyncProgress, &StashState),
{
    let mut queue = VecDeque::from([StashQuery::all(account)]);
    let mut ids: HashMap<String, String> = HashMap::new();
    let mut searches_done = 0usize;
    let mut truncated = false;

    while let Some(query) = queue.pop_front() {
        if searches_done >= max_searches {
            truncated = true;
            break;
        }
        let label = query.label();
        on_progress(
            &SyncProgress {
                phase: SyncPhase::Searching,
                bucket: label.clone(),
                searches_done,
                discovered: ids.len(),
                cached_hits: 0,
                fetched: 0,
                to_fetch: 0,
                retry_after_secs: None,
            },
            state,
        );

        let res = match trade.raw_search(&query.to_json(), league).await {
            Ok(r) => r,
            Err(e) => {
                if let Some(rl) = e.downcast_ref::<RateLimited>() {
                    state.incomplete = true;
                    on_progress(
                        &SyncProgress {
                            phase: SyncPhase::RateLimited,
                            bucket: label,
                            searches_done,
                            discovered: ids.len(),
                            cached_hits: 0,
                            fetched: 0,
                            to_fetch: 0,
                            retry_after_secs: rl.retry_after_secs,
                        },
                        state,
                    );
                    return Ok(Step::RateLimited(SyncOutcome::RateLimited {
                        searches_done,
                        fetched: 0,
                        retry_after_secs: rl.retry_after_secs,
                        message: rl.message.clone(),
                    }));
                }
                return Err(e);
            }
        };
        searches_done += 1;

        for id in &res.result {
            ids.entry(id.clone()).or_insert_with(|| res.id.clone());
        }
        if (res.total as usize) > res.result.len() {
            if let Some(children) = query.split() {
                queue.extend(children);
            } else {
                truncated = true;
            }
        }
    }

    Ok(Step::Done(Discovery {
        ids,
        searches_done,
        truncated,
    }))
}

async fn fetch_missing<F>(
    trade: &TradeClient,
    discovery: &Discovery,
    state: &mut StashState,
    full: bool,
    on_progress: &mut F,
) -> Result<Step<(usize, usize)>>
where
    F: FnMut(&SyncProgress, &StashState),
{
    let mut by_query: HashMap<String, Vec<String>> = HashMap::new();
    let mut cached_hits = 0usize;
    let mut to_fetch = 0usize;
    for (id, query_id) in &discovery.ids {
        if !full && state.items.contains_key(id) {
            cached_hits += 1;
        } else {
            to_fetch += 1;
            by_query.entry(query_id.clone()).or_default().push(id.clone());
        }
    }

    let mut fetched = 0usize;
    for (query_id, ids) in by_query {
        for chunk in ids.chunks(FETCH_BATCH_SIZE) {
            on_progress(
                &SyncProgress {
                    phase: SyncPhase::Fetching,
                    bucket: String::new(),
                    searches_done: discovery.searches_done,
                    discovered: discovery.ids.len(),
                    cached_hits,
                    fetched,
                    to_fetch,
                    retry_after_secs: None,
                },
                state,
            );
            let raw_items = match trade.raw_fetch(&query_id, chunk).await {
                Ok(items) => items,
                Err(e) => {
                    if let Some(rl) = e.downcast_ref::<RateLimited>() {
                        state.incomplete = true;
                        on_progress(
                            &SyncProgress {
                                phase: SyncPhase::RateLimited,
                                bucket: String::new(),
                                searches_done: discovery.searches_done,
                                discovered: discovery.ids.len(),
                                cached_hits,
                                fetched,
                                to_fetch,
                                retry_after_secs: rl.retry_after_secs,
                            },
                            state,
                        );
                        return Ok(Step::RateLimited(SyncOutcome::RateLimited {
                            searches_done: discovery.searches_done,
                            fetched,
                            retry_after_secs: rl.retry_after_secs,
                            message: rl.message.clone(),
                        }));
                    }
                    return Err(e);
                }
            };
            for raw in raw_items {
                if let Some(item) = parse_fetched_listing(&raw) {
                    state.items.insert(item.id.clone(), item);
                }
            }
            fetched += chunk.len();
        }
    }
    Ok(Step::Done((cached_hits, fetched)))
}

/// Discovers listings for `account` in `league`, fetches any missing IDs into `state`,
/// and prunes sold/moved listings when discovery completed without interruption.
pub async fn sync_stash<F>(
    trade: &TradeClient,
    league: &str,
    account: &str,
    state: &mut StashState,
    opts: SyncOptions,
    mut on_progress: F,
) -> Result<SyncOutcome>
where
    F: FnMut(&SyncProgress, &StashState),
{
    let discovery = match discover_listings(trade, league, account, state, opts.max_searches, &mut on_progress).await? {
        Step::Done(d) => d,
        Step::RateLimited(outcome) => return Ok(outcome),
    };
    let (cached_hits, fetched) = match fetch_missing(trade, &discovery, state, opts.full, &mut on_progress).await? {
        Step::Done(counts) => counts,
        Step::RateLimited(outcome) => return Ok(outcome),
    };

    let removed = if discovery.truncated {
        state.incomplete = true;
        0
    } else {
        let before = state.items.len();
        state.items.retain(|id, _| discovery.ids.contains_key(id));
        state.incomplete = false;
        before.saturating_sub(state.items.len())
    };
    state.last_sync = Some(now_unix());

    on_progress(
        &SyncProgress {
            phase: SyncPhase::Done,
            bucket: String::new(),
            searches_done: discovery.searches_done,
            discovered: discovery.ids.len(),
            cached_hits,
            fetched,
            to_fetch: fetched,
            retry_after_secs: None,
        },
        state,
    );

    Ok(SyncOutcome::Completed {
        searches_done: discovery.searches_done,
        discovered: discovery.ids.len(),
        cached_hits,
        fetched,
        removed,
        truncated: discovery.truncated,
    })
}
