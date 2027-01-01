//! What the overlay shows. The QML renders this JSON as it is and keeps no state.
//! The structs below are that contract: field names are what `GoldOverlay.qml` reads.
use crate::session::{Row, SearchState, Session};
use crate::ui::TradeKey;
use gold_core::parser::item::{ItemRarity, ParsedItem};
use gold_core::price_check::details::{get_details_id_for, is_valuable_basetype, DetailsId};
use gold_core::price_check::filters::util::round_roll;
use gold_core::price_check::filters::FilterTag;
use gold_core::price_check::ninja::{auto_currency, delta_from_graph, display_rounding, Currency, NinjaDb};
use gold_core::price_check::related;
use gold_core::Game;
use serde::Serialize;

#[derive(Clone, Debug, Serialize)]
pub struct Placement {
    pub screen: String,
    pub x: i32,
    pub y: i32,
}

/// What `show` sends: a plain message or the overlay of a session.
#[derive(Debug, Serialize)]
#[serde(untagged)]
pub enum View {
    Error(ErrorView),
    Session(Box<SessionView>),
}

#[derive(Debug, Serialize)]
pub struct ErrorView {
    title: String,
    lines: Vec<String>,
    #[serde(flatten)]
    place: Placement,
}

pub fn error_view(p: &Placement, title: &str, lines: Vec<String>) -> View {
    View::Error(ErrorView {
        title: title.to_string(),
        lines,
        place: p.clone(),
    })
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionView {
    epoch: u64,
    title: String,
    subtitle: String,
    rarity: &'static str,
    price: Price,
    presets: Vec<PresetView>,
    filters: Vec<FilterView>,
    hidden_count: usize,
    show_hidden: bool,
    trade_filters: Option<TradeFiltersView>,
    trade: TradeView,
    lines: Vec<String>,
    /// Names to choose from when the item is an unidentified unique.
    candidates: Vec<Candidate>,
    #[serde(flatten)]
    place: Placement,
}

#[derive(Debug, Serialize)]
pub struct Candidate {
    name: String,
    icon: String,
}

/// The poe.ninja price: either a `status` message or the amount with its extras.
#[derive(Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Price {
    #[serde(skip_serializing_if = "Option::is_none")]
    status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    amount: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    average: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    groups: Option<Vec<PriceGroup>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trend: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    trend_text: Option<String>,
}

impl Price {
    fn status(status: impl Into<String>) -> Self {
        Self {
            status: Some(status.into()),
            ..Self::default()
        }
    }
}

#[derive(Debug, Serialize)]
pub struct PriceGroup {
    #[serde(skip_serializing_if = "Option::is_none")]
    heading: Option<&'static str>,
    rows: Vec<PriceRow>,
}

#[derive(Debug, Serialize)]
pub struct PriceRow {
    name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    chaos: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    amount: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unit: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    url: Option<String>,
    current: bool,
}

#[derive(Debug, Serialize)]
pub struct PresetView {
    index: usize,
    name: &'static str,
    active: bool,
}

#[derive(Debug, Serialize)]
pub struct FilterView {
    index: usize,
    text: String,
    tag: FilterTag,
    on: bool,
    not: bool,
    min: Option<f64>,
    max: Option<f64>,
    editable: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TradeFiltersView {
    currency: Option<String>,
    toggles: Vec<TradeToggle>,
}

/// An item-level filter the overlay can switch on or off.
#[derive(Debug, Serialize)]
pub struct TradeToggle {
    key: TradeKey,
    text: String,
    on: bool,
}

#[derive(Debug, Serialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum TradeView {
    Idle,
    Loading,
    Failed { message: String },
    Done { groups: Vec<ResultGroup> },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResultGroup {
    heading: Option<String>,
    total: u64,
    url: String,
    rows: Vec<RowView>,
    more: bool,
    fetching_more: bool,
}

#[derive(Debug, Serialize)]
pub struct RowView {
    price: String,
    detail: String,
    status: &'static str,
    who: String,
    mine: bool,
    count: u32,
}

const fn rarity_name(item: &ParsedItem) -> &'static str {
    match item.rarity {
        Some(ItemRarity::Normal) => "normal",
        Some(ItemRarity::Magic) => "magic",
        Some(ItemRarity::Rare) => "rare",
        Some(ItemRarity::Unique) => "unique",
        None => "currency",
    }
}

/// The whole overlay for a session.
pub fn render(s: &Session) -> View {
    let item = &s.item;

    let (title, subtitle) = if item.info.ref_name == item.info.name && item.rarity != Some(ItemRarity::Unique) {
        (item.info.name.clone(), String::new())
    } else {
        (
            item.info.name.clone(),
            item.unique_base.as_ref().map_or_default(|b| b.name.clone()),
        )
    };

    let price = match &s.ninja {
        None => Price::status("Loading prices…"),
        Some(Err(e)) => Price::status(format!("Prices unavailable: {e}")),
        Some(Ok(db)) => ninja_price(item, db),
    };

    let filters = filter_views(s);

    let hidden_count = s.preset().map_or(0, |p| {
        p.stats.iter().filter(|f| f.hidden.is_some() && f.disabled).count()
    });
    let trade_filters = trade_filters_view(s);

    let presets = s
        .presets
        .iter()
        .enumerate()
        .map(|(index, p)| PresetView {
            index,
            name: preset_name(p.id),
            active: index == s.active,
        })
        .collect();

    let trade = trade_view(s);

    View::Session(Box::new(SessionView {
        epoch: s.epoch,
        title,
        subtitle,
        rarity: rarity_name(item),
        price,
        presets,
        filters,
        hidden_count,
        show_hidden: s.show_hidden,
        trade_filters,
        trade,
        lines: s
            .note
            .iter()
            .cloned()
            .chain(item.unknown_modifiers.iter().map(|m| format!("? {}", m.text)))
            .collect(),
        candidates: candidate_views(s),
        place: s.place.clone(),
    }))
}

