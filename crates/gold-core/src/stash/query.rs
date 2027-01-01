//! Trade2 search queries for enumerating a player's own public/merchant stash tabs,
//! with adaptive splitting when a bucket hits the API's per-query result cap.
use serde_json::{json, Map, Value};

/// Broad `PoE` 2 item categories covering stashable items on `/api/trade2/search`.
const POE2_CATEGORIES: &[&str] = &[
    "currency",
    "map",
    "gem",
    "jewel",
    "flask",
    "weapon",
    "armour",
    "accessory",
    "sanctum.relic",
    "card",
];

const MAP_SUBCATEGORIES: &[&str] = &[
    "map.tablet",
    "map.waystone",
    "map.fragment",
    "map.barya",
    "map.ultimatum",
    "map.bosskey",
    "map.breachstone",
    "map.logbook",
];

const GEM_SUBCATEGORIES: &[&str] = &["gem.activegem", "gem.supportgem", "gem.metagem"];
const UNCUT_GEM_TERMS: &[&str] = &["Uncut Skill Gem", "Uncut Support Gem", "Uncut Spirit Gem"];

const RARITIES: &[&str] = &["unique", "rare", "magic", "normal"];

const CURRENCY_STACK_BANDS: &[(u32, Option<u32>)] =
    &[(1, Some(1)), (2, Some(5)), (6, Some(20)), (21, Some(100)), (101, None)];

const WAYSTONE_TIER_BANDS: &[(u32, u32)] = &[(1, 8), (9, 12), (13, 14), (15, 15), (16, 20)];
const GEM_LEVEL_BANDS: &[(u32, u32)] = &[(1, 10), (11, 18), (19, 19), (20, 30)];
const ILVL_BANDS: &[(u32, u32)] = &[(1, 64), (65, 78), (79, 81), (82, 100)];

/// One search bucket for `/api/trade2/search/<league>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashQuery {
    pub account: String,
    pub category: Option<&'static str>,
    pub term: Option<&'static str>,
    pub rarity: Option<&'static str>,
    pub ilvl: Option<(u32, u32)>,
    pub stack_size: Option<(u32, Option<u32>)>,
    pub map_tier: Option<(u32, u32)>,
    pub gem_level: Option<(u32, u32)>,
}

impl StashQuery {
    /// Top-level query matching every public/merchant listing for `account`.
    #[must_use]
    pub fn all(account: impl Into<String>) -> Self {
        Self {
            account: account.into(),
            category: None,
            term: None,
            rarity: None,
            ilvl: None,
            stack_size: None,
            map_tier: None,
            gem_level: None,
        }
    }

