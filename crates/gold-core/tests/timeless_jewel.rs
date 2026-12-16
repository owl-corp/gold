//! Timeless jewels (and Abyss Historic jewels): every conqueror parses cleanly and price
//! checking always enables an exact `min == max == seed` filter on the conqueror stat.
#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
use gold_core::data::GameData;
use gold_core::parser::parse_clipboard;
use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
use gold_core::price_check::trade::request::create_trade_request;
use std::path::Path;

fn load_data() -> GameData {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    GameData::load(&root.join("../../assets")).unwrap()
}

fn preset_opts() -> PresetOptions {
    PresetOptions {
        league: "Standard".into(),
        currency: None,
        collapse_listings: "api",
        activate_stock_filter: false,
    }
}

fn assert_exact_seed(data: &GameData, clipboard: &str, expected_id: &str, expected_seed: f64) {
    let item = parse_clipboard(data, clipboard).unwrap();
    assert!(
        item.unknown_modifiers.is_empty(),
        "unexpected unknown modifiers for {expected_id}: {:?}",
        item.unknown_modifiers
    );

    let presets = create_presets(data, &item, &preset_opts()).unwrap();
    let preset = presets
        .presets
        .iter()
        .find(|p| p.id == presets.active)
        .expect("active preset");

    let seed_filter = preset
        .stats
        .iter()
        .find(|s| s.trade_id.iter().any(|id| id == expected_id));
    assert!(
        seed_filter.is_some(),
        "missing filter for {expected_id} in {:?}",
        preset.stats
    );
    let seed_filter = seed_filter.unwrap();
    assert!(!seed_filter.disabled, "seed filter must be enabled for {expected_id}");
    assert!(
        seed_filter.hidden.is_none(),
        "seed filter must be visible for {expected_id}"
    );
    let roll = seed_filter.roll.as_ref().expect("seed filter roll");
    assert_eq!(roll.min, Some(expected_seed));
    assert_eq!(roll.max, Some(expected_seed));

    let req = serde_json::to_value(create_trade_request(data, &preset.filters, &preset.stats).unwrap()).unwrap();
    let trade_filters = req["query"]["stats"][0]["filters"].as_array().unwrap();
    let trade_seed = trade_filters.iter().find(|f| f["id"] == expected_id);
    assert!(trade_seed.is_some(), "missing trade filter {expected_id} in {req}");
    let trade_seed = trade_seed.unwrap();
    assert_eq!(trade_seed["disabled"], false);
    assert_eq!(trade_seed["value"]["min"].as_f64(), Some(expected_seed));
    assert_eq!(trade_seed["value"]["max"].as_f64(), Some(expected_seed));
}

#[test]
fn elegant_hubris_real_clipboard() {
    let data = load_data();
    let item = "\
Item Class: Jewels
Rarity: Unique
Elegant Hubris
Timeless Jewel
--------
Limited to: 1 Historic
Radius: Large
--------
Item Level: 80
--------
{ Unique Modifier }
Commissioned 110220(2000-160000) coins to commemorate Caspiro(...)
Passives in radius are Conquered by the Eternal Empire
(Conquered Passive Skills cannot be modified by other Jewels)
Historic \u{2014} Unscalable Value
--------
They believed themselves better than the past, but that confidence brought about nightmare.
--------
Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.
";
    assert_exact_seed(&data, item, "explicit.pseudo_timeless_jewel_caspiro", 110_220.0);
}

