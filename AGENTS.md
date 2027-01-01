# AGENTS.md

Native Wayland/Hyprland price checker and PoE 2 stash valuator for Path of Exile 1 and 2: a Rust Cargo workspace (`crates/gold-core`, `crates/gold`), a stateless Quickshell price-check overlay (`quickshell/GoldOverlay.qml`), and a localhost stash web UI (`crates/gold/src/web/`). See `README.md` for install/use and `CONTRIBUTING.md` for architecture.

## Commands

Rust tools live in the flake devShell (not on `PATH`); prefix Cargo commands with `nix develop -c`:

- Test (unit + golden): `nix develop -c cargo test`
- Format & lint (must stay warning-free): `nix develop -c cargo fmt --check && nix develop -c cargo clippy --all-targets`
- Build daemon binary: `nix develop -c cargo build` (`clippy` does not rebuild the binary; build before running the daemon)
- Package build (runs tests): `nix build .#default` (`flake.nix` uses an explicit `fileset` — `git add` new files and add new top-level dirs to `fileset` if packaged; `reqwest` links system `pkgs.aws-lc` via `pkg-config`)
- Dev daemon + overlay: `scripts/dev.sh` (`start` / `stop` / `logs`; runs `GOLD_DEV=1`, web UI on `:4790`, and `quickshell/dev/shell.qml` alongside any installed instance)
- Downstream nixcfg check / deploy prep (after committing and pushing here, from `../nixcfg`): `nix flake update gold && nix build --no-link .#nixosConfigurations.mercury.config.system.build.toplevel` (agent has no `sudo`; pre-build and tell the user to run `system-rebuild`)

## Layout & Subtree Guides

- `assets/en/` and `assets/poe2/en/`: shipped English game data (`client_strings.json`, `items.ndjson`, `stats.ndjson`) for PoE 1 and PoE 2, read at run time and by tests; `*.index.bin` caches beside them are gitignored. `gold data update` writes `items.extra.ndjson` / `stats.extra.ndjson` under `$XDG_DATA_HOME/gold/data` (appending only, never altering shipped matchers).
- `crates/gold-core/`: pure logic (parser, filters, pseudo stats, trade client/rate limiter, poe.ninja, PoE 2 stash sync). No UI or compositor code. See `crates/gold-core/AGENTS.md`.
- `crates/gold/`: tokio daemon, CLI (`gold ctl`, `gold stash`, `gold data update`), Hyprland/clipboard integration, and localhost stash web UI (`127.0.0.1:4789`). See `crates/gold/AGENTS.md`.
- `quickshell/`: thin stateless QML overlay (`GoldOverlay.qml`) and dev stubs (`quickshell/dev/`). See `quickshell/AGENTS.md`.

## Global Boundaries

- **Secrets**: `POESESSID` is scoped strictly to `www.pathofexile.com` (`http.rs`), stored `0600` in `$XDG_STATE_HOME/gold/poesessid` (preferred over `config.toml`), and never returned by any HTTP API or printed in errors (never print raw `toml` errors — they quote the source line).
- **Clippy**: workspace denies `pedantic` and `nursery` and warns on `unwrap_used`, `indexing_slicing`, `string_slice`, and `await_holding_lock`; any suppression must use `#[expect(..., reason = "...")]`.
