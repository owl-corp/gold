//! Localhost HTTP/1.1 server for the `PoE` 2 stash valuation web UI (`127.0.0.1:4789`).
use crate::app::App;
use crate::stash::{cache_path, finish_sync, format_progress, format_search_log};
use anyhow::Result;
use gold_core::stash::sync::{sync_stash, SyncOptions};
use gold_core::stash::{now_unix, price_item, summarize, StashSnapshot, StashState, StashSummary};
use gold_core::Game;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

const INDEX_HTML: &str = include_str!("index.html");
const MAX_BODY_BYTES: usize = 16 * 1024;
const MAX_HEADER_LINES: usize = 64;
const MAX_HEADER_LINE_BYTES: usize = 8 * 1024;
const MAX_CONCURRENT_CONNS: usize = 64;
const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);
const AUTO_SYNC_CHECK_SECS: u64 = 60;
const AUTO_SYNC_INGAME_SECS: i64 = 15 * 60;
const AUTO_SYNC_IDLE_SECS: i64 = 60 * 60;

#[derive(Default)]
struct SyncStatus {
    syncing: bool,
    status: String,
    auth_error: bool,
    retry_after_unix: Option<i64>,
    live_state: Option<StashState>,
    session_gen: u64,
    pending_sync: Option<bool>,
}

struct WebState {
    app: Arc<App>,
    sync: Mutex<SyncStatus>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WebItemEntry {
    name: String,
    category: &'static str,
    tab: String,
    quantity: u64,
    unit_core: f64,
    total_core: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
#[expect(clippy::struct_excessive_bools, reason = "flat JSON API payload for the web UI")]
struct ApiStashResponse {
    league: Option<String>,
    account: Option<String>,
    has_session: bool,
    syncing: bool,
    auth_error: bool,
    status: String,
    last_sync: Option<i64>,
    incomplete: bool,
    summary: Option<StashSummary>,
    entries: Vec<WebItemEntry>,
    snapshots: Vec<StashSnapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error: Option<String>,
}

#[derive(Deserialize)]
struct SyncRequest {
    #[serde(default)]
    full: bool,
}

#[derive(Deserialize)]
struct SessionRequest {
    poesessid: String,
}

pub async fn start(app: Arc<App>, port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    eprintln!("stash web UI listening on http://127.0.0.1:{port}");
    let state = Arc::new(WebState {
        app,
        sync: Mutex::new(SyncStatus::default()),
    });
    let sem = Arc::new(Semaphore::new(MAX_CONCURRENT_CONNS));
    tokio::spawn(auto_sync_loop(state.clone()));
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let Ok(permit) = sem.clone().acquire_owned().await else {
                break;
            };
            let state = state.clone();
            tokio::spawn(async move {
                let _permit = permit;
                if let Err(e) = handle_conn(stream, &state).await {
                    eprintln!("web: {e:#}");
                }
            });
        }
    });
    Ok(())
}

struct HttpReq {
    method: String,
    path: String,
    host: String,
    content_type: String,
    origin: Option<String>,
    sec_fetch_site: Option<String>,
    body: Vec<u8>,
}

enum ReadError {
    PayloadTooLarge,
    BadRequest,
    Io(anyhow::Error),
}

async fn read_bounded_line<R: AsyncBufReadExt + Unpin>(
    reader: &mut R,
    limit: usize,
) -> Result<Option<String>, ReadError> {
    let mut buf = Vec::new();
    let mut total = 0usize;
    loop {
        let chunk = reader.fill_buf().await.map_err(|e| ReadError::Io(e.into()))?;
        if chunk.is_empty() {
            if buf.is_empty() {
                return Ok(None);
            }
            break;
        }
        let newline = chunk.iter().position(|&b| b == b'\n');
        let take = newline.map_or(chunk.len(), |i| i + 1);
        total += take;
        if total > limit {
            return Err(ReadError::BadRequest);
        }
        if let Some(slice) = chunk.get(..take) {
            buf.extend_from_slice(slice);
        }
        reader.consume(take);
        if newline.is_some() {
            break;
        }
    }
    String::from_utf8(buf).ok().map(Some).ok_or(ReadError::BadRequest)
}

