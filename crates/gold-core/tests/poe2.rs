#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "integration tests")]

use gold_core::data::GameData;
use gold_core::leagues::default_league_for;
use gold_core::parser::item::ItemRarity;
use gold_core::parser::meta::{Category, ItemCategory};
use gold_core::parser::parse_clipboard;
use gold_core::price_check::details::get_details_id_for;
use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
use gold_core::price_check::ninja::NinjaDb;
use gold_core::price_check::related::find_group_for;
use gold_core::price_check::trade::request::create_trade_request;
use gold_core::Game;
use std::path::Path;

fn poe2_data() -> GameData {
    GameData::load_for(
        Game::Poe2,
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"),
        None,
    )
    .unwrap()
}

fn opts() -> PresetOptions {
    PresetOptions {
        league: "Conquerors of Wraeclast".into(),
        currency: None,
        collapse_listings: "api",
        activate_stock_filter: false,
    }
}

#[test]
fn poe2_rare_crossbow_uses_equipment_and_type_filters() {
    let data = poe2_data();
    let text = "\
Item Class: Crossbows
Rarity: Rare
Brimstone Bite
Dyad Crossbow
--------
Quality: +20% (augmented)
Physical Damage: 85-160 (augmented)
Fire Damage: 20-40 (augmented)
Critical Hit Chance: 5.00%
Attacks per Second: 1.60
Reload Time: 0.85
--------
Requirements: Level 65, 80 Str, 80 Dex
--------
Sockets: S S
--------
Item Level: 82
--------
{ Prefix Modifier \"Flaring\" (Tier: 1) }
Adds 25 to 45 Physical Damage
{ Suffix Modifier \"of Precision\" (Tier: 2) }
+25 to Dexterity
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Rare));
    assert_eq!(item.category, Some(Category::Known(ItemCategory::Crossbow)));
    assert_eq!(item.quality, Some(20));
    assert_eq!(item.item_level, Some(82));
    assert_eq!(item.weapon.reload, Some(0.85));
    assert_eq!(item.sockets.as_ref().and_then(|s| s.rune), Some(2));
    assert!(item.weapon.elemental.is_some());

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();

    // PoE 2 puts category, quality, and ilvl under type_filters, and weapon/armour stats under equipment_filters.
    assert_eq!(
        req["query"]["filters"]["type_filters"]["filters"]["category"]["option"],
        "weapon.crossbow"
    );
    assert_eq!(req["query"]["filters"]["type_filters"]["filters"]["quality"]["min"], 20);
    assert!(req["query"]["filters"].get("weapon_filters").is_none());
    assert!(req["query"]["filters"].get("armour_filters").is_none());
    assert!(req["query"]["filters"].get("socket_filters").is_none());
}

#[test]
fn poe2_waystone_parses_tier_and_builds_map_request() {
    let data = poe2_data();
    let text = "\
Item Class: Waystones
Rarity: Rare
Blighted Path
Waystone (Tier 15)
--------
Waystone Tier: 15
Revives Available: 2
Item Rarity: +45% (augmented)
Pack Size: +20% (augmented)
Magic Monsters: +30% (augmented)
Rare Monsters: +25% (augmented)
Waystone Drop Chance: +180% (augmented)
--------
Item Level: 81
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.map.tier, Some(15));
    assert_eq!(item.map.revives, Some(2));
    assert_eq!(item.map.item_rarity, Some(45));
    assert_eq!(item.map.pack_size, Some(20));
    assert_eq!(item.map.magic_monsters, Some(30));
    assert_eq!(item.map.rare_monsters, Some(25));
    assert_eq!(item.map.waystone_drop_chance, Some(180));

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["filters"]["map_filters"]["filters"]["map_tier"]["min"], 15);
}

#[test]
fn poe2_unidentified_tiered_and_sanctified_flags_flow_to_request() {
    let data = poe2_data();
    let text = "\
Item Class: Rings
Rarity: Rare
Gold Ring
--------
Item Level: 80
--------
Unidentified (Tier 4)
--------
Sanctified
";
    let item = parse_clipboard(&data, text).unwrap();
    assert!(item.status.is_unidentified);
    assert_eq!(item.status.unidentified_tier, Some(4));
    assert!(item.status.is_sanctified);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["unidentified_tier"]["min"],
        4
    );
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["sanctified"]["option"],
        "true"
    );
}

