//! Incremental, rate-limit-aware stash sync over `/api/trade2/search` and `/api/trade2/fetch`.
use super::query::StashQuery;
use super::{now_unix, parse_fetched_listing, StashState};
use crate::price_check::trade::client::{RateLimited, TradeClient};
use anyhow::Result;
use std::collections::{HashMap, HashSet, VecDeque};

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
    Searched,
    Fetching,
    Done,
    RateLimited,
}

/// Diagnostic details for one completed search request.
#[derive(Clone, Debug)]
pub struct SearchStep {
    pub returned: usize,
    pub total: u64,
    pub new_ids: usize,
    pub split_into: usize,
    pub unsplittable: bool,
    pub queued: usize,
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
    pub last_search: Option<SearchStep>,
}

impl SyncProgress {
    const fn search(phase: SyncPhase, bucket: String, searches_done: usize, discovered: usize) -> Self {
        Self {
            phase,
            bucket,
            searches_done,
            discovered,
            cached_hits: 0,
            fetched: 0,
            to_fetch: 0,
            retry_after_secs: None,
            last_search: None,
        }
    }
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
        remaining_buckets: usize,
        capped_buckets: Vec<String>,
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
    remaining_buckets: usize,
    capped_buckets: Vec<String>,
}

enum Step<T> {
    Done(T),
    RateLimited(SyncOutcome),
}

struct Discoverer<'a, F> {
    trade: &'a TradeClient,
    league: &'a str,
    state: &'a mut StashState,
    max_searches: usize,
    on_progress: &'a mut F,
    queue: VecDeque<StashQuery>,
    ids: HashMap<String, String>,
    searches_done: usize,
    truncated: bool,
    remaining_buckets: usize,
    capped_buckets: Vec<String>,
}

impl<F: FnMut(&SyncProgress, &StashState)> Discoverer<'_, F> {
    async fn search_once(
        &mut self,
        query: &StashQuery,
        asc: bool,
        label: &str,
    ) -> Result<Step<(Vec<String>, u64, usize)>> {
        (self.on_progress)(
            &SyncProgress::search(
                SyncPhase::Searching,
                label.to_string(),
                self.searches_done,
                self.ids.len(),
            ),
            self.state,
        );
        let res = match self.trade.raw_search(&query.to_json_with_sort(asc), self.league).await {
            Ok(r) => r,
            Err(e) => {
                if let Some(rl) = e.downcast_ref::<RateLimited>() {
                    self.state.incomplete = true;
                    let mut p = SyncProgress::search(
                        SyncPhase::RateLimited,
                        label.to_string(),
                        self.searches_done,
                        self.ids.len(),
                    );
                    p.retry_after_secs = rl.retry_after_secs;
                    (self.on_progress)(&p, self.state);
                    return Ok(Step::RateLimited(SyncOutcome::RateLimited {
                        searches_done: self.searches_done,
                        fetched: 0,
                        retry_after_secs: rl.retry_after_secs,
                        message: rl.message.clone(),
                    }));
                }
                return Err(e);
            }
        };
        self.searches_done += 1;

        let before = self.ids.len();
        for id in &res.result {
            self.ids.entry(id.clone()).or_insert_with(|| res.id.clone());
        }
        Ok(Step::Done((res.result, res.total, self.ids.len() - before)))
    }

    fn emit_searched(&mut self, label: String, step: SearchStep) {
        let mut p = SyncProgress::search(SyncPhase::Searched, label, self.searches_done, self.ids.len());
        p.last_search = Some(step);
        (self.on_progress)(&p, self.state);
    }

    fn resolve_overflow(
        &mut self,
        need_split: bool,
        query: &StashQuery,
        label: &str,
        seen: usize,
        total: u64,
    ) -> (usize, bool) {
        if !need_split {
            return (0, false);
        }
        query.split().map_or_else(
            || {
                self.truncated = true;
                self.capped_buckets.push(format!("{label} ({seen}/{total})"));
                (0, true)
            },
            |children| {
                let count = children.len();
                self.queue.extend(children);
                (count, false)
            },
        )
    }

    async fn run(mut self) -> Result<Step<Discovery>> {
        while let Some(query) = self.queue.pop_front() {
            if self.searches_done >= self.max_searches {
                self.truncated = true;
                self.remaining_buckets = self.queue.len() + 1;
                break;
            }
            let label = query.label();
            let (first_ids, total, first_new) = match self.search_once(&query, false, &label).await? {
                Step::Done(r) => r,
                Step::RateLimited(o) => return Ok(Step::RateLimited(o)),
            };

            let need_split = (total as usize) > first_ids.len();
            // On unsplittable leaves, a reverse-sorted query rescues older items (up to 2x page size)
            // without wasting extra searches on splittable buckets where same-tab timestamps overlap.
            let try_reverse = need_split && self.searches_done < self.max_searches && query.split().is_none();

            if try_reverse {
                self.emit_searched(
                    label.clone(),
                    SearchStep {
                        returned: first_ids.len(),
                        total,
                        new_ids: first_new,
                        split_into: 0,
                        unsplittable: false,
                        queued: self.queue.len(),
                    },
                );

                let rev_label = format!("{label} (oldest)");
                let (rev_ids, rev_total, rev_new) = match self.search_once(&query, true, &rev_label).await? {
                    Step::Done(r) => r,
                    Step::RateLimited(o) => return Ok(Step::RateLimited(o)),
                };

                let mut union: HashSet<&str> = first_ids.iter().map(String::as_str).collect();
                union.extend(rev_ids.iter().map(String::as_str));
                let seen = union.len();
                let (split_into, unsplittable) =
                    self.resolve_overflow((rev_total as usize) > seen, &query, &label, seen, rev_total);
                self.emit_searched(
                    rev_label,
                    SearchStep {
                        returned: rev_ids.len(),
                        total: rev_total,
                        new_ids: rev_new,
                        split_into,
                        unsplittable,
                        queued: self.queue.len(),
                    },
                );
            } else {
                let (split_into, unsplittable) =
                    self.resolve_overflow(need_split, &query, &label, first_ids.len(), total);
                self.emit_searched(
                    label,
                    SearchStep {
                        returned: first_ids.len(),
                        total,
                        new_ids: first_new,
                        split_into,
                        unsplittable,
                        queued: self.queue.len(),
                    },
                );
            }
        }

        Ok(Step::Done(Discovery {
            ids: self.ids,
            searches_done: self.searches_done,
            truncated: self.truncated,
            remaining_buckets: self.remaining_buckets,
            capped_buckets: self.capped_buckets,
        }))
    }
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
    Discoverer {
        trade,
        league,
        state,
        max_searches,
        on_progress,
        queue: VecDeque::from([StashQuery::all(account)]),
        ids: HashMap::new(),
        searches_done: 0,
        truncated: false,
        remaining_buckets: 0,
        capped_buckets: Vec::new(),
    }
    .run()
    .await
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
                    last_search: None,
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
                                last_search: None,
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
            last_search: None,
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
        remaining_buckets: discovery.remaining_buckets,
        capped_buckets: discovery.capped_buckets,
    })
}