async fn read_request(stream: &mut TcpStream) -> Result<Option<HttpReq>, ReadError> {
    let mut reader = BufReader::new(stream);
    let Some(req_line) = read_bounded_line(&mut reader, MAX_HEADER_LINE_BYTES).await? else {
        return Ok(None);
    };
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("").to_string();
    let raw_path = parts.next().unwrap_or("/");
    let path = raw_path.split('?').next().unwrap_or("/").to_string();

    let mut content_len: usize = 0;
    let mut host = String::new();
    let mut content_type = String::new();
    let mut origin = None;
    let mut sec_fetch_site = None;
    let mut header_count = 0usize;
    loop {
        let Some(line) = read_bounded_line(&mut reader, MAX_HEADER_LINE_BYTES).await? else {
            break;
        };
        if line == "\r\n" || line == "\n" {
            break;
        }
        header_count += 1;
        if header_count > MAX_HEADER_LINES {
            return Err(ReadError::BadRequest);
        }
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            match key.as_str() {
                "content-length" => {
                    content_len = val.parse().ok().ok_or(ReadError::BadRequest)?;
                }
                "host" => host = val.to_ascii_lowercase(),
                "content-type" => content_type = val.to_ascii_lowercase(),
                "origin" => origin = Some(val.to_ascii_lowercase()),
                "sec-fetch-site" => sec_fetch_site = Some(val.to_ascii_lowercase()),
                _ => {}
            }
        }
    }

    if content_len > MAX_BODY_BYTES {
        return Err(ReadError::PayloadTooLarge);
    }

    let mut body = Vec::new();
    if content_len > 0 {
        body.resize(content_len, 0);
        reader
            .read_exact(&mut body)
            .await
            .map_err(|e| ReadError::Io(e.into()))?;
    }

    Ok(Some(HttpReq {
        method,
        path,
        host,
        content_type,
        origin,
        sec_fetch_site,
        body,
    }))
}

fn is_local_host(host: &str) -> bool {
    let bare = host.split(':').next().unwrap_or(host);
    bare.is_empty() || bare == "127.0.0.1" || bare == "localhost"
}

fn is_local_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    !rest.contains('/') && is_local_host(rest) && !rest.is_empty()
}

fn is_allowed_post(req: &HttpReq) -> bool {
    let media_type = req.content_type.split(';').next().unwrap_or("").trim();
    if media_type != "application/json" {
        return false;
    }
    if let Some(site) = &req.sec_fetch_site {
        if !matches!(site.as_str(), "same-origin" | "same-site" | "none") {
            return false;
        }
    }
    if let Some(origin) = &req.origin {
        if !is_local_origin(origin) {
            return false;
        }
    }
    true
}

async fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) -> Result<()> {
    let header = format!(
        "HTTP/1.1 {status}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         X-Content-Type-Options: nosniff\r\n\
         X-Frame-Options: DENY\r\n\
         Content-Security-Policy: frame-ancestors 'none'\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(header.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await?;
    Ok(())
}

async fn write_json(stream: &mut TcpStream, status: &str, value: &impl Serialize) -> Result<()> {
    let body = serde_json::to_vec(value)?;
    write_response(stream, status, "application/json; charset=utf-8", &body).await
}

async fn handle_conn(mut stream: TcpStream, web: &Arc<WebState>) -> Result<()> {
    let req = match tokio::time::timeout(READ_TIMEOUT, read_request(&mut stream)).await {
        Ok(Ok(Some(r))) => r,
        Ok(Ok(None)) | Err(_) => return Ok(()),
        Ok(Err(ReadError::PayloadTooLarge)) => {
            return write_response(&mut stream, "413 Payload Too Large", "text/plain", b"payload too large").await;
        }
        Ok(Err(ReadError::BadRequest)) => {
            return write_response(&mut stream, "400 Bad Request", "text/plain", b"bad request").await;
        }
        Ok(Err(ReadError::Io(e))) => return Err(e),
    };
    // Reject DNS-rebinding requests from non-local Host headers.
    if !is_local_host(&req.host) {
        return write_response(&mut stream, "403 Forbidden", "text/plain", b"forbidden").await;
    }
    if req.method == "POST" && !is_allowed_post(&req) {
        return write_response(&mut stream, "403 Forbidden", "text/plain", b"forbidden").await;
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("GET", "/") => write_response(&mut stream, "200 OK", "text/html; charset=utf-8", INDEX_HTML.as_bytes()).await,
        ("GET", "/api/stash") => {
            let payload = build_stash_response(web).await;
            write_json(&mut stream, "200 OK", &payload).await
        }
        ("POST", "/api/sync") => {
            let opts: SyncRequest = if req.body.is_empty() {
                SyncRequest { full: false }
            } else if let Ok(parsed) = serde_json::from_slice(&req.body) {
                parsed
            } else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &serde_json::json!({ "ok": false, "error": "invalid JSON" }),
                )
                .await;
            };
            match trigger_sync(web, opts.full, None).await {
                Ok(()) => write_json(&mut stream, "202 Accepted", &serde_json::json!({ "ok": true })).await,
                Err(e) => {
                    write_json(
                        &mut stream,
                        "400 Bad Request",
                        &serde_json::json!({ "ok": false, "error": format!("{e:#}") }),
                    )
                    .await
                }
            }
        }
        ("POST", "/api/session") => {
            let Ok(parsed) = serde_json::from_slice::<SessionRequest>(&req.body) else {
                return write_json(
                    &mut stream,
                    "400 Bad Request",
                    &serde_json::json!({ "ok": false, "error": "invalid JSON" }),
                )
                .await;
            };
            match web.app.update_poesessid(&parsed.poesessid) {
                Ok(()) => {
                    {
                        let mut s = web.sync.lock();
                        s.session_gen = s.session_gen.wrapping_add(1);
                        s.auth_error = false;
                        s.status = "Saved POESESSID".into();
                    }
                    drop(trigger_sync(web, false, None).await);
                    write_json(&mut stream, "200 OK", &serde_json::json!({ "ok": true })).await
                }
                Err(e) => {
                    write_json(
                        &mut stream,
                        "400 Bad Request",
                        &serde_json::json!({ "ok": false, "error": format!("{e:#}") }),
                    )
                    .await
                }
            }
        }
        _ => write_response(&mut stream, "404 Not Found", "text/plain", b"not found").await,
    }
}