#[test]
fn poe2_ninja_exchange_and_stash_prices() {
    let data = poe2_data();
    let cx = br#"{
      "core": {"rates": {"exalted": 300.0, "chaos": 15.0}},
      "items": [
        {"id": "exalted", "name": "Exalted Orb", "detailsId": "exalted-orb"},
        {"id": "alch", "name": "Orb of Alchemy", "detailsId": "orb-of-alchemy"}
      ],
      "lines": [
        {"id": "exalted", "primaryValue": 0.0033333333, "sparkline": {"data": [1.0, 2.0]}},
        {"id": "alch", "primaryValue": 0.01, "sparkline": {"data": [0.0, 1.0]}}
      ]
    }"#;
    let stash = br#"{
      "core": {"rates": {"exalted": 300.0, "chaos": 15.0}},
      "lines": [
        {"name": "Temporalis", "baseType": "Silk Robe", "detailsId": "temporalis-silk-robe", "primaryValue": 50.0}
      ]
    }"#;

    let mut raw: Vec<Option<Vec<u8>>> = vec![None; 24];
    raw[0] = Some(cx.to_vec()); // Currency (exchange)
    raw[16] = Some(stash.to_vec()); // UniqueArmours (stash)

    let db = NinjaDb::from_poe2_overviews("Conquerors of Wraeclast", None, &raw).unwrap();
    assert_eq!(db.game(), Game::Poe2);
    assert_eq!(db.core_unit(), "ex");
    assert_eq!(db.divine_rate(), Some(300.0));

    let alch = parse_clipboard(
        &data,
        "Item Class: Stackable Currency\nRarity: Currency\nOrb of Alchemy\n--------\nStack Size: 5/20\n",
    )
    .unwrap();
    let id = get_details_id_for(&alch, Game::Poe2).unwrap();
    let found = db.find(&id.ns, &id.name, id.variant.as_deref()).unwrap();
    assert!((found.info.chaos - 3.0).abs() < 1e-6);
    assert_eq!(
        found.url,
        "https://poe.ninja/poe2/economy/conquerors-of-wraeclast/currency/orb-of-alchemy"
    );
    assert_eq!(
        db.section_url(&id.ns, &id.name, id.variant.as_deref()),
        Some("currency")
    );

    let divine = db.find("ITEM", "Divine Orb", None).unwrap();
    assert_eq!(divine.info.chaos, 300.0);

    let uniq = db.find("UNIQUE", "Temporalis", Some("Silk Robe")).unwrap();
    assert_eq!(uniq.info.chaos, 15000.0);
    assert_eq!(
        uniq.url,
        "https://poe.ninja/poe2/economy/conquerors-of-wraeclast/unique-armours/temporalis-silk-robe"
    );
    assert_eq!(
        db.section_url("UNIQUE", "Temporalis", Some("Silk Robe")),
        Some("unique-armours")
    );

    let group = find_group_for(Game::Poe2, "ITEM", "Breachstone", None).unwrap();
    assert!(group.query.iter().any(|q| q == "ITEM::Breach Splinter"));
    assert!(group
        .items
        .iter()
        .any(|i| i == "UNIQUE::Hand of Wisdom and Action // Spiral Wraps"));
}

