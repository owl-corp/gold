# AGENTS.md

Native Wayland/Hyprland price checker for Path of Exile 1 and 2: a Rust Cargo workspace (`crates/gold-core`, `crates/gold`) plus a stateless Quickshell overlay (`quickshell/GoldOverlay.qml`). See `README.md` for install/use and `CONTRIBUTING.md` for architecture.

## Commands

Rust tools live in the flake devShell (not on `PATH`); prefix Cargo commands with `nix develop -c`:

- Test (unit + golden): `nix develop -c cargo test`
- Format & lint (must stay warning-free): `nix develop -c cargo fmt --check && nix develop -c cargo clippy --all-targets`
- Build daemon binary: `nix develop -c cargo build` (`clippy` does not rebuild the binary; build before running the daemon)
- Package build (runs tests): `nix build .#default` (`flake.nix` uses an explicit `fileset` — add new top-level files/dirs there if packaged)
- Dev daemon + overlay: `scripts/dev.sh` (`start` / `stop` / `logs`; runs `GOLD_DEV=1` + `quickshell/dev/shell.qml` alongside any installed instance)
- Downstream nixcfg check (after committing here, from `../nixcfg`): `nix flake update gold && nix build --no-link .#nixosConfigurations.mercury.config.system.build.toplevel` (never switch live system state unless asked)

## Layout

- `assets/en/` and `assets/poe2/en/`: shipped English game data (`client_strings.json`, `items.ndjson`, `stats.ndjson`) for PoE 1 and PoE 2, read at run time and by tests; `*.index.bin` caches beside them are gitignored. `gold data update` writes `items.extra.ndjson` / `stats.extra.ndjson` under `$XDG_DATA_HOME/gold/data` (appending only, never altering shipped matchers).
- `crates/gold-core/`: pure logic (parser, filters, pseudo stats, trade request/client/rate limiter, poe.ninja). No UI or compositor code.
- `crates/gold/`: tokio daemon + `gold ctl <price-check|close|status|chat ...>`, `gold data update`.
- `quickshell/GoldOverlay.qml`: thin view layer (`quickshell/dev/` provides stub `Theme`/`StyledText` for standalone runs).

## Goldens & JS-Port Invariants

- Edit `crates/gold-core/tests/golden/` by hand when `tests/corpus/` changes. Corpus items are separated by `=====`; a doubled separator leaves the next item starting with `=====` and triggers `item.parse_error` (intentional). Copied real items append to `$XDG_STATE_HOME/gold/items.log` for growing the corpus.
- `gold-core` preserves JS-port structure and behavioral quirks (covered by goldens):
  - Integer fields (`levels`, `tiers`, `quality`, `armour`, sockets, stack size, filter values) are `i64`/`Option<i64>` via `js::parse_int`/`js::int` (`NaN` -> `None`). Rolls, poe.ninja prices, and weapon stats stay `f64` via `js.rs` (`!= 0.0 && !is_nan()` truthiness) and `ninja::to_fixed_1` (away-from-zero rounding, not Rust's `{:.1}` half-to-even).
  - Data structs are lossless (`extra` captures unknown JSON fields); outputs serialize to golden camelCase shapes (`skip_serializing_if` for undefined, 1e-9 float tolerance); `serde_json` enables `preserve_order` for API result ordering.
- Unsupported items ("not supported"): expedition logbooks, `"not"`/`"count"` filter groups.

## Gotchas & Boundaries

- **Session state**: one `Session` behind `parking_lot::Mutex`; send to the overlay while holding the lock after checking `epoch`, bump `epoch` on close/closed under the same lock, and drop late search results via `search_gen`. Never hold the lock across `.await`.
- **Hyprland & Proton**: `send_shortcut` drops modifiers on the XWayland Proton windows (`steam_app_238960` for PoE 1, `steam_app_2694490` for PoE 2); press modifiers as their own key with `send_key_state` (`hypr::send_combo`). Check `hyprctl` replies (`ok` vs error). `hyprctl eval` only returns `ok` — probe Lua symbols with `assert(hl.dsp.x ~= nil)` (stubs live in Hyprland's `share/hypr/stubs/hl.meta.lua`). `hl.dsp.focus` warps the cursor, so only refocus when the game isn't already focused.
- **Clipboard**: Proton only publishes copies when the clipboard changes — write `__GOLD_FORCE_EMPTY_<ts>` first and restore the user's clipboard afterward (including on error), except after `chat --send` (a late paste would send the restored clipboard). Shell out to `wl-copy` (forks a background server).
- **HTTP & secrets**: `http.rs` sets 5 s connect / 20 s total timeout (`reqwest` defaults to none); `POESESSID` is scoped strictly to `www.pathofexile.com`; never print raw `toml` errors (they quote the source line).
- **Trade API schemas (PoE 1 vs PoE 2)**: Verify trade request changes and "Unavailable stat" bugs against the live `/api/trade2/data/stats` (or `/api/trade/data/stats`) endpoint using a `gold-native/<ver> (contact: ...)` User-Agent and a test search on `Standard`, rather than assuming PoE 1 and PoE 2 share wire formats. `trade2` has no `value.option` field — every option stat is encoded in the stat ID as `<id>|<option>`, and option+roll stats keep the option ID on `translation.value` and the roll in `contributes`.
- **QML (`GoldOverlay.qml`)**: `editingFinished` also fires on focus loss (skip sending when unchanged); a `TextInput` rebuilt by model updates loses edits (use `keep()`); `MouseArea` clicks don't move focus (call `panel.forceActiveFocus()`).
