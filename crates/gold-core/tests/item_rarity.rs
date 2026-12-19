//! Path of Exile renamed `#% increased Rarity of Items found` (`stat_3917489142`) to `+#% to Item Rarity`.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
use gold_core::data::GameData;
use gold_core::parser::parse_clipboard;
use gold_core::price_check::filters::stat_filters::init_ui_mod_filters;
use gold_core::price_check::filters::FilterTag;
use std::path::Path;

const AURSEIZE: &str = "Item Class: Gloves
Rarity: Unique
Aurseize
Steelscale Gauntlets
--------
Armour: 99 (augmented)
Evasion Rating: 99 (augmented)
--------
Requirements:
Level: 72
Str: 98 (unmet)
Dex: 159
Int: 96
--------
Sockets: W-R-W-G 
--------
Item Level: 85
--------
{ Corruption Implicit Modifier \u{2014} Gem }
+2 to Level of Socketed AoE Gems
{ Corruption Implicit Modifier \u{2014} Defences, Energy Shield }
5(4-6)% increased maximum Energy Shield
--------
{ Unique Modifier \u{2014} Defences, Armour, Evasion }
41(40-60)% increased Armour and Evasion
{ Unique Modifier \u{2014} Elemental, Resistance }
+15% to all Elemental Resistances
{ Unique Modifier \u{2014} Drop }
+49(40-50)% to Item Rarity
{ Unique Modifier \u{2014} Speed }
5% reduced Movement Speed
--------
Wealth is not to be borne lightly.
--------
Twice Corrupted
";

const NEGATIVE_RARITY: &str = "Item Class: Rings
Rarity: Unique
Ventor's Gamble
Gold Ring
--------
Requirements:
Level: 65
--------
Item Level: 85
--------
{ Implicit Modifier \u{2014} Drop }
+10(6-15)% to Item Rarity
--------
{ Unique Modifier \u{2014} Drop }
-18(-20--10)% to Item Rarity
";

const BLUNDERBORE: &str = "Item Class: Body Armours
Rarity: Unique
Blunderbore
Vestigial Astral Plate
--------
Quality: +20% (augmented)
Armour: 2018 (augmented)
--------
Requirements:
Level: 76
Str: 763 (augmented) (unmet)
Dex: 98
Int: 120
--------
Sockets: B-R-W-B-B-W 
--------
Item Level: 85
--------
{ Vestigial Implicit Modifier \u{2014} Drop }
+50% to Item Rarity
--------
{ Unique Modifier }
+583(500-700) Strength Requirement
{ Unique Modifier \u{2014} Defences, Armour }
117(80-120)% increased Armour
{ Unique Modifier }
74(50-75)% increased Effect of Shrine Buffs on you
{ Unique Modifier }
You have Lesser Brutal Shrine Buff \u{2014} Unscalable Value
{ Unique Modifier }
You have Lesser Massive Shrine Buff \u{2014} Unscalable Value
--------
The giant cares not for the ants.
";

fn load_data() -> GameData {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    GameData::load(&root.join("../../assets")).unwrap()
}

#[test]
fn aurseize_item_rarity_mod_is_parsed_and_filtered() {
    let data = load_data();
    let parsed = parse_clipboard(&data, AURSEIZE).unwrap();
    assert!(parsed.unknown_modifiers.is_empty(), "{:?}", parsed.unknown_modifiers);

    let value = serde_json::to_value(&parsed).unwrap();
    let rarity_stat = value["statsByType"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["type"] == "explicit" && s["stat"]["trade"]["ids"]["explicit"][0] == "explicit.stat_3917489142")
        .unwrap();
    let roll = &rarity_stat["sources"][0]["contributes"];
    assert_eq!(roll["value"], 49.0);
    assert_eq!(roll["min"], 40.0);
    assert_eq!(roll["max"], 50.0);

    let filters = init_ui_mod_filters(&data, &parsed, 10.0).unwrap();
    assert!(
        filters
            .iter()
            .any(|f| f.trade_id.iter().any(|id| id == "explicit.stat_3917489142")),
        "missing explicit.stat_3917489142 filter in {filters:?}"
    );
}

#[test]
fn negative_item_rarity_mod_is_parsed() {
    let data = load_data();
    let parsed = parse_clipboard(&data, NEGATIVE_RARITY).unwrap();
    let value = serde_json::to_value(&parsed).unwrap();
    let rarity_stat = value["statsByType"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["type"] == "explicit" && s["stat"]["trade"]["ids"]["explicit"][0] == "explicit.stat_3917489142")
        .unwrap();
    let roll = &rarity_stat["sources"][0]["contributes"];
    assert_eq!(roll["value"], -18.0);
    assert_eq!(roll["min"], -20.0);
    assert_eq!(roll["max"], -10.0);
}

#[test]
fn blunderbore_vestigial_item_rarity_implicit_is_parsed_and_enabled() {
    let data = load_data();
    let parsed = parse_clipboard(&data, BLUNDERBORE).unwrap();
    assert!(parsed.unknown_modifiers.is_empty(), "{:?}", parsed.unknown_modifiers);
    assert!(parsed.looks.is_vestigial);

    let value = serde_json::to_value(&parsed).unwrap();
    let rarity_stat = value["statsByType"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["type"] == "implicit" && s["stat"]["trade"]["ids"]["implicit"][0] == "implicit.stat_3917489142")
        .unwrap();
    assert_eq!(rarity_stat["sources"][0]["contributes"]["value"], 50.0);

    let filters = init_ui_mod_filters(&data, &parsed, 10.0).unwrap();
    let f = filters
        .iter()
        .find(|f| f.trade_id.iter().any(|id| id == "implicit.stat_3917489142"))
        .unwrap();
    assert_eq!(f.tag, FilterTag::VESTIGIAL);
    assert!(f.hidden.is_none(), "{:?}", f.hidden);
    assert!(!f.disabled);
}