// (name, base, mod_line_1, mod_line_2, seed, trade_id)
const CONQUEROR_CASES: &[(&str, &str, &str, &str, f64, &str)] = &[
    // Glorious Vanity (Vaal) - current Mazcotl, old Ahuana, Doryani, Xibaqua, legacy Zerphi
    (
        "Glorious Vanity",
        "Timeless Jewel",
        "Bathed in the blood of 4215(100-8000) sacrificed in the name of Mazcotl(...)",
        "Passives in radius are Conquered by the Vaal",
        4215.0,
        "explicit.pseudo_timeless_jewel_ahuana",
    ),
    (
        "Glorious Vanity",
        "Timeless Jewel",
        "Bathed in the blood of 4215(100-8000) sacrificed in the name of Ahuana(Ahuana-Xibaqua)",
        "Passives in radius are Conquered by the Vaal",
        4215.0,
        "explicit.pseudo_timeless_jewel_ahuana",
    ),
    (
        "Glorious Vanity",
        "Timeless Jewel",
        "Bathed in the blood of 777(100-8000) sacrificed in the name of Doryani(...)",
        "Passives in radius are Conquered by the Vaal",
        777.0,
        "explicit.pseudo_timeless_jewel_doryani",
    ),
    (
        "Glorious Vanity",
        "Timeless Jewel",
        "Bathed in the blood of 6500(100-8000) sacrificed in the name of Xibaqua(...)",
        "Passives in radius are Conquered by the Vaal",
        6500.0,
        "explicit.pseudo_timeless_jewel_xibaqua",
    ),
    (
        "Glorious Vanity",
        "Timeless Jewel",
        "Bathed in the blood of 1234(100-8000) sacrificed in the name of Zerphi(...)",
        "Passives in radius are Conquered by the Vaal",
        1234.0,
        "explicit.pseudo_timeless_jewel_zerphi",
    ),
    // Brutal Restraint (Maraketh)
    (
        "Brutal Restraint",
        "Timeless Jewel",
        "Denoted service of 5120(500-8000) dekhara in the akhara of Asenath(...)",
        "Passives in radius are Conquered by the Maraketh",
        5120.0,
        "explicit.pseudo_timeless_jewel_asenath",
    ),
    (
        "Brutal Restraint",
        "Timeless Jewel",
        "Denoted service of 1888(500-8000) dekhara in the akhara of Balbala(...)",
        "Passives in radius are Conquered by the Maraketh",
        1888.0,
        "explicit.pseudo_timeless_jewel_balbala",
    ),
    (
        "Brutal Restraint",
        "Timeless Jewel",
        "Denoted service of 7321(500-8000) dekhara in the akhara of Nasima(...)",
        "Passives in radius are Conquered by the Maraketh",
        7321.0,
        "explicit.pseudo_timeless_jewel_nasima",
    ),
    (
        "Brutal Restraint",
        "Timeless Jewel",
        "Denoted service of 900(500-8000) dekhara in the akhara of Deshret(...)",
        "Passives in radius are Conquered by the Maraketh",
        900.0,
        "explicit.pseudo_timeless_jewel_deshret",
    ),
    // Elegant Hubris (Eternal Empire)
    (
        "Elegant Hubris",
        "Timeless Jewel",
        "Commissioned 84200(2000-160000) coins to commemorate Cadiro(...)",
        "Passives in radius are Conquered by the Eternal Empire",
        84200.0,
        "explicit.pseudo_timeless_jewel_cadiro",
    ),
    (
        "Elegant Hubris",
        "Timeless Jewel",
        "Commissioned 110220(2000-160000) coins to commemorate Caspiro(...)",
        "Passives in radius are Conquered by the Eternal Empire",
        110_220.0,
        "explicit.pseudo_timeless_jewel_caspiro",
    ),
    (
        "Elegant Hubris",
        "Timeless Jewel",
        "Commissioned 159980(2000-160000) coins to commemorate Victario(...)",
        "Passives in radius are Conquered by the Eternal Empire",
        159_980.0,
        "explicit.pseudo_timeless_jewel_victario",
    ),
    (
        "Elegant Hubris",
        "Timeless Jewel",
        "Commissioned 42000(2000-160000) coins to commemorate Chitus(...)",
        "Passives in radius are Conquered by the Eternal Empire",
        42000.0,
        "explicit.pseudo_timeless_jewel_chitus",
    ),
    // Lethal Pride (Karui)
    (
        "Lethal Pride",
        "Timeless Jewel",
        "Commanded leadership over 14231(10000-18000) warriors under Akoya(...)",
        "Passives in radius are Conquered by the Karui",
        14231.0,
        "explicit.pseudo_timeless_jewel_akoya",
    ),
    (
        "Lethal Pride",
        "Timeless Jewel",
        "Commanded leadership over 12000(10000-18000) warriors under Kaom(...)",
        "Passives in radius are Conquered by the Karui",
        12000.0,
        "explicit.pseudo_timeless_jewel_kaom",
    ),
    (
        "Lethal Pride",
        "Timeless Jewel",
        "Commanded leadership over 17555(10000-18000) warriors under Rakiata(...)",
        "Passives in radius are Conquered by the Karui",
        17555.0,
        "explicit.pseudo_timeless_jewel_rakiata",
    ),
    (
        "Lethal Pride",
        "Timeless Jewel",
        "Commanded leadership over 15000(10000-18000) warriors under Kiloava(...)",
        "Passives in radius are Conquered by the Karui",
        15000.0,
        "explicit.pseudo_timeless_jewel_kiloava",
    ),
    // Militant Faith (Templar)
    (
        "Militant Faith",
        "Timeless Jewel",
        "Carved to glorify 3145(2000-10000) new faithful converted by High Templar Avarius(...)",
        "Passives in radius are Conquered by the Templars",
        3145.0,
        "explicit.pseudo_timeless_jewel_avarius",
    ),
    (
        "Militant Faith",
        "Timeless Jewel",
        "Carved to glorify 7777(2000-10000) new faithful converted by High Templar Dominus(...)",
        "Passives in radius are Conquered by the Templars",
        7777.0,
        "explicit.pseudo_timeless_jewel_dominus",
    ),
    (
        "Militant Faith",
        "Timeless Jewel",
        "Carved to glorify 9999(2000-10000) new faithful converted by High Templar Maxarius(...)",
        "Passives in radius are Conquered by the Templars",
        9999.0,
        "explicit.pseudo_timeless_jewel_maxarius",
    ),
    (
        "Militant Faith",
        "Timeless Jewel",
        "Carved to glorify 4444(2000-10000) new faithful converted by High Templar Venarius(...)",
        "Passives in radius are Conquered by the Templars",
        4444.0,
        "explicit.pseudo_timeless_jewel_venarius",
    ),
    // Heroic Tragedy (Kalguur)
    (
        "Heroic Tragedy",
        "Timeless Jewel",
        "Remembrancing 3210(100-8000) songworthy deeds by the line of Medved(...)",
        "Passives in radius are Conquered by the Kalguur",
        3210.0,
        "explicit.pseudo_timeless_jewel_medved",
    ),
    (
        "Heroic Tragedy",
        "Timeless Jewel",
        "Remembrancing 6420(100-8000) songworthy deeds by the line of Uhtred(...)",
        "Passives in radius are Conquered by the Kalguur",
        6420.0,
        "explicit.pseudo_timeless_jewel_uhtred",
    ),
    (
        "Heroic Tragedy",
        "Timeless Jewel",
        "Remembrancing 1111(100-8000) songworthy deeds by the line of Vorana(...)",
        "Passives in radius are Conquered by the Kalguur",
        1111.0,
        "explicit.pseudo_timeless_jewel_vorana",
    ),
    // Abyss Historic Eye Jewels
    (
        "Baleful Dominion",
        "Hypnotic Eye Jewel",
        "Subjugating 1234(100-8000) souls in the thrall of Kurgal(...)",
        "Passives affected are Conquered by the Abyssal",
        1234.0,
        "explicit.pseudo_timeless_jewel_kurgal",
    ),
    (
        "Destructive Aspiration",
        "Ghastly Eye Jewel",
        "Subjugating 2345(100-8000) souls in the thrall of Amanamu(...)",
        "Passives affected are Conquered by the Abyssal",
        2345.0,
        "explicit.pseudo_timeless_jewel_amanamu",
    ),
    (
        "Extinguishing Grasp",
        "Searching Eye Jewel",
        "Subjugating 3456(100-8000) souls in the thrall of Ulaman(...)",
        "Passives affected are Conquered by the Abyssal",
        3456.0,
        "explicit.pseudo_timeless_jewel_ulaman",
    ),
    (
        "Festering Vengeance",
        "Murderous Eye Jewel",
        "Subjugating 4567(100-8000) souls in the thrall of Tecrod(...)",
        "Passives affected are Conquered by the Abyssal",
        4567.0,
        "explicit.pseudo_timeless_jewel_tecrod",
    ),
    (
        "Reclaimed Malevolence",
        "Assembled Eye Jewel",
        "Binding 5678(100-8000) souls to phylacteries to sustain Zorath(...)",
        "Passives affected are Conquered by the Abyssal",
        5678.0,
        "explicit.pseudo_timeless_jewel_zorath",
    ),
];