fn trade_filters_view(s: &Session) -> Option<TradeFiltersView> {
    let f = &s.preset()?.filters;
    let mut toggles = Vec::new();
    if let Some(r) = f.search_relaxed.as_ref().filter(|r| r.sub.is_none()) {
        let any = r.disabled != Some(true);
        toggles.push(TradeToggle {
            key: TradeKey::AnyBase,
            text: if any { "any base" } else { "this base only" }.into(),
            on: any,
        });
    }
    if let Some(r) = f.rarity.as_ref().filter(|r| matches!(r.value, "normal" | "magic")) {
        toggles.push(TradeToggle {
            key: TradeKey::Rarity,
            text: format!("{} only", r.value),
            on: !r.disabled,
        });
    }
    if let Some(l) = &f.item_level {
        let text = l.max.filter(|m| *m != 0).map_or_else(
            || format!("ilvl ≥ {}", l.value),
            |max| format!("ilvl {}–{max}", l.value),
        );
        toggles.push(TradeToggle {
            key: TradeKey::ItemLevel,
            text,
            on: !l.disabled,
        });
    }
    if let Some(q) = &f.quality {
        let text = match q.max {
            Some(max) if max == q.value => format!("quality {}%", q.value),
            Some(max) => format!("quality {}–{max}%", q.value),
            None => format!("quality ≥ {}%", q.value),
        };
        toggles.push(TradeToggle {
            key: TradeKey::Quality,
            text,
            on: !q.disabled,
        });
    }
    if let Some(s) = &f.rune_sockets {
        toggles.push(TradeToggle {
            key: TradeKey::RuneSockets,
            text: format!("sockets ≥ {}", s.value),
            on: !s.disabled,
        });
    }
    if let Some(s) = &f.gem_sockets {
        toggles.push(TradeToggle {
            key: TradeKey::GemSockets,
            text: format!("sockets ≥ {}", s.value),
            on: !s.disabled,
        });
    }
    for (i, inf) in f.influences.iter().flatten().enumerate() {
        toggles.push(TradeToggle {
            key: TradeKey::Influence(i),
            text: format!("{:?} influence", inf.value),
            on: !inf.disabled,
        });
    }
    Some(TradeFiltersView {
        currency: f.trade.currency.clone(),
        toggles,
    })
}

fn candidate_views(s: &Session) -> Vec<Candidate> {
    s.candidates
        .iter()
        .map(|c| Candidate {
            name: c.name.clone(),
            icon: c.icon.clone(),
        })
        .collect()
}

/// The stat filter rows of the active preset.
fn filter_views(s: &Session) -> Vec<FilterView> {
    s.preset().map_or_default(|p| {
        p.stats
            .iter()
            .enumerate()
            // hidden filters that are switched on still shape the search, so they stay visible
            .filter(|(_, f)| s.show_hidden || f.hidden.is_none() || !f.disabled)
            .map(|(index, f)| {
                let value = f.roll.as_ref().map(|r| r.value);
                let text = value.map_or_else(
                    || f.text.clone(),
                    |v| {
                        f.text.replace(
                            '#',
                            &display_rounding(round_roll(v, f.roll.as_ref().is_some_and(|r| r.dp)), false),
                        )
                    },
                );
                FilterView {
                    index,
                    text,
                    tag: f.tag,
                    on: !f.disabled,
                    not: f.not.unwrap_or(false),
                    min: f.roll.as_ref().and_then(|r| r.min),
                    max: f.roll.as_ref().and_then(|r| r.max),
                    editable: f.roll.is_some(),
                }
            })
            .collect()
    })
}

/// The trade search state as the overlay shows it.
fn trade_view(s: &Session) -> TradeView {
    match &s.search {
        SearchState::Idle => TradeView::Idle,
        SearchState::Loading => TradeView::Loading,
        SearchState::Failed(message) => TradeView::Failed {
            message: message.clone(),
        },
        SearchState::Done(groups) => TradeView::Done {
            groups: groups
                .iter()
                .map(|g| ResultGroup {
                    heading: g.heading.clone(),
                    total: g.total,
                    url: g.url.clone(),
                    rows: grouped_rows(&g.rows),
                    more: g.fetch_id.is_some() && !g.pending.is_empty(),
                    fetching_more: s.fetching_more,
                })
                .collect(),
        },
    }
}

