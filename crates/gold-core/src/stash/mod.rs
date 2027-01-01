//! `PoE` 2 stash valuation via public/merchant trade2 listings + poe.ninja pricing.
pub mod query;
pub mod sync;

use crate::price_check::ninja::{display_rounding, NinjaDb};
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

const STATE_VERSION: u32 = 1;

/// One item listing fetched from `/api/trade2/fetch`.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct StashItem {
    pub id: String,
    pub name: String,
    pub base_type: String,
    pub type_line: String,
    pub frame_type: u32,
    pub stack_size: u64,
    pub ilvl: u32,
    pub corrupted: bool,
    pub tab: String,
    pub merchant: bool,
    pub indexed: String,
}

impl StashItem {
    /// Human-readable item name (unique name when present, otherwise base type / type line).
    #[must_use]
    pub fn display_name(&self) -> &str {
        if !self.name.is_empty() {
            &self.name
        } else if !self.base_type.is_empty() {
            &self.base_type
        } else {
            &self.type_line
        }
    }
}

/// One historical valuation point saved after a completed sync.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StashSnapshot {
    pub timestamp: i64,
    pub total_core: f64,
    pub divine_rate: Option<f64>,
    pub item_count: usize,
    pub priced_count: usize,
    pub tab_count: usize,
}

/// Persisted stash cache and snapshot history for one `(league, account)`.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StashState {
    pub version: u32,
    pub league: String,
    pub account: String,
    pub last_sync: Option<i64>,
    pub incomplete: bool,
    pub items: HashMap<String, StashItem>,
    pub snapshots: Vec<StashSnapshot>,
}

impl StashState {
    #[must_use]
    pub fn new(league: impl Into<String>, account: impl Into<String>) -> Self {
        Self {
            version: STATE_VERSION,
            league: league.into(),
            account: account.into(),
            last_sync: None,
            incomplete: false,
            items: HashMap::new(),
            snapshots: Vec::new(),
        }
    }

    /// Loads cached state from `path`, or returns a fresh empty state when missing or incompatible.
    #[must_use]
    pub fn load_or_new(path: &Path, league: &str, account: &str) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else {
            return Self::new(league, account);
        };
        serde_json::from_str::<Self>(&text)
            .ok()
            .filter(|s| s.version == STATE_VERSION && s.league == league && s.account == account)
            .unwrap_or_else(|| Self::new(league, account))
    }

    /// Writes state atomically via a unique sibling temp file.
    pub fn save(&self, path: &Path) -> Result<()> {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_TMP: AtomicU64 = AtomicU64::new(0);

        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let stem = path.file_name().and_then(|n| n.to_str()).unwrap_or("stash");
        let n = NEXT_TMP.fetch_add(1, Ordering::Relaxed);
        let tmp = path.with_file_name(format!(".{stem}.tmp.{}.{n}", std::process::id()));
        let bytes = serde_json::to_vec_pretty(self)?;
        std::fs::write(&tmp, bytes)?;
        if let Err(e) = std::fs::rename(&tmp, path) {
            drop(std::fs::remove_file(&tmp));
            return Err(e.into());
        }
        Ok(())
    }

    /// Records a new snapshot in the full league history.
    pub fn record_snapshot(&mut self, summary: &StashSummary, timestamp: i64) {
        self.snapshots.push(StashSnapshot {
            timestamp,
            total_core: summary.total_core,
            divine_rate: summary.divine_rate,
            item_count: summary.item_count,
            priced_count: summary.priced_count,
            tab_count: summary.tab_count,
        });
    }
}

