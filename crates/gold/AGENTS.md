# crates/gold/AGENTS.md

Tokio daemon, CLI (`gold ctl`, `gold stash`, `gold data update`), Hyprland/clipboard bridge, and localhost stash web server.

## Concurrency & State

- **Price-check session**: one `Session` behind `parking_lot::Mutex`; send to the overlay while holding the lock after checking `epoch`, bump `epoch` on close/closed under the same lock, and drop late search results via `search_gen`. Never hold any `Mutex` across `.await`.
- **Stash cache & snapshots**: stored atomically (`.tmp` + rename) per `(league, account)` in `$XDG_STATE_HOME/gold/stash/`.

## Hyprland, Proton & Clipboard

- `send_shortcut` drops modifiers on the XWayland Proton windows (`steam_app_238960` for PoE 1, `steam_app_2694490` for PoE 2); press modifiers as their own key with `send_key_state` (`hypr::send_combo`).
- Check `hyprctl` replies (`ok` vs error). `hyprctl eval` only returns `ok` — probe Lua symbols with `assert(hl.dsp.x ~= nil)` (stubs live in Hyprland's `share/hypr/stubs/hl.meta.lua`).
- `hl.dsp.focus` warps the cursor, so only refocus when the game isn't already focused.
- Proton only publishes copies when the clipboard changes — write `__GOLD_FORCE_EMPTY_<ts>` first and restore the user's clipboard afterward (including on error), except after `chat --send` (a late paste would send the restored clipboard). Shell out to `wl-copy` (forks a background server).

## Localhost Stash Web UI (`src/web/`)

- Binds strictly to `127.0.0.1:4789` (`4790` when `GOLD_DEV=1`) and rejects non-local `Host` headers (`127.0.0.1` / `localhost`) to block DNS rebinding.
- Background auto-sync checks every 60 s via `hypr::is_game_running(Game::Poe2)`: syncs every 15 min while PoE 2 is open, every 60 min while idle (respecting rate-limit backoff and pausing on auth errors).
- `src/web/index.html` is embedded via `include_str!` with zero build step; construct DOM nodes via `textContent` (never `innerHTML` with item/tab/error strings) and keep it aligned with modern web standards (`color-scheme`/`light-dark()`, native `<dialog>`, accessible tabs, sortable responsive tables).