#[test]
fn poe2_default_league_picks_challenge_league() {
    let leagues: Vec<String> = ["Conquerors of Wraeclast", "HC Conquerors of Wraeclast", "Standard"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(
        default_league_for(&leagues, Game::Poe2),
        Some("Conquerors of Wraeclast")
    );
    assert_eq!(default_league_for(&["Standard".into()], Game::Poe2), Some("Standard"));
}

#[test]
fn poe2_reverie_unique_parses_and_builds_trade_request() {
    let data = poe2_data();
    let text = "\
Item Class: Body Armours
Rarity: Unique
Reverie
Shaman Mantle
--------
Armour: 267 (augmented)
Energy Shield: 85 (augmented)
--------
Requires: Level 28, 25 (augmented) Str, 25 (augmented) Int
--------
Item Level: 65
--------
Grants Skill: Level 14 Rite of Restoration
--------
{ Unique Modifier — Armour, Energy Shield }
107(100-150)% increased Armour and Energy Shield
{ Unique Modifier — Elemental, Fire, Resistance }
-10% to Fire Resistance
{ Unique Modifier — Chaos, Resistance }
+21(17-23)% to Chaos Resistance
{ Unique Modifier }
Cannot use Life Flasks
Non-Unique Life Flasks apply their Effects constantly
Recovery from Life Flasks cannot be Instant
Recovery from your Life Flasks cannot be applied to anything other than you — Unscalable Value
{ Unique Modifier }
60(70-60)% less Life Flask Recovery
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Unique));
    assert_eq!(item.info.ref_name, "Reverie");
    assert_eq!(item.category, Some(Category::Known(ItemCategory::BodyArmour)));
    assert_eq!(item.base_percentile, None);
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    assert!(presets
        .presets
        .iter()
        .flat_map(|p| &p.stats)
        .all(|s| s.trade_id.first().map(String::as_str) != Some("item.base_percentile")));
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["name"], "Reverie");
    assert_eq!(req["query"]["type"], "Shaman Mantle");
}