    /// Short human-readable label for progress reporting.
    #[must_use]
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(c) = self.category {
            parts.push(c.to_string());
        }
        if let Some(t) = self.term {
            parts.push(t.to_string());
        }
        if let Some(r) = self.rarity {
            parts.push(r.to_string());
        }
        if let Some((lo, hi)) = self.ilvl {
            parts.push(format!("ilvl {lo}-{hi}"));
        }
        if let Some((lo, hi)) = self.stack_size {
            match hi {
                Some(h) if h == lo => parts.push(format!("stack {lo}")),
                Some(h) => parts.push(format!("stack {lo}-{h}")),
                None => parts.push(format!("stack {lo}+")),
            }
        }
        if let Some((lo, hi)) = self.map_tier {
            parts.push(format!("T{lo}-{hi}"));
        }
        if let Some((lo, hi)) = self.gem_level {
            parts.push(format!("lvl {lo}-{hi}"));
        }
        if parts.is_empty() {
            "all".into()
        } else {
            parts.join(" ")
        }
    }

    /// JSON request body for `/api/trade2/search/<league>` sorted newest-first.
    #[must_use]
    pub fn to_json(&self) -> Value {
        self.to_json_with_sort(false)
    }

    /// JSON request body for `/api/trade2/search/<league>` sorted oldest-first when `asc` is true.
    #[must_use]
    pub fn to_json_with_sort(&self, asc: bool) -> Value {
        let mut filters = Map::new();

        let mut trade = Map::new();
        trade.insert("account".into(), json!({ "input": self.account }));
        trade.insert("sale_type".into(), json!({ "option": "any" }));
        filters.insert("trade_filters".into(), json!({ "filters": trade }));

        let mut types = Map::new();
        if let Some(cat) = self.category {
            types.insert("category".into(), json!({ "option": cat }));
        }
        if let Some(rarity) = self.rarity {
            types.insert("rarity".into(), json!({ "option": rarity }));
        }
        if let Some((min, max)) = self.ilvl {
            types.insert("ilvl".into(), json!({ "min": min, "max": max }));
        }
        if !types.is_empty() {
            filters.insert("type_filters".into(), json!({ "filters": types }));
        }

        let mut misc = Map::new();
        if let Some((min, max)) = self.stack_size {
            let mut range = Map::new();
            range.insert("min".into(), json!(min));
            if let Some(m) = max {
                range.insert("max".into(), json!(m));
            }
            misc.insert("stack_size".into(), Value::Object(range));
        }
        if let Some((min, max)) = self.gem_level {
            misc.insert("gem_level".into(), json!({ "min": min, "max": max }));
        }
        if !misc.is_empty() {
            filters.insert("misc_filters".into(), json!({ "filters": misc }));
        }

        if let Some((min, max)) = self.map_tier {
            filters.insert(
                "map_filters".into(),
                json!({ "filters": { "map_tier": { "min": min, "max": max } } }),
            );
        }

        let mut query = Map::new();
        query.insert("status".into(), json!({ "option": "any" }));
        if let Some(term) = self.term {
            query.insert("term".into(), json!(term));
        }
        query.insert("filters".into(), Value::Object(filters));

        json!({
            "query": Value::Object(query),
            "sort": { "indexed": if asc { "asc" } else { "desc" } },
        })
    }

    /// Splits a capped bucket into narrower sub-queries, or `None` if it cannot be split further.
    #[must_use]
    pub fn split(&self) -> Option<Vec<Self>> {
        if self.category.is_none() {
            return Some(self.map_each(POE2_CATEGORIES, |q, cat| q.category = Some(cat)));
        }
        match self.category {
            Some("map") => Some(self.map_each(MAP_SUBCATEGORIES, |q, cat| q.category = Some(cat))),
            Some("currency") => match self.stack_size {
                None => Some(self.map_each(CURRENCY_STACK_BANDS, |q, b| q.stack_size = Some(b))),
                Some((lo, Some(hi))) => bisect(lo, hi)
                    .map(|[a, b]| self.map_each(&[(a.0, Some(a.1)), (b.0, Some(b.1))], |q, r| q.stack_size = Some(r))),
                Some((_, None)) => None,
            },
            Some("map.waystone") => match self.map_tier {
                None => Some(self.map_each(WAYSTONE_TIER_BANDS, |q, b| q.map_tier = Some(b))),
                Some((lo, hi)) => bisect(lo, hi).map(|halves| self.map_each(&halves, |q, r| q.map_tier = Some(r))),
            },
            Some("gem") if self.term.is_none() => {
                // `gem` covers both cut gems (which match gem.* subcategories and gem_level)
                // and uncut gems (which do not match gem_level, so split them by base term).
                let mut out = self.map_each(GEM_SUBCATEGORIES, |q, cat| q.category = Some(cat));
                out.extend(self.map_each(UNCUT_GEM_TERMS, |q, t| q.term = Some(t)));
                Some(out)
            }
            Some("gem.activegem" | "gem.supportgem" | "gem.metagem") => match self.gem_level {
                None => Some(self.map_each(GEM_LEVEL_BANDS, |q, b| q.gem_level = Some(b))),
                Some((lo, hi)) => bisect(lo, hi).map(|halves| self.map_each(&halves, |q, r| q.gem_level = Some(r))),
            },
            Some("weapon" | "armour" | "accessory" | "jewel" | "flask" | "map.tablet") => {
                if self.rarity.is_none() {
                    Some(self.map_each(RARITIES, |q, r| q.rarity = Some(r)))
                } else if self.ilvl.is_none() {
                    Some(self.map_each(ILVL_BANDS, |q, b| q.ilvl = Some(b)))
                } else if let Some((lo, hi)) = self.ilvl {
                    bisect(lo, hi).map(|halves| self.map_each(&halves, |q, r| q.ilvl = Some(r)))
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn map_each<T: Copy>(&self, items: &[T], mut apply: impl FnMut(&mut Self, T)) -> Vec<Self> {
        items
            .iter()
            .map(|&item| {
                let mut q = self.clone();
                apply(&mut q, item);
                q
            })
            .collect()
    }
}

const fn bisect(lo: u32, hi: u32) -> Option<[(u32, u32); 2]> {
    if hi <= lo {
        return None;
    }
    let mid = lo + (hi - lo) / 2;
    Some([(lo, mid), (mid + 1, hi)])
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn top_level_query_json_sets_account_and_any_sale_type() {
        let q = StashQuery::all("Exile#1234");
        let v = q.to_json();
        assert_eq!(v["query"]["status"]["option"], "any");
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["account"]["input"],
            "Exile#1234"
        );
        assert_eq!(
            v["query"]["filters"]["trade_filters"]["filters"]["sale_type"]["option"],
            "any"
        );
        assert_eq!(v["sort"]["indexed"], "desc");
        assert!(v["query"]["filters"].get("type_filters").is_none());
    }

    #[test]
    fn splits_progressively_until_leaf() {
        let top = StashQuery::all("Exile#1234");
        let cats = top.split().unwrap();
        assert_eq!(cats.len(), POE2_CATEGORIES.len());

        let currency = cats.iter().find(|q| q.category == Some("currency")).unwrap();
        let stacks = currency.split().unwrap();
        assert_eq!(stacks.len(), CURRENCY_STACK_BANDS.len());
        assert_eq!(stacks[0].stack_size, Some((1, Some(1))));
        assert!(stacks[0].split().is_none());
        let bisected = stacks[1].split().unwrap();
        assert_eq!(bisected[0].stack_size, Some((2, Some(3))));
        assert_eq!(bisected[1].stack_size, Some((4, Some(5))));

        let maps = cats.iter().find(|q| q.category == Some("map")).unwrap();
        let map_subs = maps.split().unwrap();
        assert_eq!(map_subs.len(), MAP_SUBCATEGORIES.len());
        let tablet = map_subs.iter().find(|q| q.category == Some("map.tablet")).unwrap();
        assert_eq!(tablet.split().unwrap().len(), 4);

        let gem = cats.iter().find(|q| q.category == Some("gem")).unwrap();
        let gem_subs = gem.split().unwrap();
        assert_eq!(gem_subs.len(), GEM_SUBCATEGORIES.len() + UNCUT_GEM_TERMS.len());
        let uncut = gem_subs.iter().find(|q| q.term == Some("Uncut Skill Gem")).unwrap();
        assert_eq!(uncut.to_json_with_sort(true)["query"]["term"], "Uncut Skill Gem");
        assert_eq!(uncut.to_json_with_sort(true)["sort"]["indexed"], "asc");
        assert!(uncut.split().is_none());
        let active = gem_subs.iter().find(|q| q.category == Some("gem.activegem")).unwrap();
        assert_eq!(active.split().unwrap().len(), GEM_LEVEL_BANDS.len());

        let weapon = cats.iter().find(|q| q.category == Some("weapon")).unwrap();
        let by_rarity = weapon.split().unwrap();
        assert_eq!(by_rarity.len(), 4);
        let by_ilvl = by_rarity[0].split().unwrap();
        assert_eq!(by_ilvl.len(), 4);
        let half = by_ilvl[0].split().unwrap();
        assert_eq!(half[0].ilvl, Some((1, 32)));
        assert_eq!(half[1].ilvl, Some((33, 64)));
    }
}