async fn build_stash_response(web: &WebState) -> ApiStashResponse {
    let has_session = web.app.has_poesessid();
    let Some(account) = web.app.account_name().map(str::to_string) else {
        return ApiStashResponse {
            league: None,
            account: None,
            has_session,
            syncing: false,
            auth_error: false,
            status: String::new(),
            last_sync: None,
            incomplete: false,
            summary: None,
            entries: Vec::new(),
            snapshots: Vec::new(),
            error: Some("account_name is not set in ~/.config/gold/config.toml".into()),
        };
    };

    let league = match web.app.league(Game::Poe2).await {
        Ok(l) => l,
        Err(e) => {
            return ApiStashResponse {
                league: None,
                account: Some(account),
                has_session,
                syncing: false,
                auth_error: false,
                status: String::new(),
                last_sync: None,
                incomplete: false,
                summary: None,
                entries: Vec::new(),
                snapshots: Vec::new(),
                error: Some(format!("PoE 2 league unavailable: {e:#}")),
            };
        }
    };

    let (syncing, status, auth_error, live_state) = {
        let s = web.sync.lock();
        (s.syncing, s.status.clone(), s.auth_error, s.live_state.clone())
    };

    let state = live_state.unwrap_or_else(|| {
        cache_path(&league, &account).map_or_else(
            |_| StashState::new(&league, &account),
            |p| StashState::load_or_new(&p, &league, &account),
        )
    });

    let (summary, entries, error) = match web.app.ninja(Game::Poe2).await {
        Ok(ninja) => {
            let summary = summarize(&state, &ninja, now_unix());
            let mut by_key: HashMap<(String, &'static str, String), (u64, f64, f64)> = HashMap::new();
            for item in state.items.values() {
                let val = price_item(item, &ninja);
                let Some(unit) = val.unit_core else {
                    continue;
                };
                let entry = by_key
                    .entry((val.row_name(item).to_string(), val.category, item.tab.clone()))
                    .or_insert((0, unit, 0.0));
                entry.0 += item.stack_size;
                entry.2 = unit.mul_add(item.stack_size as f64, entry.2);
            }
            let mut entries: Vec<WebItemEntry> = by_key
                .into_iter()
                .map(
                    |((name, category, tab), (quantity, unit_core, total_core))| WebItemEntry {
                        name,
                        category,
                        tab,
                        quantity,
                        unit_core,
                        total_core,
                    },
                )
                .collect();
            entries.sort_by(|a, b| b.total_core.total_cmp(&a.total_core).then_with(|| a.name.cmp(&b.name)));
            (Some(summary), entries, None)
        }
        Err(e) => (None, Vec::new(), Some(format!("poe.ninja unavailable: {e:#}"))),
    };

    ApiStashResponse {
        league: Some(league),
        account: Some(account),
        has_session,
        syncing,
        auth_error,
        status,
        last_sync: state.last_sync,
        incomplete: state.incomplete,
        summary,
        entries,
        snapshots: state.snapshots,
        error,
    }
}

/// Starts a stash sync in the background. When `auto_interval` is `Some`, re-checks
/// auto-sync eligibility (`auth_error`, `retry_after_unix`, `last_sync`) under the lock.
async fn trigger_sync(web: &Arc<WebState>, full: bool, auto_interval: Option<i64>) -> Result<()> {
    let account = web
        .app
        .account_name()
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("account_name is not set in ~/.config/gold/config.toml"))?;
    let league = web.app.league(Game::Poe2).await?;
    let path = cache_path(&league, &account)?;

    let start_gen = {
        let mut s = web.sync.lock();
        if s.syncing {
            if auto_interval.is_none() {
                s.pending_sync = Some(s.pending_sync.unwrap_or(false) || full);
            }
            return Ok(());
        }
        if let Some(interval) = auto_interval {
            let now = now_unix();
            let last_sync = s.live_state.as_ref().and_then(|st| st.last_sync);
            if s.auth_error
                || s.retry_after_unix.is_some_and(|until| now < until)
                || last_sync.is_some_and(|ts| now - ts < interval)
            {
                return Ok(());
            }
        }
        s.syncing = true;
        s.auth_error = false;
        s.pending_sync = None;
        s.status = "Starting sync...".into();
        s.session_gen
    };

    let web = web.clone();
    tokio::spawn(async move {
        run_sync_task(web, path, league, account, full, start_gen).await;
    });

    Ok(())
}

