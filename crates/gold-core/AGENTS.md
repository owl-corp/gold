# crates/gold-core/AGENTS.md

Pure library crate: no UI, compositor, or daemon code.

## Goldens & JS-Port Invariants

- Edit `tests/golden/` by hand when `tests/corpus/` changes. Corpus items are separated by `=====`; a doubled separator leaves the next item starting with `=====` and triggers `item.parse_error` (intentional). Copied real items append to `$XDG_STATE_HOME/gold/items.log` for growing the corpus.
- Preserve JS-port numeric and serialization quirks (covered by goldens):
  - Integer fields (`levels`, `tiers`, `quality`, `armour`, sockets, stack size, filter values) are `i64`/`Option<i64>` via `js::parse_int`/`js::int` (`NaN` -> `None`).
  - Rolls, poe.ninja prices, and weapon stats stay `f64` via `js.rs` (`!= 0.0 && !is_nan()` truthiness) and `ninja::to_fixed_1` (half-away-from-zero rounding, not Rust's `{:.1}` half-to-even).
  - Data structs are lossless (`extra` captures unknown JSON fields); outputs serialize to golden camelCase shapes (`skip_serializing_if` for undefined, 1e-9 float tolerance); `serde_json` enables `preserve_order` for API result ordering.
- Unsupported items ("not supported"): expedition logbooks, `"not"`/`"count"` filter groups.

## HTTP, Trade API & Stash Sync

- `http.rs` sets 5 s connect / 20 s total timeout (`reqwest` defaults to none) and exposes `SessionJar` for live `POESESSID` updates scoped strictly to `www.pathofexile.com`.
- **Trade API schemas (PoE 1 vs PoE 2)**: verify trade request changes and "Unavailable stat" bugs against live `/api/trade2/data/stats` or `/api/trade2/data/filters` (or `/api/trade/...`) using a `gold-native/<ver> (contact: ...)` User-Agent and a test search on `Standard`, rather than assuming PoE 1 and PoE 2 share wire formats. `trade2` has no `value.option` field — every option stat is encoded in the stat ID as `<id>|<option>`, and option+roll stats keep the option ID on `translation.value` and the roll in `contributes`.
- **PoE 2 stash sync (`src/stash/`)**: GGG has no PoE 2 stash API, so `stash` queries the user's own public/merchant listings via `/api/trade2/search` (`status: "any"`, `sale_type: "any"`, `account: { input }`) and splits capped buckets (`query.rs`).
  - `/api/trade2/search` returns at most 50 IDs per query; Uncut Gems are in category `gem` (`frameType: 5`, `ilvl: 0`) and do not match `gem_level`/`ilvl`/`area_level`/`req.lvl` (split via `term`), and same-tab items share `indexed` timestamps so reverse-sort (`indexed: asc`) is only used on unsplittable leaves.
  - `TradeClient::raw_search` / `raw_fetch` bypass `prevent_queue_creation` and return typed `RateLimited` on HTTP 429 / error code 3 so `sync_stash` can save partial progress without pruning unseen items.
  - Only prune cached listing IDs when discovery finishes without truncation or rate limiting.