#[test]
fn poe2_normal_crafting_base_filters_to_normal_and_falls_back_to_nonunique() {
    let data = poe2_data();
    let text = "\
Item Class: Amulets
Rarity: Normal
Stellar Amulet
--------
Requirements: Level 12
--------
Item Level: 82
--------
+7 to all Attributes (implicit)
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Normal));

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let mut active = presets.presets.into_iter().find(|p| p.id == presets.active).unwrap();
    let rarity = active.filters.rarity.as_ref().unwrap();
    assert_eq!(rarity.value, "normal");
    assert!(!rarity.disabled);

    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(
        req["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
        "normal"
    );

    active.filters.rarity.as_mut().unwrap().disabled = true;
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(
        req["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
        "nonunique"
    );
}

#[test]
fn poe2_rare_with_open_prefix_uses_empty_prefix_pseudo_stat() {
    let data = poe2_data();
    let text = "\
Item Class: Rings
Rarity: Rare
Oblivion Circle
Gold Ring
--------
Requires: Level 56
--------
Item Level: 80
--------
{ Implicit Modifier }
11(6-15)% increased Rarity of Items found
--------
{ Prefix Modifier \"Rotund\" (Tier: 2) — Life }
+111(100-119) to maximum Life
{ Prefix Modifier \"Aqua\" (Tier: 7) — Mana }
+65(65-79) to maximum Mana
{ Suffix Modifier \"of the Arid\" (Tier: 1) — Mana, Physical, Attack }
Leech 6.15(6-6.9)% of Physical Attack Damage as Mana
{ Suffix Modifier \"of Magma\" (Tier: 2) — Elemental, Fire, Resistance }
+37(36-40)% to Fire Resistance
{ Suffix Modifier \"of Bliss\" (Tier: 3) — Mana }
46(40-49)% increased Mana Regeneration Rate
";
    let item = parse_clipboard(&data, text).unwrap();
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();

    let empty_group = req["query"]["stats"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["type"] == "count")
        .unwrap();
    assert_eq!(empty_group["disabled"], true);
    assert_eq!(
        empty_group["filters"][0]["id"],
        "pseudo.pseudo_number_of_empty_prefix_mods"
    );
    assert_eq!(empty_group["filters"][0]["value"]["min"], 1);
    assert!(
        active.stats.iter().all(|s| !s.trade_id.is_empty()),
        "every filter should have a trade id: {:?}",
        active.stats
    );
}

#[test]
fn poe2_rare_ring_skips_missing_pseudo_stats_and_resolves_available_ones() {
    let data = poe2_data();
    let text = "\
Item Class: Rings
Rarity: Rare
Phoenix Gyre
Prismatic Ring
--------
Requires: Level 60
--------
Item Level: 81
--------
{ Implicit Modifier — Elemental, Fire, Cold, Lightning, Resistance }
+10(7-10)% to all Elemental Resistances
--------
{ Prefix Modifier \"Blue\" (Tier: 2) — Mana }
+156(150-164) to maximum Mana
{ Prefix Modifier \"Cremating\" (Tier: 1) — Damage, Elemental, Fire, Attack }
Adds 26(25-29) to 43(37-45) Fire damage to Attacks
{ Prefix Modifier \"Hoarder's\" (Tier: 1) }
19(16-19)% increased Rarity of Items found
{ Suffix Modifier \"of Sortilege\" (Tier: 2) — Caster, Speed }
18(17-18)% increased Cast Speed
{ Suffix Modifier \"of the Leviathan\" (Tier: 2) — Attribute }
+30(28-30) to Strength
{ Suffix Modifier \"of the Jaguar\" (Tier: 2) — Attribute }
+29(28-30) to Dexterity
";
    let item = parse_clipboard(&data, text).unwrap();
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();

    assert!(
        active.stats.iter().all(|s| !s.trade_id.is_empty()),
        "every filter should have a trade id: {:?}",
        active.stats
    );
    let ids: Vec<&str> = active
        .stats
        .iter()
        .flat_map(|s| s.trade_id.iter().map(String::as_str))
        .collect();
    assert!(ids.contains(&"pseudo.pseudo_total_elemental_resistance"));
    assert!(ids.contains(&"pseudo.pseudo_total_mana"));
    assert!(ids.contains(&"pseudo.pseudo_total_strength"));
    assert!(ids.contains(&"pseudo.pseudo_total_dexterity"));
    // Cast Speed has no pseudo stat in PoE 2 and must stay as its explicit filter.
    assert!(ids.contains(&"explicit.stat_2891184298"));

    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    let filters = req["query"]["stats"][0]["filters"].as_array().unwrap();
    assert!(filters
        .iter()
        .any(|f| f["id"] == "pseudo.pseudo_total_elemental_resistance" && f["disabled"] == false));
}

#[test]
fn poe2_prism_of_belief_keeps_both_skill_option_and_level_roll() {
    let data = poe2_data();
    let text = "\
Item Class: Jewels
Rarity: Unique
Prism of Belief
Diamond
--------
Limited to: 1
--------
Item Level: 76
--------
{ Unique Modifier }
+2(1-2) to Level of all Freezing Trap Skills
--------
Entropy can be reversed.
--------
Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.
--------
Corrupted
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Unique));
    assert_eq!(item.info.ref_name, "Prism of Belief");
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let stat = active
        .stats
        .iter()
        .find(|s| s.stat_ref == "# to Level of all # Skills")
        .unwrap();
    assert!(!stat.disabled);
    assert_eq!(stat.option.as_ref().map(|o| o.value), Some(270.0));
    assert_eq!(stat.roll.as_ref().map(|r| (r.value, r.min)), Some((2.0, Some(2.0))));

    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["name"], "Prism of Belief");
    assert_eq!(req["query"]["type"], "Diamond");
    let filters = req["query"]["stats"][0]["filters"].as_array().unwrap();
    assert_eq!(
        filters,
        &[serde_json::json!({
            "id": "explicit.stat_448592698|270",
            "value": { "min": 2 },
            "disabled": false,
        })]
    );
}

#[test]
fn poe2_filter_select_and_with_ref_stat_resolvers() {
    let data = poe2_data();

    // Non-jewel item with a keystone other than Ancestral Bond (strat: filter).
    let eldritch_helm = "\
Item Class: Helmets
Rarity: Unique
Mask of the Stitched Demon
Feathered Tiara
--------
Energy Shield: 50
--------
Item Level: 75
--------
{ Unique Modifier }
Eldritch Battery
";
    let item = parse_clipboard(&data, eldritch_helm).unwrap();
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert!(
        req["query"]["stats"][0]["filters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["id"] == "explicit.stat_2262736444"),
        "{req}"
    );

    // Precursor/Overseer Tablet (TowerAugment category alias + Overseer Tablet ref_name).
    let tablet = "\
Item Class: Tablet
Rarity: Magic
Overseer Tablet
--------
Item Level: 80
--------
{ Prefix Modifier }
10% increased Rarity of Items found in Map
{ Suffix Modifier }
Map contains an additional Shrine
";
    let item = parse_clipboard(&data, tablet).unwrap();
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let ids: Vec<&str> = active
        .stats
        .iter()
        .flat_map(|s| s.trade_id.iter().map(String::as_str))
        .collect();
    // TowerAugment maps to the map-rarity stat, not player rarity.
    assert!(ids.contains(&"explicit.stat_2306002879"), "{ids:?}");
    // Overseer Tablet selects the Overseer-specific Shrine stat.
    assert!(ids.contains(&"explicit.stat_3042527515"), "{ids:?}");

    // PoE 2 Relic matches "Sanctum Relic" in select resolvers.
    let relic = "\
Item Class: Relics
Rarity: Magic
Amphora Relic
--------
Item Level: 75
--------
{ Prefix Modifier }
15% increased Evasion Rating
";
    let item = parse_clipboard(&data, relic).unwrap();
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let ids: Vec<&str> = active
        .stats
        .iter()
        .flat_map(|s| s.trade_id.iter().map(String::as_str))
        .collect();
    assert!(ids.contains(&"sanctum.stat_3882471944"), "{ids:?}");

    // WithRef distinguishes Vestige of Darkness from Sandstorm Visage.
    let vestige = "\
Item Class: Helmets
Rarity: Unique
Vestige of Darkness
Tenebrous Crown
--------
Item Level: 80
--------
{ Unique Modifier }
Enemies in your Presence are Blinded
";
    let item = parse_clipboard(&data, vestige).unwrap();
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let ids: Vec<&str> = active
        .stats
        .iter()
        .flat_map(|s| s.trade_id.iter().map(String::as_str))
        .collect();
    assert!(ids.contains(&"explicit.stat_2080373320"), "{ids:?}");
}

#[test]
fn poe2_multi_option_stat_emits_filter_for_each_option() {
    let data = poe2_data();
    let text = "\
Item Class: Belts
Rarity: Unique
Headhunter
Heavy Belt
--------
Item Level: 80
--------
{ Unique Modifier }
Legacy of Gold
{ Unique Modifier }
Legacy of Ruby
";
    let item = parse_clipboard(&data, text).unwrap();
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    let filters = req["query"]["stats"][0]["filters"].as_array().unwrap();
    assert_eq!(
        filters,
        &[
            serde_json::json!({
                "id": "explicit.stat_264262054|5",
                "value": {},
                "disabled": false,
            }),
            serde_json::json!({
                "id": "explicit.stat_264262054|9",
                "value": {},
                "disabled": false,
            }),
        ]
    );
}

#[test]
fn poe2_meta_gem_without_item_class_parses_and_builds_request() {
    let data = poe2_data();
    let text = "\
Rarity: Gem
Animus Splinters
--------
Meta
Level: 20 (Max)
Cost: 0 Ward
Cooldown Time: 8.00s
--------
Requires: Level 90
--------
Sockets: G G 
--------
Expend a large amount of Runic Ward to instantly create a short-lived copy of yourself that uses a Socketed Skill once, then vanishes. This Skill's cost is equal to the total cost of Socketed Skills. The copy cannot perform Channelled, Remote, Cooldown or Conditional Skills, or summon Minions.
--------
This Skill's base cost is equal to 153% of the base
costs of Socketed Skills
Gains 100% of Life and Mana Cost as Extra Runic Ward Cost
--------
Support
--------
--------
Place one or more Skill Gems into this Meta Gem's sockets in the Skills Panel. The socketed Skills will be incorporated into the Meta Gem's effect.
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.info.ref_name, "Animus Splinters");
    assert_eq!(item.gem.level, Some(20));
    assert_eq!(item.sockets.as_ref().and_then(|s| s.gem), Some(2));
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["type"], "Animus Splinters");
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["gem_level"]["min"],
        20.0
    );
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["corrupted"]["option"],
        "false"
    );
}

#[test]
fn poe2_five_socket_meta_gem_sends_gem_sockets_filter() {
    let data = poe2_data();
    let text = "\
Rarity: Gem
Cast on Elemental Ailment
--------
Buff, Persistent, Trigger, Lightning, Cold, Fire, Meta
Level: 19
Quality: +20% (augmented)
Reservation: 100 Spirit
--------
Requires: Level 84, 147 Int
--------
Sockets: G G G G G 
--------
While active, gains Energy when you Freeze, Shock, or Ignite enemies, and triggers socketed spells on reaching maximum Energy.
--------
Gains 10 Energy per Power of enemies you Freeze with
Hits from Skills
Gains 1 Energy per Power of enemies you Ignite with Hits from Skills, modified by the percentage of the enemy's Ailment Threshold the Ignite will deal
Gains 1 Energy per Power of enemies you Shock with
Hits from Skills
69% increased Energy gained
Triggers all Socketed Spells and loses all Energy on reaching maximum Energy
--------
Support
--------
Has 10 maximum Energy per 0.1 seconds of base cast time of Socketed Spells
--------
Place one or more Skill Gems into this Meta Gem's sockets in the Skills Panel. The socketed Skills will be incorporated into the Meta Gem's effect.
--------
Corrupted
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.info.ref_name, "Cast on Elemental Ailment");
    assert_eq!(item.gem.level, Some(19));
    assert_eq!(item.quality, Some(20));
    assert_eq!(item.sockets.as_ref().and_then(|s| s.gem), Some(5));
    assert!(item.status.is_corrupted);
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["type"], "Cast on Elemental Ailment");
    assert_eq!(req["query"]["filters"]["type_filters"]["filters"]["quality"]["min"], 20);
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["gem_level"]["min"],
        19
    );
    assert_eq!(
        req["query"]["filters"]["misc_filters"]["filters"]["gem_sockets"]["min"],
        5
    );
}

#[test]
fn poe2_exceptional_focus_enables_rune_sockets_filter() {
    let data = poe2_data();
    let text = "\
Item Class: Foci
Rarity: Normal
Exceptional Tasalian Focus
--------
Energy Shield: 91
--------
Requires: Level 80, 101 (augmented) Int
--------
Sockets: S S 
--------
Item Level: 81
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Normal));
    assert_eq!(item.category, Some(Category::Known(ItemCategory::Focus)));
    assert_eq!(item.info.ref_name, "Tasalian Focus");
    assert_eq!(item.armour.es, Some(91));
    assert_eq!(item.item_level, Some(81));
    assert_eq!(item.sockets.as_ref().and_then(|s| s.rune), Some(2));
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["type"], "Tasalian Focus");
    assert_eq!(
        req["query"]["filters"]["type_filters"]["filters"]["rarity"]["option"],
        "normal"
    );
    assert_eq!(req["query"]["filters"]["type_filters"]["filters"]["ilvl"]["min"], 81);
    assert_eq!(
        req["query"]["filters"]["equipment_filters"]["filters"]["rune_sockets"]["min"],
        2
    );
}