/// Amount and unit text for a core-currency value, in divines when that reads better.
fn fmt_price(db: &NinjaDb, rate: Option<f64>, core: f64, is_divine: bool) -> (String, &'static str) {
    let v = auto_currency(core, if is_divine { None } else { rate });
    match v.currency {
        Currency::Chaos if is_divine => (display_rounding(core, false), db.core_unit()),
        // under 0.1 rounding shows 0 or a coarse 0.1: say how many one unit buys
        Currency::Chaos if v.min > 0.0 && v.min < 0.1 => (display_rounding(1.0 / v.min, false), db.core_per_unit()),
        Currency::Chaos => (display_rounding(v.min, false), db.core_unit()),
        Currency::Div => (display_rounding(v.min, false), "div"),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SetKey<'a> {
    DeliriumOrb,
    Catalyst(bool),
    Essence(&'a str),
    Liquid(bool),
    Rune(&'static str),
    UncutGem(&'static str),
    Idol(bool),
}

fn poe2_set_key(name: &str) -> Option<SetKey<'static>> {
    if name.starts_with("Lesser Essence of ") {
        Some(SetKey::Essence("Lesser"))
    } else if name.starts_with("Greater Essence of ") {
        Some(SetKey::Essence("Greater"))
    } else if name.starts_with("Perfect Essence of ") {
        Some(SetKey::Essence("Perfect"))
    } else if name.starts_with("Essence of ") {
        Some(SetKey::Essence(""))
    } else if name.ends_with(" Catalyst") {
        Some(SetKey::Catalyst(name.starts_with("Refined ")))
    } else if name.contains("Liquid ") {
        Some(SetKey::Liquid(name.starts_with("Ancient ")))
    } else if name.starts_with("Ancient Rune of ") {
        Some(SetKey::Rune("Ancient of"))
    } else if name.starts_with("Warding Rune of ") {
        Some(SetKey::Rune("Warding of"))
    } else if name.starts_with("Greater Rune of ") {
        Some(SetKey::Rune("Greater of"))
    } else if name.starts_with("Rune of ") {
        Some(SetKey::Rune("of"))
    } else if name.ends_with(" Rune") {
        let tier = if name.starts_with("Lesser ") {
            "Lesser"
        } else if name.starts_with("Greater ") {
            "Greater"
        } else if name.starts_with("Perfect ") {
            "Perfect"
        } else {
            ""
        };
        Some(SetKey::Rune(tier))
    } else if name.starts_with("Uncut Skill Gem") {
        Some(SetKey::UncutGem("Skill"))
    } else if name.starts_with("Uncut Spirit Gem") {
        Some(SetKey::UncutGem("Spirit"))
    } else if name.starts_with("Uncut Support Gem") {
        Some(SetKey::UncutGem("Support"))
    } else if name.starts_with("Idol of ") {
        Some(SetKey::Idol(true))
    } else if name.ends_with(" Idol") {
        Some(SetKey::Idol(false))
    } else {
        None
    }
}

/// Family key for items ranked together with peers in their poe.ninja section.
fn set_key<'a>(game: Game, ns: &str, name: &'a str) -> Option<SetKey<'a>> {
    if ns != "ITEM" {
        return None;
    }
    match game {
        Game::Poe1 => {
            if name.ends_with(" Delirium Orb") {
                return Some(SetKey::DeliriumOrb);
            }
            if name.ends_with(" Catalyst") {
                return Some(SetKey::Catalyst(false));
            }
            // Tierless essences (Delirium, Horror, Hysteria, Insanity) are as dear as Deafening.
            match name.split_once(" Essence of ") {
                Some((tier, _)) => Some(SetKey::Essence(tier)),
                None if name.starts_with("Essence of ") => Some(SetKey::Essence("Deafening")),
                None => None,
            }
        }
        Game::Poe2 => poe2_set_key(name),
    }
}

/// Related items, or else all of a small category, not only this item.
fn price_groups(
    db: &NinjaDb,
    id: &DetailsId,
    found: &gold_core::price_check::ninja::Price,
    rate: Option<f64>,
) -> Option<Vec<PriceGroup>> {
    let game = db.game();
    let fmt = |chaos: f64, is_divine: bool| fmt_price(db, rate, chaos, is_divine);
    let row = |name: String, p: Option<(f64, String)>, current: bool| match p {
        Some((chaos, url)) => {
            let (amount, unit) = fmt(chaos, name == "Divine Orb");
            PriceRow {
                name,
                chaos: Some(chaos),
                amount: Some(amount),
                unit: Some(unit),
                url: Some(url),
                current,
            }
        }
        None => PriceRow {
            name,
            chaos: None,
            amount: None,
            unit: None,
            url: None,
            current,
        },
    };
    if let Some(key) = set_key(game, &id.ns, &id.name) {
        if let Some(all) = db.section_prices(&id.ns, &id.name, id.variant.as_deref()) {
            let mut rows: Vec<PriceRow> = all
                .iter()
                .filter(|p| set_key(game, &id.ns, &p.info.name).as_ref() == Some(&key))
                .map(|p| {
                    let current = p.info.name == found.info.name && p.info.variant == found.info.variant;
                    row(p.info.name.clone(), Some((p.info.chaos, p.url.clone())), current)
                })
                .collect();
            if rows.len() > 1 {
                sort_by_price(&mut rows);
                return Some(vec![PriceGroup { heading: None, rows }]);
            }
        }
    }
    let curated = related::find_group_for(game, &id.ns, &id.name, id.variant.as_deref()).map(|g| {
        let rows = |ids: &[String], heading: &'static str| {
            let keys: Vec<_> = ids.iter().filter_map(|i| related::parse_key(i)).collect();
            let mut rows: Vec<PriceRow> = keys
                .iter()
                .map(|k| {
                    // the variant tells apart entries that share a name
                    let dup = keys.iter().filter(|o| o.name == k.name).count() > 1;
                    let name = match k.variant {
                        Some(v) if dup => format!("{} ({v})", k.name),
                        _ => k.name.to_string(),
                    };
                    let p = db.find(k.ns, k.name, k.variant).map(|p| (p.info.chaos, p.url));
                    let current = k.ns == id.ns && k.name == id.name && k.variant == id.variant.as_deref();
                    row(name, p, current)
                })
                .collect();
            sort_by_price(&mut rows);
            (!rows.is_empty()).then_some(PriceGroup {
                heading: Some(heading),
                rows,
            })
        };
        [rows(&g.query, "Related"), rows(&g.items, "Drops / used for")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
    });
    let show_full_section = match game {
        Game::Poe1 => id.ns == "ITEM" && id.name.starts_with("Omen of "),
        Game::Poe2 => matches!(
            db.section_url(&id.ns, &id.name, id.variant.as_deref()),
            Some("omens" | "abyssal-bones" | "soul-cores")
        ),
    };
    curated.filter(|g| !g.is_empty()).or_else(|| {
        let all = db.section_prices(&id.ns, &id.name, id.variant.as_deref())?;
        (all.len() > 1 && (all.len() <= SMALL_CATEGORY || show_full_section)).then(|| {
            let mut rows: Vec<PriceRow> = all
                .iter()
                .map(|p| {
                    let name = match p.info.variant.as_deref() {
                        Some(v) if !v.is_empty() => format!("{}, {v}", p.info.name),
                        _ => p.info.name.clone(),
                    };
                    let current = p.info.name == found.info.name && p.info.variant == found.info.variant;
                    row(name, Some((p.info.chaos, p.url.clone())), current)
                })
                .collect();
            sort_by_price(&mut rows);
            vec![PriceGroup { heading: None, rows }]
        })
    })
}

/// Listings from the same seller at the same price are one row with a count.
fn grouped_rows(rows: &[Row]) -> Vec<RowView> {
    let mut groups: Vec<(&Row, u32)> = Vec::new();
    for r in rows {
        match groups
            .iter_mut()
            .find(|(g, _)| g.who == r.who && g.price == r.price && g.status == r.status)
        {
            Some((_, n)) => *n += 1,
            None => groups.push((r, 1)),
        }
    }
    groups
        .into_iter()
        .map(|(r, count)| RowView {
            price: r.price.clone(),
            detail: r.detail.clone(),
            status: r.status,
            who: r.who.clone(),
            mine: r.mine,
            count,
        })
        .collect()
}

fn preset_name(id: &str) -> &'static str {
    match id {
        "filters.preset_pseudo" => "Similar",
        "filters.preset_exact" => "Exact",
        "filters.preset_bulk" => "Bulk",
        "filters.preset_base_item" => "Base item",
        _ => "Search",
    }
}

