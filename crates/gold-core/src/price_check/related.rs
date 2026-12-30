//! Related-item groups: what an item is sold alongside, and what it drops or is used for.
//!
//! `item_drop.json` is Awakened `PoE` Trade's `data/item-drop.json` (MIT, SnosMe/awakened-poe-trade).
//! Entries read `NS::name` or `NS::name // variant`, the same ids `get_details_id` produces.
use crate::Game;
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Deserialize)]
pub struct Group {
    /// The related set; the checked item is one of these.
    pub query: Vec<String>,
    /// What it drops, or is used for.
    pub items: Vec<String>,
}

/// One entry id split into its parts.
#[derive(Debug, PartialEq, Eq)]
pub struct Key<'a> {
    pub ns: &'a str,
    pub name: &'a str,
    pub variant: Option<&'a str>,
}

#[must_use]
pub fn parse_key(id: &str) -> Option<Key<'_>> {
    let (ns, rest) = id.split_once("::")?;
    let (name, variant) = match rest.split_once(" // ") {
        Some((n, v)) => (n, Some(v)),
        None => (rest, None),
    };
    Some(Key { ns, name, variant })
}

fn groups(game: Game) -> &'static [Group] {
    match game {
        Game::Poe1 => {
            static POE1_GROUPS: OnceLock<Vec<Group>> = OnceLock::new();
            POE1_GROUPS
                .get_or_init(|| serde_json::from_str(include_str!("item_drop.json")).expect("item_drop.json is valid"))
        }
        Game::Poe2 => {
            static POE2_GROUPS: OnceLock<Vec<Group>> = OnceLock::new();
            POE2_GROUPS.get_or_init(|| {
                serde_json::from_str(include_str!("item_drop_poe2.json")).expect("item_drop_poe2.json is valid")
            })
        }
    }
}

/// The first `PoE` 1 group whose related set contains this item.
#[must_use]
pub fn find_group(ns: &str, name: &str, variant: Option<&str>) -> Option<&'static Group> {
    find_group_for(Game::Poe1, ns, name, variant)
}

/// The first group for `game` whose related set contains this item.
#[must_use]
pub fn find_group_for(game: Game, ns: &str, name: &str, variant: Option<&str>) -> Option<&'static Group> {
    let id = variant
        .filter(|v| !v.is_empty())
        .map_or_else(|| format!("{ns}::{name}"), |v| format!("{ns}::{name} // {v}"));
    groups(game).iter().find(|g| g.query.contains(&id))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn every_entry_parses_and_groups_are_found_by_id() {
        for g in groups(Game::Poe1) {
            for id in g.query.iter().chain(&g.items) {
                assert!(parse_key(id).is_some(), "{id}");
            }
        }
        let g = find_group("ITEM", "Deafening Essence of Greed", None).unwrap();
        assert_eq!(g.query.len(), 3);
        assert!(find_group("ITEM", "Vaal Temple Map", Some("T0, Atlas")).is_some());
        assert_eq!(
            parse_key("UNIQUE::Headhunter // Leather Belt"),
            Some(Key {
                ns: "UNIQUE",
                name: "Headhunter",
                variant: Some("Leather Belt")
            })
        );
    }

    #[test]
    fn poe2_groups_validate_against_items_ndjson_and_isolate_from_poe1() {
        use crate::data::GameData;
        use std::path::Path;

        let data = GameData::load_for(
            Game::Poe2,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
            None,
        )
        .unwrap();

        for g in groups(Game::Poe2) {
            for id in g.query.iter().chain(&g.items) {
                let key = parse_key(id);
                assert!(key.is_some(), "invalid key: {id}");
                let key = key.unwrap();
                assert!(
                    data.items.by_ref(key.ns, key.name).is_some(),
                    "PoE 2 related item missing from items.ndjson: {id}"
                );
                if key.ns == "UNIQUE" {
                    assert!(key.variant.is_some(), "unique missing base: {id}");
                    let base = key.variant.unwrap();
                    let variants = data.items.by_translated("UNIQUE", key.name).unwrap();
                    assert!(
                        variants
                            .iter()
                            .any(|u| u.unique.as_ref().is_some_and(|u| u.base == base)),
                        "PoE 2 unique base mismatch in items.ndjson: {id}"
                    );
                }
            }
        }

        let crisis = find_group_for(Game::Poe2, "ITEM", "Ancient Crisis Fragment", None).unwrap();
        assert_eq!(crisis.query.len(), 3);
        assert!(crisis
            .items
            .iter()
            .any(|i| i == "UNIQUE::Sacred Flame // Shrine Sceptre"));

        // PoE 1 groups must not leak into PoE 2 lookups.
        assert!(find_group_for(Game::Poe2, "ITEM", "Deafening Essence of Greed", None).is_none());
        assert!(find_group_for(Game::Poe2, "ITEM", "Sacrifice at Dawn", None).is_none());
    }
}