#[test]
fn poe2_rune_sockets_only_enabled_above_normal_cap() {
    let data = poe2_data();
    let normal_focus = "\
Item Class: Foci
Rarity: Normal
Tasalian Focus
--------
Energy Shield: 91
--------
Sockets: S 
--------
Item Level: 81
";
    let item = parse_clipboard(&data, normal_focus).unwrap();
    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    assert!(active.filters.rune_sockets.as_ref().unwrap().disabled);
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert!(req["query"]["filters"].get("equipment_filters").is_none());

    let three_socket_armour = "\
Item Class: Body Armours
Rarity: Normal
Exceptional Vile Robe
--------
Energy Shield: 193
--------
Sockets: S S S 
--------
Item Level: 82
";
    let item = parse_clipboard(&data, three_socket_armour).unwrap();
    assert_eq!(item.base_percentile, None);
    let presets = create_presets(&data, &item, &opts()).unwrap();
    assert!(presets
        .presets
        .iter()
        .flat_map(|p| &p.stats)
        .all(|s| s.trade_id.first().map(String::as_str) != Some("item.base_percentile")));
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    assert!(!active.filters.rune_sockets.as_ref().unwrap().disabled);
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(
        req["query"]["filters"]["equipment_filters"]["filters"]["rune_sockets"]["min"],
        3
    );
}

