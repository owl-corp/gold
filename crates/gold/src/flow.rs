//! The price check from copy to results, and the overlay's actions.
use crate::app::App;
use crate::session::{SearchState, Session};
use crate::ui::{Action, TradeKey, Ui};
use crate::view::{self, Placement, View};
use crate::{clipboard, hypr, search};
use anyhow::{bail, Result};
use gold_core::data::BaseType;
use gold_core::parser::item::{ItemRarity, ParsedItem};
use gold_core::parser::meta::{known, ItemCategory};
use gold_core::parser::parse_clipboard;
use gold_core::price_check::filters::presets::{create_presets, FilterPreset, Unsupported};
use gold_core::price_check::filters::ItemFilters;
use gold_core::price_check::trade::category_to_trade_id_for;
use gold_core::Game;
use std::sync::Arc;

/// Runs `f` on the current session if it is still the one for `epoch`.
fn update<R>(app: &App, epoch: u64, f: impl FnOnce(&mut Session) -> R) -> Option<R> {
    let mut guard = app.session.lock();
    guard.as_mut().filter(|s| s.epoch == epoch).map(f)
}

/// Shows the session in the overlay, unless the overlay moved on to something else.
/// The check and the send happen under the session lock, so a close or a newer check can't
/// slip in between and a stale view can't reach the overlay after a newer one.
fn show(app: &App, ui: &Ui, epoch: u64) {
    let guard = app.session.lock();
    if let Some(s) = guard.as_ref().filter(|s| s.epoch == epoch && app.is_current(epoch)) {
        ui.show(&view::render(s));
    }
}

/// Shows a view that isn't part of a session, if `epoch` is still current.
fn show_standalone(app: &App, ui: &Ui, epoch: u64, view: &View) {
    let _guard = app.session.lock();
    if app.is_current(epoch) {
        ui.show(view);
    }
}

/// Hides the overlay and invalidates everything still in flight for it.
/// Returns the game whose overlay was closed, if any.
#[expect(
    clippy::significant_drop_tightening,
    reason = "epoch and ui.hide must happen under session lock"
)]
pub fn close(app: &App, ui: &Ui) -> Option<Game> {
    let guard = app.session.lock();
    let game = guard.as_ref().map(|s| s.game);
    app.next_epoch();
    ui.hide();
    game
}

/// The overlay closed itself (Esc): invalidate everything still in flight for it.
#[expect(clippy::significant_drop_tightening, reason = "epoch must bump under session lock")]
pub fn closed_by_overlay(app: &App) -> Option<Game> {
    let guard = app.session.lock();
    let game = guard.as_ref().map(|s| s.game);
    app.next_epoch();
    game
}

/// The filter presets for an item, the active one, and why there are none.
async fn build_presets(app: &App, game: Game, item: &ParsedItem) -> (Vec<FilterPreset>, usize, Option<String>) {
    let state = match app.game(game) {
        Ok(s) => s,
        Err(e) => return (vec![], 0, Some(format!("{e:#}"))),
    };
    let (presets, active, note) = match app.league(game).await {
        Err(e) => (vec![], 0, Some(format!("No league: {e:#}"))),
        Ok(league) => {
            let opts = app.preset_options(game, league);
            match create_presets(&state.data, item, &opts) {
                Ok(p) => {
                    let active = p.presets.iter().position(|x| x.id == p.active).unwrap_or(0);
                    (p.presets, active, None)
                }
                Err(e) if e.is::<Unsupported>() => (vec![], 0, Some(e.to_string())),
                Err(e) => (vec![], 0, Some(format!("Can't build a search: {e:#}"))),
            }
        }
    };
    // Currency-exchange items are priced by poe.ninja only: no presets means no search at all.
    if item.info.exchangeable == Some(true) {
        (vec![], 0, note)
    } else {
        (presets, active, note)
    }
}

/// The item as the given unique, built on the base it is now.
fn with_unique(item: &ParsedItem, unique: &BaseType) -> ParsedItem {
    let mut item = item.clone();
    item.unique_base = Some(std::mem::replace(&mut item.info, unique.clone()));
    item
}