async fn run_sync_task(
    web: Arc<WebState>,
    path: std::path::PathBuf,
    league: String,
    account: String,
    mut full: bool,
    mut start_gen: u64,
) {
    loop {
        let mut state = StashState::load_or_new(&path, &league, &account);
        let trade = match web.app.game(Game::Poe2) {
            Ok(g) => &g.trade,
            Err(e) => {
                let mut s = web.sync.lock();
                s.syncing = false;
                s.pending_sync = None;
                s.status = format!("Error: {e:#}");
                return;
            }
        };

        let opts = SyncOptions {
            full,
            ..SyncOptions::default()
        };
        let outcome = sync_stash(trade, &league, &account, &mut state, opts, |progress, partial| {
            if let Some(line) = format_search_log(progress) {
                eprintln!("{line}");
            }
            let mut s = web.sync.lock();
            s.status = format_progress(progress);
            s.live_state = Some(partial.clone());
        })
        .await;

        let ninja = web.app.ninja(Game::Poe2).await.ok();
        let rate_limited_secs = match &outcome {
            Ok(gold_core::stash::sync::SyncOutcome::RateLimited { retry_after_secs, .. }) => {
                Some(retry_after_secs.unwrap_or(120))
            }
            _ => None,
        };
        let err_auth = match &outcome {
            Err(e) => {
                let msg = format!("{e:#}");
                let lower = msg.to_lowercase();
                msg.contains("401")
                    || msg.contains("403")
                    || lower.contains("unauthorized")
                    || lower.contains("logged in")
            }
            Ok(_) => false,
        };
        let (has_state, status) = finish_sync(outcome, &mut state, &path, ninja.as_deref());
        eprintln!("stash sync: {status}");

        let next = {
            let mut s = web.sync.lock();
            let session_changed = s.session_gen != start_gen;
            if has_state {
                s.live_state = Some(state);
            }
            if let Some(next_full) = s.pending_sync.take() {
                s.auth_error = false;
                s.status = "Starting sync...".into();
                Some((next_full, s.session_gen))
            } else {
                s.syncing = false;
                s.auth_error = err_auth && !session_changed;
                s.retry_after_unix = rate_limited_secs.map(|secs| now_unix() + secs.cast_signed());
                s.status = status;
                None
            }
        };
        match next {
            Some((next_full, next_gen)) => {
                full = next_full;
                start_gen = next_gen;
            }
            None => return,
        }
    }
}

/// Periodically refreshes stash valuation in the background:
/// every 15 minutes while `PoE` 2 is running, or every 60 minutes while idle.
async fn auto_sync_loop(web: Arc<WebState>) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(AUTO_SYNC_CHECK_SECS));
    // Skip the immediate first tick so daemon startup stays instant.
    ticker.tick().await;

    loop {
        ticker.tick().await;
        if let Err(e) = maybe_auto_sync(&web).await {
            eprintln!("stash auto-sync: {e:#}");
        }
    }
}

async fn maybe_auto_sync(web: &Arc<WebState>) -> Result<()> {
    let Some(account) = web.app.account_name().map(str::to_string) else {
        return Ok(());
    };
    let now = now_unix();
    {
        let s = web.sync.lock();
        if s.syncing || s.auth_error || s.retry_after_unix.is_some_and(|until| now < until) {
            return Ok(());
        }
    }

    let league = web.app.league(Game::Poe2).await?;
    let path = cache_path(&league, &account)?;
    let state = {
        let live = web.sync.lock().live_state.clone();
        live.unwrap_or_else(|| StashState::load_or_new(&path, &league, &account))
    };

    let poe2_running = crate::hypr::is_game_running(Game::Poe2).await;
    let interval = if poe2_running {
        AUTO_SYNC_INGAME_SECS
    } else {
        AUTO_SYNC_IDLE_SECS
    };

    if web.app.has_poesessid() {
        let due = state.last_sync.is_none_or(|ts| now - ts >= interval);
        if due {
            trigger_sync(web, false, Some(interval)).await?;
        }
        return Ok(());
    }

    // Without POESESSID, still update market valuation snapshots hourly when cached items exist.
    if !state.items.is_empty() {
        let last_snap = state.snapshots.last().map(|s| s.timestamp);
        if last_snap.is_none_or(|ts| now - ts >= AUTO_SYNC_IDLE_SECS) {
            let ninja = web.app.ninja(Game::Poe2).await?;
            let now = now_unix();
            let mut updated = {
                let s = web.sync.lock();
                if s.syncing || web.app.has_poesessid() {
                    return Ok(());
                }
                s.live_state
                    .clone()
                    .unwrap_or_else(|| StashState::load_or_new(&path, &league, &account))
            };
            if updated.items.is_empty()
                || updated
                    .snapshots
                    .last()
                    .is_some_and(|snap| now - snap.timestamp < AUTO_SYNC_IDLE_SECS)
            {
                return Ok(());
            }
            let summary = summarize(&updated, &ninja, now);
            updated.record_snapshot(&summary, now);
            updated.save(&path)?;
            let mut s = web.sync.lock();
            if !s.syncing && !web.app.has_poesessid() {
                s.live_state = Some(updated);
            }
        }
    }
    Ok(())
}