#[test]
fn poe2_guiding_palm_of_the_mind_parses_and_builds_trade_request() {
    let data = poe2_data();
    let text = "\
Item Class: Sceptres
Rarity: Unique
Guiding Palm of the Mind
Shrine Sceptre
--------
Spirit: 50 (augmented)
--------
Requires: Level 65, 15 (augmented) Str, 33 (augmented) Int
--------
Item Level: 79
--------
Grants Skill: Level 17 Purity of Lightning
--------
{ Unique Modifier }
50% reduced Spirit
{ Unique Modifier — Damage, Elemental, Lightning }
Gain 25% of Damage as Extra Lightning Damage
{ Unique Modifier — Damage, Elemental, Lightning, Attack }
Allies in your Presence deal 1 to 67(56-70) added Attack Lightning Damage
{ Unique Modifier }
50% of your Base Life Regeneration is granted to Allies in your Presence
{ Unique Modifier — Attribute }
+22(20-30) to Dexterity
{ Unique Modifier }
25% increased Light Radius
{ Unique Modifier }
Grants effect of Guided Tempest Shrine — Unscalable Value
--------
\"Deep in thought, you would tremble the very air before you.
Wreathed in light, you nurtured them all. 
And yet... Your nature became you.\"
The Dreamer mused with aching heart, as remnants of forking tendrils burst forth.
";
    let item = parse_clipboard(&data, text).unwrap();
    assert_eq!(item.rarity, Some(ItemRarity::Unique));
    assert_eq!(item.info.ref_name, "Guiding Palm of the Mind");
    assert_eq!(item.category, Some(Category::Known(ItemCategory::Sceptre)));
    assert_eq!(item.armour.spirit, Some(50));
    assert!(item.unknown_modifiers.is_empty(), "{:?}", item.unknown_modifiers);

    let presets = create_presets(&data, &item, &opts()).unwrap();
    let active = presets.presets.iter().find(|p| p.id == presets.active).unwrap();
    let req = serde_json::to_value(create_trade_request(&data, &active.filters, &active.stats).unwrap()).unwrap();
    assert_eq!(req["query"]["name"], "Guiding Palm of the Mind");
    assert_eq!(req["query"]["type"], "Shrine Sceptre");
    let stat_filters = req["query"]["stats"][0]["filters"].as_array().unwrap();
    assert!(stat_filters
        .iter()
        .any(|f| f["id"] == "skill.purity_of_lightning" && f["value"]["min"] == 17 && f["disabled"] == false));
    assert!(stat_filters
        .iter()
        .any(|f| f["id"] == "explicit.stat_2854751904" && f["disabled"] == false));
    assert!(stat_filters
        .iter()
        .any(|f| f["id"] == "explicit.stat_3261801346" && f["disabled"] == false));
}