/// The user named the unique an unidentified item is: search for that one.
fn pick(app: &Arc<App>, ui: &Ui, epoch: u64, index: usize) {
    let (game, item) = {
        let guard = app.session.lock();
        let Some(s) = guard.as_ref().filter(|s| s.epoch == epoch) else {
            return;
        };
        let Some(chosen) = s.candidates.get(index) else { return };
        let game = s.game;
        let item = with_unique(&s.item, chosen);
        drop(guard);
        (game, item)
    };
    let (app, ui) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let (presets, active, note) = build_presets(&app, game, &item).await;
        let auto = presets.get(active).is_some_and(|p| search_on_open(game, &item, p));
        let applied = update(&app, epoch, |s| {
            // a second click while the presets were being built wins only once
            if s.candidates.is_empty() {
                return false;
            }
            s.candidates.clear();
            s.item = item;
            s.presets = presets;
            s.active = active;
            s.note = note;
            s.search = SearchState::Idle;
            s.search_gen += 1;
            true
        });
        if applied == Some(true) {
            show(&app, &ui, epoch);
            if auto {
                start_search(&app, &ui, epoch);
            }
        }
    });
}

pub async fn price_check(app: &Arc<App>, ui: &Ui) -> Result<()> {
    if ui.clients() == 0 {
        bail!("no overlay connected (is the Quickshell overlay running?)");
    }
    let Some(game) = hypr::active_game().await? else {
        bail!("Path of Exile is not the focused window");
    };
    let state = app.game(game)?;
    // The epoch moves only once the copy worked: a second press while one runs must not
    // invalidate the overlay already showing.
    let text = match clipboard::copy_item(game).await {
        Ok(text) => text,
        Err(e) if e.is::<clipboard::Busy>() => return Err(e),
        Err(e) => {
            // the keybind hides stdout, so say what went wrong on screen too
            if let Ok(place) = placement().await {
                let epoch = app.next_epoch();
                show_standalone(
                    app,
                    ui,
                    epoch,
                    &view::error_view(&place, "Copy failed", vec![format!("{e:#}")]),
                );
            }
            return Err(e);
        }
    };
    let epoch = app.next_epoch();
    let place = placement().await?;

    let item = match parse_clipboard(&state.data, &text) {
        Ok(item) => item,
        Err(e) => {
            let mut lines = vec![e.code().to_string()];
            lines.extend(text.lines().take(12).map(String::from));
            show_standalone(app, ui, epoch, &view::error_view(&place, "Item not recognised", lines));
            return Ok(());
        }
    };

    // An unidentified unique is searched only once the user says which unique it is.
    let candidates: Vec<_> = if item.rarity == Some(ItemRarity::Unique) && item.status.is_unidentified {
        state
            .data
            .items
            .uniques_of_base(&item.info.ref_name)
            .into_iter()
            .cloned()
            .collect()
    } else {
        vec![]
    };
    // a base with one unique needs no question
    let (item, candidates) = match candidates.as_slice() {
        [only] => (with_unique(&item, only), vec![]),
        _ => (item, candidates),
    };
    let (presets, active, note) = if candidates.is_empty() {
        Box::pin(build_presets(app, game, &item)).await
    } else {
        (vec![], 0, None)
    };
    let auto = presets.get(active).is_some_and(|p| search_on_open(game, &item, p));
    {
        let mut guard = app.session.lock();
        if !app.is_current(epoch) {
            // closed, or replaced by a newer check, while this one was still working
            return Ok(());
        }
        *guard = Some(Session {
            epoch,
            game,
            item,
            place,
            presets,
            active,
            ninja: None,
            search: SearchState::Idle,
            search_gen: 0,
            note,
            show_hidden: false,
            fetching_more: false,
            candidates,
        });
    }
    show(app, ui, epoch);

    let (a, u) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let ninja = a.ninja(game).await.map_err(|e| format!("{e:#}"));
        update(&a, epoch, |s| s.ninja = Some(ninja));
        show(&a, &u, epoch);
    });

    if auto {
        start_search(app, ui, epoch);
    }
    Ok(())
}