/// Parses one entry from `/api/trade2/fetch` `result` into a `StashItem`.
#[must_use]
pub fn parse_fetched_listing(raw: &Value) -> Option<StashItem> {
    let id = raw.get("id")?.as_str()?.to_string();
    let item = raw.get("item")?;
    let listing = raw.get("listing")?;

    let name = item.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let base_type = item.get("baseType").and_then(Value::as_str).unwrap_or("").to_string();
    let type_line = item.get("typeLine").and_then(Value::as_str).unwrap_or("").to_string();
    let frame_type = item.get("frameType").and_then(Value::as_u64).unwrap_or(0) as u32;
    let stack_size = item
        .get("stackSize")
        .and_then(Value::as_u64)
        .filter(|&n| n > 0)
        .unwrap_or(1);
    let ilvl = item.get("ilvl").and_then(Value::as_u64).unwrap_or(0) as u32;
    let corrupted = item.get("corrupted").and_then(Value::as_bool).unwrap_or(false);
    let tab = listing
        .get("stash")
        .and_then(|s| s.get("name"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("Unknown")
        .to_string();
    let merchant = listing.get("fee").is_some_and(|v| !v.is_null());
    let indexed = listing.get("indexed").and_then(Value::as_str).unwrap_or("").to_string();

    Some(StashItem {
        id,
        name,
        base_type,
        type_line,
        frame_type,
        stack_size,
        ilvl,
        corrupted,
        tab,
        merchant,
        indexed,
    })
}

/// Breakdown row for one stash tab or one item category.
#[derive(Clone, Debug, Serialize)]
pub struct GroupTotal {
    pub name: String,
    pub total_core: f64,
    pub total_div: Option<f64>,
    pub item_count: usize,
    pub priced_count: usize,
}

/// Aggregated priced item row across all synced tabs.
#[derive(Clone, Debug, Serialize)]
pub struct PricedItemRow {
    pub name: String,
    pub category: String,
    pub tab: String,
    pub quantity: u64,
    pub unit_core: f64,
    pub total_core: f64,
    pub total_div: Option<f64>,
}

/// Change since the previous snapshot.
#[derive(Clone, Debug, Serialize)]
pub struct DeltaSummary {
    pub delta_core: f64,
    pub delta_div: Option<f64>,
    pub elapsed_secs: i64,
    pub per_hour_core: Option<f64>,
    pub per_hour_div: Option<f64>,
}

/// Complete valuation summary computed from `StashState` + `NinjaDb`.
#[derive(Clone, Debug, Serialize)]
pub struct StashSummary {
    pub total_core: f64,
    pub total_div: Option<f64>,
    pub divine_rate: Option<f64>,
    pub core_unit: &'static str,
    pub item_count: usize,
    pub priced_count: usize,
    pub tab_count: usize,
    pub tabs: Vec<GroupTotal>,
    pub categories: Vec<GroupTotal>,
    pub items: Vec<PricedItemRow>,
    pub delta: Option<DeltaSummary>,
}

/// Valuation result for one stash item.
#[derive(Clone, Debug)]
pub struct ItemValuation {
    pub unit_core: Option<f64>,
    pub category: &'static str,
    /// Overrides `StashItem::display_name` when poe.ninja keys the item by rarity.
    pub label: Option<String>,
}

impl ItemValuation {
    /// Display name for aggregated rows.
    #[must_use]
    pub fn row_name<'a>(&'a self, item: &'a StashItem) -> &'a str {
        self.label.as_deref().unwrap_or_else(|| item.display_name())
    }
}

/// Looks up one item's unit price (in `ninja.core_unit()`) and display category.
#[must_use]
pub fn price_item(item: &StashItem, ninja: &NinjaDb) -> ItemValuation {
    // Unique (frameType 3) or Foil Unique (frameType 9)
    if matches!(item.frame_type, 3 | 9) && !item.name.is_empty() {
        let found = ninja
            .find("UNIQUE", &item.name, Some(&item.base_type))
            .or_else(|| ninja.find("UNIQUE", &item.name, None));
        return ItemValuation {
            unit_core: found.map(|p| p.info.chaos),
            category: "Uniques",
            label: None,
        };
    }

    // Skill / Support Gems (frameType 4)
    if item.frame_type == 4 {
        let found = ninja
            .find("GEM", &item.base_type, None)
            .or_else(|| ninja.find("ITEM", &item.base_type, None))
            .or_else(|| ninja.find("GEM", &item.type_line, None));
        return ItemValuation {
            unit_core: found.map(|p| p.info.chaos),
            category: "Gems",
            label: None,
        };
    }

    // Currency, fragments, runes, soul cores, omens, essences, tablets, uncut gems, etc.
    let rarity_variant = match item.frame_type {
        0 => Some("Normal"),
        1 => Some("Magic"),
        2 => Some("Rare"),
        _ => None,
    };
    for candidate in [item.base_type.as_str(), item.type_line.as_str()] {
        if candidate.is_empty() {
            continue;
        }
        if let Some(variant) = rarity_variant {
            if let Some(price) = ninja.find("ITEM", candidate, Some(variant)) {
                let section = ninja.section_url("ITEM", candidate, Some(variant));
                return ItemValuation {
                    unit_core: Some(price.info.chaos),
                    category: section_category(section),
                    label: Some(format!("{candidate} ({variant})")),
                };
            }
        }
        if let Some(price) = ninja.find("ITEM", candidate, None) {
            let section = ninja.section_url("ITEM", candidate, None);
            return ItemValuation {
                unit_core: Some(price.info.chaos),
                category: section_category(section),
                label: None,
            };
        }
    }

    // Unpriced non-unique items
    let category = match item.frame_type {
        5 => "Currency",
        6 => "Cards",
        _ if item.base_type.contains("Waystone") => "Waystones",
        _ if item.base_type.contains("Tablet") => "Tablets",
        0..=2 => "Gear",
        _ => "Other",
    };
    ItemValuation {
        unit_core: None,
        category,
        label: None,
    }
}

fn section_category(section: Option<&str>) -> &'static str {
    match section {
        Some("currency" | "verisium" | "forgemarks-and-bloodmarks") => "Currency",
        Some("fragments") => "Fragments",
        Some("essences") => "Essences",
        Some("runes" | "soul-cores") => "Runes & Cores",
        Some("omens") => "Omens",
        Some("liquid-emotions") => "Delirium",
        Some("catalysts") => "Catalysts",
        Some("expedition") => "Expedition",
        Some("uncut-gems" | "lineage-support-gems") => "Gems",
        Some("abyssal-bones") => "Abyss",
        Some("idols") => "Idols",
        Some("precursor-tablets") => "Tablets",
        _ => "Other",
    }
}

struct ItemAgg {
    quantity: u64,
    unit_core: f64,
    total_core: f64,
    tabs: BTreeMap<String, u64>,
}

fn sorted_groups<K: Into<String>>(map: BTreeMap<K, (f64, usize, usize)>, divine_rate: Option<f64>) -> Vec<GroupTotal> {
    let mut out: Vec<GroupTotal> = map
        .into_iter()
        .map(|(name, (core, item_count, priced))| GroupTotal {
            name: name.into(),
            total_core: core,
            total_div: divine_rate.map(|r| core / r),
            item_count,
            priced_count: priced,
        })
        .collect();
    out.sort_by(|a, b| b.total_core.total_cmp(&a.total_core).then_with(|| a.name.cmp(&b.name)));
    out
}

/// Evaluates all cached items against `ninja` and computes breakdowns and snapshot delta.
#[must_use]
pub fn summarize(state: &StashState, ninja: &NinjaDb, now_unix: i64) -> StashSummary {
    let divine_rate = ninja.divine_rate();
    let core_unit = ninja.core_unit();
    let to_div = |core: f64| divine_rate.map(|r| core / r);

    let mut total_core = 0.0;
    let mut priced_count = 0usize;
    let mut by_tab: BTreeMap<String, (f64, usize, usize)> = BTreeMap::new();
    let mut by_cat: BTreeMap<&'static str, (f64, usize, usize)> = BTreeMap::new();
    let mut by_item: HashMap<(String, &'static str), ItemAgg> = HashMap::new();

    for item in state.items.values() {
        let val = price_item(item, ninja);
        let unit = val.unit_core;
        let category = val.category;
        let value = unit.map_or(0.0, |u| u * item.stack_size as f64);
        let is_priced = unit.is_some();

        total_core += value;
        if is_priced {
            priced_count += 1;
        }

        for acc in [
            by_tab.entry(item.tab.clone()).or_insert((0.0, 0, 0)),
            by_cat.entry(category).or_insert((0.0, 0, 0)),
        ] {
            acc.0 += value;
            acc.1 += 1;
            if is_priced {
                acc.2 += 1;
            }
        }

        if let Some(u) = unit {
            let entry = by_item
                .entry((val.row_name(item).to_string(), category))
                .or_insert_with(|| ItemAgg {
                    quantity: 0,
                    unit_core: u,
                    total_core: 0.0,
                    tabs: BTreeMap::new(),
                });
            entry.quantity += item.stack_size;
            entry.total_core += value;
            *entry.tabs.entry(item.tab.clone()).or_insert(0) += item.stack_size;
        }
    }

    let tabs = sorted_groups(by_tab, divine_rate);
    let categories = sorted_groups(by_cat, divine_rate);

    let mut items: Vec<PricedItemRow> = by_item
        .into_iter()
        .map(|((name, category), agg)| {
            let primary_tab = agg
                .tabs
                .iter()
                .max_by_key(|(_, &cnt)| cnt)
                .map_or_else(String::new, |(t, _)| {
                    if agg.tabs.len() > 1 {
                        format!("{t} (+{})", agg.tabs.len() - 1)
                    } else {
                        t.clone()
                    }
                });
            PricedItemRow {
                name,
                category: category.to_string(),
                tab: primary_tab,
                quantity: agg.quantity,
                unit_core: agg.unit_core,
                total_core: agg.total_core,
                total_div: to_div(agg.total_core),
            }
        })
        .collect();
    items.sort_by(|a, b| b.total_core.total_cmp(&a.total_core).then_with(|| a.name.cmp(&b.name)));

    let delta = compute_delta(&state.snapshots, total_core, divine_rate, now_unix);

    StashSummary {
        total_core,
        total_div: to_div(total_core),
        divine_rate,
        core_unit,
        item_count: state.items.len(),
        priced_count,
        tab_count: tabs.len(),
        tabs,
        categories,
        items,
        delta,
    }
}

/// Compares `current_core` against the previous snapshot (skipping one from the exact same sync).
fn compute_delta(
    snapshots: &[StashSnapshot],
    current_core: f64,
    divine_rate: Option<f64>,
    now_unix: i64,
) -> Option<DeltaSummary> {
    let prev = snapshots.iter().rev().find(|s| now_unix - s.timestamp >= 5)?;
    let elapsed_secs = (now_unix - prev.timestamp).max(1);
    let delta_core = current_core - prev.total_core;
    let delta_div = divine_rate.map(|r| delta_core / r);
    let (per_hour_core, per_hour_div) = if (60..=86_400).contains(&elapsed_secs) {
        let rate = delta_core * 3600.0 / elapsed_secs as f64;
        (Some(rate), divine_rate.map(|r| rate / r))
    } else {
        (None, None)
    };
    Some(DeltaSummary {
        delta_core,
        delta_div,
        elapsed_secs,
        per_hour_core,
        per_hour_div,
    })
}

/// Formats a core-currency amount as `12.4 div` (when >= 1 div) or `145 ex` / `145 c`.
#[must_use]
pub fn format_value(core: f64, divine_rate: Option<f64>, core_unit: &str) -> String {
    if let Some(rate) = divine_rate {
        if core.abs() >= rate * 0.95 {
            let div = core / rate;
            return format!("{} div", display_rounding(div, false));
        }
    }
    format!("{} {core_unit}", display_rounding(core, false))
}

/// Formats a signed delta like `+2.1 div` or `-35 ex`.
#[must_use]
pub fn format_signed_value(core: f64, divine_rate: Option<f64>, core_unit: &str) -> String {
    let sign = if core > 0.05 {
        "+"
    } else if core < -0.05 {
        "-"
    } else {
        ""
    };
    format!("{sign}{}", format_value(core.abs(), divine_rate, core_unit))
}

/// Formats a duration in seconds as `12m`, `2h 15m`, `3d`.
#[must_use]
pub fn format_elapsed(secs: i64) -> String {
    let secs = secs.max(0);
    if secs < 60 {
        format!("{secs}s")
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else if secs < 86_400 {
        let h = secs / 3600;
        let m = (secs % 3600) / 60;
        if m == 0 {
            format!("{h}h")
        } else {
            format!("{h}h {m}m")
        }
    } else {
        format!("{}d", secs / 86_400)
    }
}

#[must_use]
pub fn now_unix() -> i64 {
    time::OffsetDateTime::now_utc().unix_timestamp()
}

/// Safe filename slug for `(league, account)` cache files.
#[must_use]
pub fn cache_slug(league: &str, account: &str) -> String {
    let clean = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '_'
                }
            })
            .collect()
    };
    format!("{}__{}.json", clean(league), clean(account))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