#[test]
fn all_timeless_and_historic_jewel_conquerors() {
    let data = load_data();
    for &(name, base, line1, line2, seed, trade_id) in CONQUEROR_CASES {
        let item_class = if base.ends_with("Eye Jewel") {
            "Abyss Jewels"
        } else {
            "Jewels"
        };
        let clipboard = format!(
            "Item Class: {item_class}\n\
Rarity: Unique\n\
{name}\n\
{base}\n\
--------\n\
Limited to: 1 Historic\n\
--------\n\
Item Level: 80\n\
--------\n\
{{ Unique Modifier }}\n\
{line1}\n\
{line2}\n\
Historic \u{2014} Unscalable Value\n\
--------\n\
Place into an allocated Jewel Socket on the Passive Skill Tree. Right click to remove from the Socket.\n"
        );
        assert_exact_seed(&data, &clipboard, trade_id, seed);
    }
}

#[test]
fn militant_faith_with_devotion_mods_and_corrupted_and_plain() {
    let data = load_data();

    // Militant Faith with two per-10-Devotion mods and a corrupted implicit.
    let militant = "\
Item Class: Jewels
Rarity: Unique
Militant Faith
Timeless Jewel
--------
Limited to: 1 Historic
Radius: Large
--------
Item Level: 84
--------
{ Implicit Modifier }
Corrupted Blood cannot be inflicted on you
--------
{ Unique Modifier }
Carved to glorify 5432(2000-10000) new faithful converted by High Templar Dominus(...)
Passives in radius are Conquered by the Templars
{ Unique Modifier }
+4% to all Elemental Resistances per 10 Devotion
{ Unique Modifier }
4% increased Brand Damage per 10 Devotion
Historic \u{2014} Unscalable Value
--------
Corrupted
";
    assert_exact_seed(&data, militant, "explicit.pseudo_timeless_jewel_dominus", 5432.0);

    // Unique modifier line without `(...)` range suffix.
    let no_parens = "\
Item Class: Jewels
Rarity: Unique
Lethal Pride
Timeless Jewel
--------
Limited to: 1 Historic
Radius: Large
--------
Item Level: 83
--------
{ Unique Modifier }
Commanded leadership over 14820 warriors under Kaom
Passives in radius are Conquered by the Karui
Historic
";
    assert_exact_seed(&data, no_parens, "explicit.pseudo_timeless_jewel_kaom", 14820.0);

    // Unidentified Timeless Jewel should still produce a preset without error.
    let unid = "\
Item Class: Jewels
Rarity: Unique
Timeless Jewel
--------
Limited to: 1 Historic
Radius: Large
--------
Item Level: 80
--------
Unidentified
";
    let parsed = parse_clipboard(&data, unid).unwrap();
    let presets = create_presets(&data, &parsed, &preset_opts()).unwrap();
    assert!(!presets.presets.is_empty());
}