#[test]
fn poe2_items_ndjson_has_no_unnamed_or_broken_uniques() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/poe2/en/items.ndjson");
    let content = std::fs::read_to_string(&path).unwrap();
    let data = poe2_data();
    let mut parsed_uniques = std::collections::HashSet::new();
    for (idx, line) in content.lines().enumerate() {
        let v: serde_json::Value = serde_json::from_str(line).unwrap();
        let name = v.get("name").and_then(serde_json::Value::as_str).unwrap_or("");
        assert!(!name.is_empty(), "items.ndjson line {} has no name", idx + 1);
        if v.get("namespace").and_then(serde_json::Value::as_str) == Some("UNIQUE") {
            let base = v["unique"]["base"].as_str().unwrap();
            assert!(
                data.items.by_ref("ITEM", base).is_some(),
                "unique {name:?} references missing base {base:?}"
            );
            let variants = data.items.by_translated("UNIQUE", name).unwrap();
            assert!(
                variants
                    .iter()
                    .any(|u| u.unique.as_ref().is_some_and(|u| u.base == base)),
                "unique {name:?} on base {base:?} is not reachable (variants not contiguous)"
            );
            if parsed_uniques.insert((name.to_string(), base.to_string())) {
                let text = format!("Rarity: Unique\n{name}\n{base}\n--------\nItem Level: 80\n");
                let parsed = parse_clipboard(&data, &text);
                assert!(
                    parsed.is_ok(),
                    "unique {name:?} ({base:?}) failed to parse: {}",
                    parsed.unwrap_err()
                );
            }
        }
    }
}