/// Where the overlay goes: on the monitor under the cursor, at the cursor.
async fn placement() -> Result<Placement> {
    let cursor = hypr::cursor_pos().await?;
    let (screen, x, y) = hypr::locate(&hypr::monitors().await?, &cursor).unwrap_or((String::new(), cursor.x, cursor.y));
    Ok(Placement { screen, x, y })
}

/// Whether the search starts by itself when the overlay opens (`smartInitialSearch`).
fn search_on_open(game: Game, item: &ParsedItem, preset: &FilterPreset) -> bool {
    use ItemCategory::{Charm, HeistBlueprint, HeistContract, Idol, Relic, SanctumRelic};
    let cat = known(&item.category);
    item.rarity == Some(ItemRarity::Unique)
        || preset.id == "filters.preset_bulk"
        || item.map.completion_reward.is_some()
        || matches!(
            cat,
            Some(HeistContract | HeistBlueprint | SanctumRelic | Relic | Charm | Idol)
        )
        || (cat.and_then(|c| category_to_trade_id_for(game, c)).is_none() && item.info.ref_name != "Mercenary Warrant")
        || item.status.is_unidentified
        || item.mod_marks.is_veiled
}

fn start_search(app: &Arc<App>, ui: &Ui, epoch: u64) {
    let snapshot = {
        let mut guard = app.session.lock();
        let Some(s) = guard.as_mut().filter(|s| s.epoch == epoch) else {
            return;
        };
        let Some(preset) = s.preset().cloned() else { return };
        if matches!(s.search, SearchState::Loading) {
            return;
        }
        s.search = SearchState::Loading;
        s.search_gen += 1;
        let snapshot = (s.game, s.item.clone(), preset, s.search_gen);
        drop(guard);
        snapshot
    };
    show(app, ui, epoch);

    let (app, ui) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let (game, item, preset, generation) = snapshot;
        let result = search::run(&app, game, &item, &preset).await;
        // only the latest search for the current filters may write its result
        update(&app, epoch, |s| {
            if s.search_gen == generation {
                s.search = match result {
                    Ok(groups) => SearchState::Done(groups),
                    Err(e) => SearchState::Failed(format!("{e:#}")),
                }
            }
        });
        show(&app, &ui, epoch);
    });
}

/// Flips or cycles one trade filter. Returns whether it changed.
fn apply_trade_filter(f: &mut ItemFilters, key: TradeKey) -> bool {
    match key {
        TradeKey::Rarity => match &mut f.rarity {
            Some(r) if matches!(r.value, "normal" | "magic") => {
                r.disabled = !r.disabled;
                true
            }
            _ => false,
        },
        TradeKey::ItemLevel => f.item_level.as_mut().map(|l| l.disabled = !l.disabled).is_some(),
        TradeKey::Quality => f.quality.as_mut().map(|q| q.disabled = !q.disabled).is_some(),
        TradeKey::RuneSockets => f.rune_sockets.as_mut().map(|s| s.disabled = !s.disabled).is_some(),
        TradeKey::GemSockets => f.gem_sockets.as_mut().map(|s| s.disabled = !s.disabled).is_some(),
        TradeKey::AnyBase => f
            .search_relaxed
            .as_mut()
            .map(|r| r.disabled = Some(r.disabled != Some(true)))
            .is_some(),
        TradeKey::Influence(i) => f
            .influences
            .as_mut()
            .and_then(|v| v.get_mut(i))
            .map(|inf| inf.disabled = !inf.disabled)
            .is_some(),
    }
}