mod tests {
    use super::*;

    fn sample_ninja() -> NinjaDb {
        let cx = br#"{
          "core": {"primary": "divine", "rates": {"exalted": 200.0, "chaos": 20.0}},
          "items": [
            {"id": "ex", "name": "Exalted Orb", "detailsId": "exalted-orb"},
            {"id": "ch", "name": "Chaos Orb", "detailsId": "chaos-orb"}
          ],
          "lines": [
            {"id": "ex", "primaryValue": 0.005},
            {"id": "ch", "primaryValue": 0.05}
          ]
        }"#;
        let uniques = br#"{
          "lines": [
            {"name": "Melting Maelstrom", "baseType": "Ultimate Mana Flask", "detailsId": "melting-maelstrom", "primaryValue": 2.5}
          ]
        }"#;
        let tablets = br#"{
          "lines": [
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Normal", "detailsId": "overseer-tablet-overseer-tablet-normal", "primaryValue": 2.9},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Magic", "detailsId": "overseer-tablet-overseer-tablet-magic", "primaryValue": 0.08},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Rare", "detailsId": "overseer-tablet-overseer-tablet-rare", "primaryValue": 0.03}
          ]
        }"#;
        let mut raw: Vec<Option<Vec<u8>>> = vec![None; 24];
        raw[0] = Some(cx.to_vec()); // Currency
        raw[18] = Some(uniques.to_vec()); // UniqueFlasks
        raw[23] = Some(tablets.to_vec()); // PrecursorTablets
        NinjaDb::from_poe2_overviews("Standard", None, &raw).unwrap()
    }

    #[test]
    fn tablets_are_priced_and_grouped_by_rarity() {
        let ninja = sample_ninja();
        let raw_items = [
            serde_json::json!({
                "id": "t1",
                "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Tablets" }, "fee": null },
                "item": { "name": "", "baseType": "Overseer Tablet", "typeLine": "Overseer Tablet", "frameType": 0, "ilvl": 80 }
            }),
            serde_json::json!({
                "id": "t2",
                "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Tablets" }, "fee": null },
                "item": { "name": "", "baseType": "Overseer Tablet", "typeLine": "Bountiful Overseer Tablet of the Shrine", "frameType": 1, "ilvl": 80 }
            }),
            serde_json::json!({
                "id": "t3",
                "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Tablets" }, "fee": null },
                "item": { "name": "Blighted Sigil", "baseType": "Overseer Tablet", "typeLine": "Overseer Tablet", "frameType": 2, "ilvl": 80 }
            }),
            serde_json::json!({
                "id": "t4",
                "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Tablets" }, "fee": null },
                "item": { "name": "Ruin Mark", "baseType": "Overseer Tablet", "typeLine": "Overseer Tablet", "frameType": 2, "ilvl": 80 }
            }),
        ];

        let mut state = StashState::new("Standard", "Exile#1");
        for raw in &raw_items {
            let item = parse_fetched_listing(raw).unwrap();
            state.items.insert(item.id.clone(), item);
        }

        let summary = summarize(&state, &ninja, 4600);
        // 2.9 * 200 (580) + 0.08 * 200 (16) + 2 * 0.03 * 200 (12) = 608 ex
        assert!((summary.total_core - 608.0).abs() < 1e-6);
        assert_eq!(summary.items.len(), 3);
        assert_eq!(summary.items[0].name, "Overseer Tablet (Normal)");
        assert_eq!(summary.items[0].quantity, 1);
        assert!((summary.items[0].unit_core - 580.0).abs() < 1e-6);
        assert_eq!(summary.items[1].name, "Overseer Tablet (Magic)");
        assert_eq!(summary.items[1].quantity, 1);
        assert!((summary.items[1].unit_core - 16.0).abs() < 1e-6);
        assert_eq!(summary.items[2].name, "Overseer Tablet (Rare)");
        assert_eq!(summary.items[2].quantity, 2);
        assert!((summary.items[2].total_core - 12.0).abs() < 1e-6);
    }

    #[test]
    fn parses_fetched_listing_and_summarizes_tabs_categories_and_delta() {
        let ninja = sample_ninja();
        let raw_div = serde_json::json!({
            "id": "id1",
            "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Currency", "x": 0, "y": 0 }, "fee": null },
            "item": { "name": "", "baseType": "Divine Orb", "typeLine": "Divine Orb", "stackSize": 3, "frameType": 5, "ilvl": 0 }
        });
        let raw_ex = serde_json::json!({
            "id": "id2",
            "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Currency", "x": 1, "y": 0 }, "fee": null },
            "item": { "name": "", "baseType": "Exalted Orb", "typeLine": "Exalted Orb", "stackSize": 50, "frameType": 5, "ilvl": 0 }
        });
        let raw_uniq = serde_json::json!({
            "id": "id3",
            "listing": { "indexed": "2027-01-01T00:00:00Z", "stash": { "name": "Dump", "x": 2, "y": 0 }, "fee": 500 },
            "item": { "name": "Melting Maelstrom", "baseType": "Ultimate Mana Flask", "typeLine": "Ultimate Mana Flask", "frameType": 3, "ilvl": 80 }
        });

        let mut state = StashState::new("Standard", "Exile#1");
        state.snapshots.push(StashSnapshot {
            timestamp: 1000,
            total_core: 800.0,
            divine_rate: Some(200.0),
            item_count: 2,
            priced_count: 2,
            tab_count: 1,
        });
        for raw in [&raw_div, &raw_ex, &raw_uniq] {
            let item = parse_fetched_listing(raw).unwrap();
            state.items.insert(item.id.clone(), item);
        }

        let summary = summarize(&state, &ninja, 4600); // 1 hour later
                                                       // 3 div (600) + 50 ex (50) + 2.5 div (500) = 1150 ex
        assert!((summary.total_core - 1150.0).abs() < 1e-6);
        assert_eq!(summary.tab_count, 2);
        assert_eq!(summary.tabs[0].name, "Currency");
        assert!((summary.tabs[0].total_core - 650.0).abs() < 1e-6);
        assert_eq!(summary.tabs[1].name, "Dump");
        assert!((summary.tabs[1].total_core - 500.0).abs() < 1e-6);

        let delta = summary.delta.unwrap();
        assert!((delta.delta_core - 350.0).abs() < 1e-6);
        assert!((delta.per_hour_core.unwrap() - 350.0).abs() < 1e-6);
    }
}