/// Most valuable first; entries without a price go last. Stable, so ties keep their order.
fn sort_by_price(rows: &mut [PriceRow]) {
    let chaos = |r: &PriceRow| r.chaos.unwrap_or(f64::NEG_INFINITY);
    rows.sort_by(|a, b| chaos(b).total_cmp(&chaos(a)));
}

/// Sections of poe.ninja with at most this many entries are shown whole.
const SMALL_CATEGORY: usize = 10;

fn ninja_price(item: &ParsedItem, db: &NinjaDb) -> Price {
    if is_valuable_basetype(item) && item.rarity != Some(ItemRarity::Unique) {
        // Equipment is priced by its mods on the trade site, not by poe.ninja.
        return Price::status("Priced by its mods on the trade site");
    }
    let Some(id) = get_details_id_for(item, db.game()) else {
        return Price::status("No price data for this item");
    };
    let Some(found) = db.find(&id.ns, &id.name, id.variant.as_deref()) else {
        return Price::status("Not listed on poe.ninja");
    };

    let rate = db.divine_rate();
    let fmt = |chaos: f64, is_divine: bool| fmt_price(db, rate, chaos, is_divine);
    let (amount, unit) = fmt(found.info.chaos, item.info.ref_name == "Divine Orb");
    let mut price = Price {
        amount: Some(amount),
        unit: Some(unit),
        url: Some(found.url.clone()),
        ..Price::default()
    };
    if db.game() == Game::Poe1 && id.ns == "ITEM" && id.name.ends_with(" Thread") {
        if let Some(avg) = db.average_chaos_by_suffix("ITEM", " Thread") {
            let v = auto_currency(avg, rate);
            let (n, u) = match v.currency {
                Currency::Chaos => (display_rounding(v.min, false), db.core_unit()),
                Currency::Div => (display_rounding(v.min, false), "div"),
            };
            price.average = Some(format!("all threads avg {n} {u}"));
        }
    }
    price.groups = price_groups(db, &id, &found, rate);
    if let Some(trend) = delta_from_graph(&found.info.graph) {
        price.trend = Some(trend.forecast);
        price.trend_text = Some(trend.text);
    }
    price
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests may panic on failure")]
mod tests {
    use super::*;
    use crate::session::Session;
    use gold_core::data::GameData;
    use gold_core::parser::parse_clipboard;
    use std::sync::Arc;

    const NINJA: &str = r#"{"currencyOverviews":[{"type":"Currency","lines":[
        {"name":"Chaos Orb","chaos":1,"graph":[null,null,null,null,null,null,-37.23]},
        {"name":"Divine Orb","chaos":150.5,"graph":[null,null,null,null,null,null,3.2]}]}],"itemOverviews":[]}"#;

    fn view_of(text: &str) -> serde_json::Value {
        let data = GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap();
        let item = parse_clipboard(&data, text).unwrap();
        let db = Ok(Arc::new(NinjaDb::from_json("Covens", NINJA.as_bytes()).unwrap()));
        let view = render(&Session {
            epoch: 1,
            game: gold_core::Game::Poe1,
            item,
            place: Placement {
                screen: "DP-1".into(),
                x: 10,
                y: 20,
            },
            presets: vec![],
            active: 0,
            ninja: Some(db),
            search: SearchState::Idle,
            search_gen: 0,
            note: None,
            show_hidden: false,
            fetching_more: false,
            candidates: vec![],
        });
        serde_json::to_value(view).unwrap()
    }

    #[test]
    fn small_ninja_category_lists_every_entry() {
        let v = view_of("Item Class: Stackable Currency\nRarity: Currency\nDivine Orb\n--------\nStack Size: 3/10\n");
        let groups = v["price"]["groups"].as_array().unwrap();
        let all = groups[0]["rows"].as_array().unwrap();
        assert_eq!(all.len(), 2);
        // most valuable first
        assert_eq!(all[0]["name"], "Divine Orb");
        assert_eq!(all[0]["current"], true);
        assert_eq!(all[1]["name"], "Chaos Orb");
    }

    #[test]
    fn filter_rows_keep_their_index_and_hide_hidden_disabled_filters() {
        use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
        let data = GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap();
        let text = "Item Class: Belts\nRarity: Rare\nGhoul Twine\nStudded Belt\n--------\nItem Level: 39\n--------\n\
                    { Prefix Modifier \"Rotund\" (Tier: 4) \u{2014} Life }\n+86(85-99) to maximum Life\n\
                    { Suffix Modifier \"of the Salamander\" (Tier: 7) \u{2014} Elemental, Fire, Resistance }\n+16(12-17)% to Fire Resistance\n";
        let item = parse_clipboard(&data, text).unwrap();
        let opts = PresetOptions {
            league: "Covens".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let presets = create_presets(&data, &item, &opts).unwrap().presets;
        let stats = presets[0].stats.clone();
        let v = serde_json::to_value(render(&Session {
            epoch: 7,
            game: gold_core::Game::Poe1,
            item,
            place: Placement {
                screen: "DP-1".into(),
                x: 0,
                y: 0,
            },
            presets,
            active: 0,
            ninja: None,
            search: SearchState::Idle,
            search_gen: 0,
            note: None,
            show_hidden: false,
            fetching_more: false,
            candidates: vec![],
        }))
        .unwrap();

        assert_eq!(v["epoch"], 7);
        let rows = v["filters"].as_array().unwrap();
        // every row's `index` points at the same filter in the full list the daemon edits
        for row in rows {
            let f = &stats[row["index"].as_u64().unwrap() as usize];
            assert!(
                f.hidden.is_none() || !f.disabled,
                "hidden and disabled filters must not be shown"
            );
        }
        let life = rows
            .iter()
            .find(|r| r["text"].as_str().unwrap().contains("total maximum Life"))
            .unwrap();
        assert_eq!(life["on"], true);
        assert_eq!(life["editable"], true);
    }

    #[test]
    fn same_seller_and_price_collapse_into_one_counted_row() {
        let row = |who: &str, price: &str| Row {
            price: price.into(),
            detail: String::new(),
            status: "online",
            who: who.into(),
            mine: false,
        };
        let rows = [
            row("a", "1 divine"),
            row("b", "1 divine"),
            row("a", "1 divine"),
            row("a", "2 divine"),
        ];
        let g = grouped_rows(&rows);
        let counts: Vec<_> = g.iter().map(|r| (r.who.as_str(), r.count)).collect();
        assert_eq!(counts, [("a", 2), ("b", 1), ("a", 1)]);
    }

    #[test]
    fn chaos_orb_is_one_chaos() {
        let v = view_of("Item Class: Stackable Currency\nRarity: Currency\nChaos Orb\n--------\nStack Size: 5/20\n");
        assert_eq!(v["price"]["amount"], "1");
        assert_eq!(v["price"]["unit"], "c");
    }

    #[test]
    fn divine_orb_shows_its_chaos_value() {
        let v = view_of("Item Class: Stackable Currency\nRarity: Currency\nDivine Orb\n--------\nStack Size: 1/10\n");
        assert_eq!(v["price"]["unit"], "c");
        assert_eq!(v["price"]["amount"], "151");
    }

    #[test]
    fn quality_toggle_labels_and_states_match_bands() {
        use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
        let data = GameData::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap();
        let opts = PresetOptions {
            league: "Covens".into(),
            currency: None,
            collapse_listings: "api",
            activate_stock_filter: false,
        };
        let cases = [
            ("", "quality 0%", false),
            ("Quality: +12% (augmented)\n", "quality 1–19%", false),
            ("Quality: +20% (augmented)\n", "quality 20%", true),
            ("Quality: +26% (augmented)\n", "quality ≥ 26%", true),
        ];
        for (quality_line, label, on) in cases {
            let text = format!(
                "Item Class: Body Armours\nRarity: Rare\nHavoc Shell\nAstral Plate\n--------\n\
                 {quality_line}Armour: 711\n--------\nItem Level: 84\n--------\n+90 to maximum Life\n"
            );
            let item = parse_clipboard(&data, &text).unwrap();
            let presets = create_presets(&data, &item, &opts).unwrap().presets;
            let v = serde_json::to_value(render(&Session {
                epoch: 1,
                game: gold_core::Game::Poe1,
                item,
                place: Placement {
                    screen: "DP-1".into(),
                    x: 0,
                    y: 0,
                },
                presets,
                active: 0,
                ninja: None,
                search: SearchState::Idle,
                search_gen: 0,
                note: None,
                show_hidden: false,
                fetching_more: false,
                candidates: vec![],
            }))
            .unwrap();
            let toggle = v["tradeFilters"]["toggles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["key"] == "quality")
                .unwrap();
            assert_eq!(toggle["text"], label);
            assert_eq!(toggle["on"], on);
        }
    }

    #[test]
    fn poe2_normal_item_shows_normal_only_toggle() {
        use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
        let data = GameData::load_for(
            gold_core::Game::Poe2,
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
        let presets = create_presets(&data, &item, &opts).unwrap().presets;
        let v = serde_json::to_value(render(&Session {
            epoch: 1,
            game: gold_core::Game::Poe2,
            item,
            place: Placement {
                screen: "DP-1".into(),
                x: 0,
                y: 0,
            },
            presets,
            active: 0,
            ninja: None,
            search: SearchState::Idle,
            search_gen: 0,
            note: None,
            show_hidden: false,
            fetching_more: false,
            candidates: vec![],
        }))
        .unwrap();
        let toggle = v["tradeFilters"]["toggles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["key"] == "rarity")
            .unwrap();
        assert_eq!(toggle["text"], "normal only");
        assert_eq!(toggle["on"], true);
    }

    #[test]
    fn poe2_gem_shows_gem_sockets_toggle() {
        use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
        let data = GameData::load_for(
            gold_core::Game::Poe2,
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
        for (sockets_line, label, on) in [
            ("Sockets: G G \n", "sockets ≥ 2", false),
            ("Sockets: G G G G G \n", "sockets ≥ 5", true),
        ] {
            let text = format!(
                "Rarity: Gem\nCast on Elemental Ailment\n--------\nBuff, Persistent, Trigger, Lightning, Cold, Fire, Meta\n\
                 Level: 19\nQuality: +20% (augmented)\n--------\n{sockets_line}"
            );
            let item = parse_clipboard(&data, &text).unwrap();
            let presets = create_presets(&data, &item, &opts).unwrap().presets;
            let v = serde_json::to_value(render(&Session {
                epoch: 1,
                game: gold_core::Game::Poe2,
                item,
                place: Placement {
                    screen: "DP-1".into(),
                    x: 0,
                    y: 0,
                },
                presets,
                active: 0,
                ninja: None,
                search: SearchState::Idle,
                search_gen: 0,
                note: None,
                show_hidden: false,
                fetching_more: false,
                candidates: vec![],
            }))
            .unwrap();
            let toggle = v["tradeFilters"]["toggles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["key"] == "gemSockets")
                .unwrap();
            assert_eq!(toggle["text"], label);
            assert_eq!(toggle["on"], on);
        }
    }

    #[test]
    fn poe2_equipment_shows_rune_sockets_toggle() {
        use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
        let data = GameData::load_for(
            gold_core::Game::Poe2,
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
        for (name, sockets_line, label, on) in [
            ("Tasalian Focus", "Sockets: S \n", "sockets ≥ 1", false),
            ("Exceptional Tasalian Focus", "Sockets: S S \n", "sockets ≥ 2", true),
        ] {
            let text = format!(
                "Item Class: Foci\nRarity: Normal\n{name}\n--------\nEnergy Shield: 91\n--------\n\
                 {sockets_line}--------\nItem Level: 81\n"
            );
            let item = parse_clipboard(&data, &text).unwrap();
            let presets = create_presets(&data, &item, &opts).unwrap().presets;
            let v = serde_json::to_value(render(&Session {
                epoch: 1,
                game: gold_core::Game::Poe2,
                item,
                place: Placement {
                    screen: "DP-1".into(),
                    x: 0,
                    y: 0,
                },
                presets,
                active: 0,
                ninja: None,
                search: SearchState::Idle,
                search_gen: 0,
                note: None,
                show_hidden: false,
                fetching_more: false,
                candidates: vec![],
            }))
            .unwrap();
            let toggle = v["tradeFilters"]["toggles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["key"] == "runeSockets")
                .unwrap();
            assert_eq!(toggle["text"], label);
            assert_eq!(toggle["on"], on);
        }
    }

    /// Builds a minimal `PoE` 2 `NinjaDb` from `(POE2_OVERVIEWS index, json)` pairs.
    fn poe2_db(core_currency: Option<&str>, entries: &[(usize, Vec<u8>)]) -> NinjaDb {
        let mut raw: Vec<Option<Vec<u8>>> = vec![None; 24];
        for (idx, bytes) in entries {
            raw[*idx] = Some(bytes.clone());
        }
        NinjaDb::from_poe2_overviews("Rise of the Abyssal", core_currency, &raw).unwrap()
    }

    fn exchange_json(exalted_rate: f64, chaos_rate: f64, items: &[(&str, f64)]) -> Vec<u8> {
        let defs: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, (name, _))| serde_json::json!({ "id": format!("i{i}"), "name": name }))
            .collect();
        let lines: Vec<_> = items
            .iter()
            .enumerate()
            .map(|(i, (_, val))| serde_json::json!({ "id": format!("i{i}"), "primaryValue": val }))
            .collect();
        serde_json::to_vec(&serde_json::json!({
            "core": { "rates": { "exalted": exalted_rate, "chaos": chaos_rate } },
            "items": defs,
            "lines": lines,
        }))
        .unwrap()
    }

    fn stash_json(items: &[(&str, &str, f64)]) -> Vec<u8> {
        let lines: Vec<_> = items
            .iter()
            .map(|(name, base, val)| serde_json::json!({ "name": name, "baseType": base, "primaryValue": val }))
            .collect();
        serde_json::to_vec(&serde_json::json!({ "lines": lines })).unwrap()
    }

    #[test]
    fn poe2_fmt_price_formats_ex_per_ex_div_and_divine_orb() {
        let currency = exchange_json(100.0, 50.0, &[("Exalted Orb", 0.01)]);
        let db = poe2_db(None, &[(0, currency.clone())]);
        let rate = db.divine_rate();
        assert_eq!(rate, Some(100.0));

        assert_eq!(fmt_price(&db, rate, 25.0, false), ("25".into(), "ex"));
        assert_eq!(fmt_price(&db, rate, 0.05, false), ("20".into(), "per ex"));
        assert_eq!(
            fmt_price(&db, rate, 250.0, false),
            ("2\u{200a}.\u{200a}5".into(), "div")
        );
        assert_eq!(fmt_price(&db, rate, 100.0, true), ("100".into(), "ex"));

        let chaos_db = poe2_db(Some("chaos"), &[(0, currency)]);
        let chaos_rate = chaos_db.divine_rate();
        assert_eq!(fmt_price(&chaos_db, chaos_rate, 12.0, false), ("12".into(), "c"));
        assert_eq!(fmt_price(&chaos_db, chaos_rate, 0.05, false), ("20".into(), "per c"));
    }

    #[test]
    fn poe2_set_key_partitions_all_families() {
        let key = |name| set_key(Game::Poe2, "ITEM", name);

        // Essences: 4 disjoint tiers; normal + corrupted share bare "Essence of ".
        assert_eq!(key("Lesser Essence of the Body"), key("Lesser Essence of Battle"));
        assert_eq!(key("Essence of the Body"), key("Essence of Delirium"));
        assert_eq!(key("Greater Essence of the Body"), key("Greater Essence of Battle"));
        assert_eq!(key("Perfect Essence of the Body"), key("Perfect Essence of Battle"));
        assert_ne!(key("Lesser Essence of the Body"), key("Essence of the Body"));
        assert_ne!(key("Essence of the Body"), key("Greater Essence of the Body"));
        assert_ne!(key("Greater Essence of the Body"), key("Perfect Essence of the Body"));
        assert_eq!(key("Bloodbound Essence"), None);

        // Catalysts: Refined vs base.
        assert_eq!(key("Refined Adaptive Catalyst"), key("Refined Esh's Catalyst"));
        assert_eq!(key("Adaptive Catalyst"), key("Esh's Catalyst"));
        assert_ne!(key("Refined Adaptive Catalyst"), key("Adaptive Catalyst"));

        // Delirium (Liquid Emotions): Ancient vs non-Ancient.
        assert_eq!(key("Ancient Diluted Liquid Ire"), key("Ancient Liquid Paranoia"));
        assert_eq!(
            key("Ancient Potent Liquid Guilt"),
            key("Ancient Concentrated Liquid Fear")
        );
        assert_eq!(key("Diluted Liquid Ire"), key("Liquid Paranoia"));
        assert_eq!(key("Potent Liquid Guilt"), key("Concentrated Liquid Fear"));
        assert_ne!(key("Ancient Liquid Paranoia"), key("Liquid Paranoia"));

        // Runes: 8 disjoint families; boss-named runes return None.
        let rune_samples = [
            ("Lesser Iron Rune", "Lesser Desert Rune"),
            ("Iron Rune", "Desert Rune"),
            ("Greater Iron Rune", "Greater Desert Rune"),
            ("Perfect Iron Rune", "Perfect Desert Rune"),
            ("Ancient Rune of Alacrity", "Ancient Rune of Leadership"),
            ("Warding Rune of Alacrity", "Warding Rune of Leadership"),
            ("Greater Rune of Alacrity", "Greater Rune of Nobility"),
            ("Rune of Alacrity", "Rune of Leadership"),
        ];
        for (i, (a, b)) in rune_samples.iter().enumerate() {
            assert!(key(a).is_some(), "{a} should have a set key");
            assert_eq!(key(a), key(b), "{a} and {b} should share a set key");
            for (j, (other, _)) in rune_samples.iter().enumerate() {
                if i != j {
                    assert_ne!(key(a), key(other), "{a} and {other} must not collide");
                }
            }
        }
        assert_eq!(key("Farrul's Rune of the Hunt"), None);

        // Uncut Gems: Skill, Spirit, Support.
        assert_eq!(key("Uncut Skill Gem"), key("Uncut Skill Gem (Level 20)"));
        assert_eq!(key("Uncut Spirit Gem"), key("Uncut Spirit Gem (Level 19)"));
        assert_eq!(key("Uncut Support Gem"), key("Uncut Support Gem (Level 5)"));
        assert_ne!(key("Uncut Skill Gem (Level 20)"), key("Uncut Spirit Gem (Level 20)"));
        assert_ne!(key("Uncut Spirit Gem (Level 20)"), key("Uncut Support Gem (Level 5)"));

        // Idols: "Idol of " vs "... Idol".
        assert_eq!(key("Idol of Alira"), key("Idol of Estazunti"));
        assert_eq!(key("Bat Idol"), key("Bear Idol"));
        assert_ne!(key("Idol of Alira"), key("Bat Idol"));

        // Non-ITEM namespace is never grouped by set_key.
        assert_eq!(set_key(Game::Poe2, "UNIQUE", "Iron Rune"), None);
    }

    #[test]
    fn poe1_set_key_regression() {
        let key = |name| set_key(Game::Poe1, "ITEM", name);
        assert_eq!(key("Deafening Essence of Greed"), key("Essence of Delirium"));
        assert_ne!(key("Screaming Essence of Greed"), key("Essence of Delirium"));
        assert_eq!(key("Fine Delirium Orb"), key("Skittering Delirium Orb"));
        assert_eq!(key("Turbulent Catalyst"), key("Refined Turbulent Catalyst"));
        assert_eq!(key("Chaos Orb"), None);
    }

    #[test]
    fn poe2_price_groups_no_poe1_leakage_and_same_set_tiers() {
        let currency = exchange_json(100.0, 50.0, &[("Exalted Orb", 0.01)]);
        let essences = exchange_json(
            100.0,
            50.0,
            &[
                ("Lesser Essence of the Body", 0.02),
                ("Essence of the Body", 0.1),
                ("Essence of Delirium", 0.8),
                ("Greater Essence of the Body", 0.5),
            ],
        );
        // 12 uniques so SMALL_CATEGORY fallback doesn't mask a related-group check.
        let uniques = stash_json(&[
            ("Headhunter", "Leather Belt", 50.0),
            ("Unique 2", "Leather Belt", 1.0),
            ("Unique 3", "Leather Belt", 1.0),
            ("Unique 4", "Leather Belt", 1.0),
            ("Unique 5", "Leather Belt", 1.0),
            ("Unique 6", "Leather Belt", 1.0),
            ("Unique 7", "Leather Belt", 1.0),
            ("Unique 8", "Leather Belt", 1.0),
            ("Unique 9", "Leather Belt", 1.0),
            ("Unique 10", "Leather Belt", 1.0),
            ("Unique 11", "Leather Belt", 1.0),
            ("Unique 12", "Leather Belt", 1.0),
        ]);
        let db = poe2_db(None, &[(0, currency), (2, essences), (17, uniques)]);

        // Headhunter exists in PoE 1 item_drop.json but must not leak into PoE 2.
        let hh_id = DetailsId {
            ns: "UNIQUE".into(),
            name: "Headhunter".into(),
            variant: Some("Leather Belt".into()),
        };
        let hh_found = db.find("UNIQUE", "Headhunter", Some("Leather Belt")).unwrap();
        assert!(price_groups(&db, &hh_id, &hh_found, db.divine_rate()).is_none());

        // Essence of the Body groups with Essence of Delirium, excluding Lesser/Greater.
        let ess_id = DetailsId {
            ns: "ITEM".into(),
            name: "Essence of the Body".into(),
            variant: None,
        };
        let ess_found = db.find("ITEM", "Essence of the Body", None).unwrap();
        let groups = price_groups(&db, &ess_id, &ess_found, db.divine_rate()).unwrap();
        assert_eq!(groups.len(), 1);
        let names: Vec<_> = groups[0].rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["Essence of Delirium", "Essence of the Body"]);
        assert!(groups[0].rows[1].current);
    }

    #[test]
    fn poe2_price_groups_section_fallbacks_for_curated_categories() {
        let make_many = |prefix: &str| {
            let items: Vec<(String, f64)> = (1..=12)
                .map(|i| (format!("{prefix} {i}"), f64::from(i) * 0.1))
                .collect();
            let refs: Vec<(&str, f64)> = items.iter().map(|(n, v)| (n.as_str(), *v)).collect();
            exchange_json(100.0, 50.0, &refs)
        };
        let db = poe2_db(
            None,
            &[
                (0, make_many("Orb")),
                (4, make_many("Soul Core")),
                (5, make_many("Omen")),
                (11, make_many("Preserved Bone")),
            ],
        );

        // Curated PoE 2 sections (> SMALL_CATEGORY) still show the full section.
        for name in ["Soul Core 1", "Omen 1", "Preserved Bone 1"] {
            let id = DetailsId {
                ns: "ITEM".into(),
                name: name.into(),
                variant: None,
            };
            let found = db.find("ITEM", name, None).unwrap();
            let groups = price_groups(&db, &id, &found, db.divine_rate()).unwrap();
            assert_eq!(groups[0].rows.len(), 12, "{name} should dump full section");
        }

        // Large non-curated section (Currency with 12+ items) does not dump the full section.
        let orb_id = DetailsId {
            ns: "ITEM".into(),
            name: "Orb 1".into(),
            variant: None,
        };
        let orb_found = db.find("ITEM", "Orb 1", None).unwrap();
        assert!(price_groups(&db, &orb_id, &orb_found, db.divine_rate()).is_none());
    }

    #[test]
    fn poe2_price_groups_uses_poe2_related_groups() {
        let fragments = exchange_json(
            100.0,
            50.0,
            &[
                ("Ancient Crisis Fragment", 1.5),
                ("Faded Crisis Fragment", 2.0),
                ("Weathered Crisis Fragment", 0.5),
            ],
        );
        let armours = stash_json(&[("Morior Invictus", "Grand Regalia", 12.0)]);
        let db = poe2_db(None, &[(1, fragments), (16, armours)]);

        let id = DetailsId {
            ns: "ITEM".into(),
            name: "Ancient Crisis Fragment".into(),
            variant: None,
        };
        let found = db.find("ITEM", "Ancient Crisis Fragment", None).unwrap();
        let groups = price_groups(&db, &id, &found, db.divine_rate()).unwrap();

        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].heading, Some("Related"));
        let related_names: Vec<_> = groups[0].rows.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(
            related_names,
            [
                "Faded Crisis Fragment",
                "Ancient Crisis Fragment",
                "Weathered Crisis Fragment"
            ]
        );
        assert!(groups[0].rows[1].current);

        assert_eq!(groups[1].heading, Some("Drops / used for"));
        assert_eq!(groups[1].rows[0].name, "Morior Invictus");
        assert_eq!(groups[1].rows[0].amount.as_deref(), Some("12"));
        assert_eq!(groups[1].rows[0].unit, Some("div"));
    }

    #[test]
    fn poe2_overlay_prices_tablets_by_rarity() {
        let data = GameData::load_for(
            Game::Poe2,
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            None,
        )
        .unwrap();
        let currency = exchange_json(200.0, 20.0, &[("Exalted Orb", 0.005)]);
        let tablets = br#"{
          "lines": [
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Normal", "detailsId": "overseer-tablet-overseer-tablet-normal", "primaryValue": 2.9},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Magic", "detailsId": "overseer-tablet-overseer-tablet-magic", "primaryValue": 0.08},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Rare", "detailsId": "overseer-tablet-overseer-tablet-rare", "primaryValue": 0.03}
          ]
        }"#
        .to_vec();
        let db = poe2_db(None, &[(0, currency), (23, tablets)]);

        let check = |text: &str| {
            let item = parse_clipboard(&data, text).unwrap();
            ninja_price(&item, &db)
        };

        let normal = check("Item Class: Tablet\nRarity: Normal\nOverseer Tablet\n--------\nItem Level: 80\n");
        assert_eq!(normal.amount.as_deref(), Some("2\u{200A}.\u{200A}9"));
        assert_eq!(normal.unit, Some("div"));
        assert!(normal
            .url
            .as_deref()
            .unwrap()
            .ends_with("/precursor-tablets/overseer-tablet-overseer-tablet-normal"));

        let magic = check("Item Class: Tablet\nRarity: Magic\nOverseer Tablet\n--------\nItem Level: 80\n");
        assert_eq!(magic.amount.as_deref(), Some("16"));
        assert_eq!(magic.unit, Some("ex"));
        assert!(magic
            .url
            .as_deref()
            .unwrap()
            .ends_with("/precursor-tablets/overseer-tablet-overseer-tablet-magic"));

        let rare =
            check("Item Class: Tablet\nRarity: Rare\nBlighted Sigil\nOverseer Tablet\n--------\nItem Level: 80\n");
        assert_eq!(rare.amount.as_deref(), Some("6"));
        assert_eq!(rare.unit, Some("ex"));
        assert!(rare
            .url
            .as_deref()
            .unwrap()
            .ends_with("/precursor-tablets/overseer-tablet-overseer-tablet-rare"));
    }
}