/// Fetches the next listings of the first trade search and appends them.
fn more(app: &Arc<App>, ui: &Ui, epoch: u64) {
    let snapshot = {
        let mut guard = app.session.lock();
        let Some(s) = guard.as_mut().filter(|s| s.epoch == epoch) else {
            return;
        };
        if s.fetching_more {
            return;
        }
        let SearchState::Done(groups) = &s.search else { return };
        let Some((id, ids)) = groups.iter().find_map(|g| {
            let id = g.fetch_id.clone()?;
            (!g.pending.is_empty()).then(|| {
                (
                    id,
                    g.pending.iter().take(search::MORE_ROWS).cloned().collect::<Vec<_>>(),
                )
            })
        }) else {
            return;
        };
        s.fetching_more = true;
        let snapshot = (s.game, id, ids, s.search_gen);
        drop(guard);
        snapshot
    };
    show(app, ui, epoch);

    let (app, ui) = (app.clone(), ui.clone());
    tokio::spawn(async move {
        let (game, id, ids, generation) = snapshot;
        let result = search::fetch_rows(&app, game, &id, &ids).await;
        update(&app, epoch, |s| {
            // filters changed or a new search started meanwhile: this result belongs to the old one
            if s.search_gen != generation {
                return;
            }
            s.fetching_more = false;
            match result {
                Ok(rows) => {
                    if let SearchState::Done(groups) = &mut s.search {
                        if let Some(g) = groups.iter_mut().find(|g| g.fetch_id.as_deref() == Some(&id)) {
                            g.pending.drain(..ids.len().min(g.pending.len()));
                            g.rows.extend(rows);
                        }
                    }
                }
                Err(e) => s.search = SearchState::Failed(format!("{e:#}")),
            }
        });
        show(&app, &ui, epoch);
    });
}

/// An action from the overlay: toggle or edit a filter, switch preset, search.
pub fn handle_action(app: &Arc<App>, ui: &Ui, action: &Action) {
    // actions carry the epoch of the view they were clicked in; a click on a view that
    // has since been replaced must not touch the new item's filters
    let Some(epoch) = action.epoch() else { return };
    let matches_session = app.session.lock().as_ref().is_some_and(|s| s.epoch == epoch);
    if !matches_session || !app.is_current(epoch) {
        return;
    }

    match action {
        Action::Toggle { index, .. } => {
            update(app, epoch, |s| {
                if let Some(f) = s.preset_mut().and_then(|p| p.stats.get_mut(*index)) {
                    f.disabled = !f.disabled;
                    s.search = SearchState::Idle;
                    s.search_gen += 1;
                }
            });
            show(app, ui, epoch);
        }
        Action::Set { index, min, max, .. } => {
            update(app, epoch, |s| {
                if let Some(f) = s.preset_mut().and_then(|p| p.stats.get_mut(*index)) {
                    if let Some(roll) = f.roll.as_mut() {
                        roll.min = *min;
                        roll.max = *max;
                        f.disabled = false;
                        s.search = SearchState::Idle;
                        s.search_gen += 1;
                    }
                }
            });
            show(app, ui, epoch);
        }
        Action::Preset { index, .. } => {
            update(app, epoch, |s| {
                if *index < s.presets.len() {
                    s.active = *index;
                    s.search = SearchState::Idle;
                    s.search_gen += 1;
                }
            });
            show(app, ui, epoch);
        }
        Action::Search { .. } => start_search(app, ui, epoch),
        Action::Hidden { .. } => {
            update(app, epoch, |s| s.show_hidden = !s.show_hidden);
            show(app, ui, epoch);
        }
        Action::More { .. } => more(app, ui, epoch),
        Action::Pick { index, .. } => pick(app, ui, epoch, *index),
        Action::Closed => {}
        Action::Trade { key, .. } => {
            // a changed trade filter re-runs the search, if the user had run one
            let rerun = update(app, epoch, |s| {
                let had_search = !matches!(s.search, SearchState::Idle);
                let changed = s.preset_mut().is_some_and(|p| apply_trade_filter(&mut p.filters, *key));
                if changed {
                    s.search = SearchState::Idle;
                    s.search_gen += 1;
                    s.fetching_more = false;
                }
                changed && had_search
            });
            show(app, ui, epoch);
            if rerun == Some(true) {
                start_search(app, ui, epoch);
            }
        }
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests may panic on failure")]
mod tests {
    use super::*;
    use gold_core::data::GameData;
    use gold_core::price_check::filters::presets::PresetOptions;

    fn data() -> GameData {
        GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap()
    }

    /// Whether the search starts by itself for this item text.
    fn auto_searches(text: &str) -> bool {
        let data = data();
        let item = parse_clipboard(&data, text).unwrap();
        let opts = PresetOptions {
            league: "Covens".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let presets = create_presets(&data, &item, &opts).unwrap();
        let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
        search_on_open(Game::Poe1, &item, active)
    }

    #[test]
    fn uniques_and_currency_search_on_open_but_rares_wait_for_the_button() {
        let currency = "Item Class: Stackable Currency\nRarity: Currency\nDivine Orb\n--------\nStack Size: 3/10\n";
        let unique = "Item Class: Belts\nRarity: Unique\nHeadhunter\nLeather Belt\n--------\nItem Level: 84\n";
        let rare = "Item Class: Belts\nRarity: Rare\nGhoul Twine\nStudded Belt\n--------\nItem Level: 39\n--------\n\
                    { Prefix Modifier \"Rotund\" (Tier: 4) \u{2014} Life }\n+86(85-99) to maximum Life\n";
        assert!(auto_searches(currency));
        assert!(auto_searches(unique));
        assert!(!auto_searches(rare));
    }

    #[test]
    fn unidentified_unique_candidates_share_its_base() {
        let data = data();
        let text =
            "Item Class: Belts\nRarity: Unique\nLeather Belt\n--------\nItem Level: 84\n--------\nUnidentified\n";
        let item = parse_clipboard(&data, text).unwrap();
        assert!(item.status.is_unidentified);
        let found = data.items.uniques_of_base(&item.info.ref_name);
        assert!(found.iter().any(|u| u.ref_name == "Headhunter"));
        assert!(found
            .iter()
            .all(|u| u.unique.as_ref().is_some_and(|u| u.base == "Leather Belt")));
    }

    #[test]
    fn rarity_trade_key_toggles_normal_and_magic_only() {
        let data = GameData::load_for(
            Game::Poe2,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            None,
        )
        .unwrap();
        let opts = PresetOptions {
            league: "Conquerors of Wraeclast".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let text = "Item Class: Amulets\nRarity: Normal\nStellar Amulet\n--------\nItem Level: 82\n";
        let item = parse_clipboard(&data, text).unwrap();
        let mut filters = create_presets(&data, &item, &opts).unwrap().presets.remove(0).filters;
        assert!(!filters.rarity.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::Rarity));
        assert!(filters.rarity.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::Rarity));
        assert!(!filters.rarity.as_ref().unwrap().disabled);
    }

    #[test]
    fn gem_sockets_trade_key_toggles_filter() {
        let data = GameData::load_for(
            Game::Poe2,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            None,
        )
        .unwrap();
        let opts = PresetOptions {
            league: "Conquerors of Wraeclast".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let text = "Rarity: Gem\nCast on Elemental Ailment\n--------\nMeta\nLevel: 19\n--------\nSockets: G G G G G \n";
        let item = parse_clipboard(&data, text).unwrap();
        let mut filters = create_presets(&data, &item, &opts).unwrap().presets.remove(0).filters;
        assert!(!filters.gem_sockets.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::GemSockets));
        assert!(filters.gem_sockets.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::GemSockets));
        assert!(!filters.gem_sockets.as_ref().unwrap().disabled);
    }

    #[test]
    fn rune_sockets_trade_key_toggles_filter() {
        let data = GameData::load_for(
            Game::Poe2,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            None,
        )
        .unwrap();
        let opts = PresetOptions {
            league: "Conquerors of Wraeclast".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let text = "Item Class: Foci\nRarity: Normal\nExceptional Tasalian Focus\n--------\nSockets: S S \n--------\nItem Level: 81\n";
        let item = parse_clipboard(&data, text).unwrap();
        let mut filters = create_presets(&data, &item, &opts).unwrap().presets.remove(0).filters;
        assert!(!filters.rune_sockets.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::RuneSockets));
        assert!(filters.rune_sockets.as_ref().unwrap().disabled);
        assert!(apply_trade_filter(&mut filters, TradeKey::RuneSockets));
        assert!(!filters.rune_sockets.as_ref().unwrap().disabled);
    }
}
