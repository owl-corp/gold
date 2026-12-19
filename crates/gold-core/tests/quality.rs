#![expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
use gold_core::data::GameData;
use gold_core::parser::parse_clipboard;
use gold_core::price_check::filters::presets::{create_presets, PresetOptions};
use gold_core::price_check::filters::FilterNumeric;
use gold_core::price_check::trade::request::create_trade_request;
use serde_json::{json, Value};
use std::path::Path;

fn data() -> GameData {
    GameData::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")).unwrap()
}

fn options() -> PresetOptions {
    PresetOptions {
        league: "Covens".into(),
        currency: None,
        collapse_listings: "api",
        activate_stock_filter: false,
    }
}

fn body_armour(quality_line: &str) -> String {
    format!(
        "Item Class: Body Armours\n\
         Rarity: Rare\n\
         Havoc Shell\n\
         Astral Plate\n\
         --------\n\
         {quality_line}\
         Armour: 711\n\
         --------\n\
         Item Level: 84\n\
         --------\n\
         +12% to all Elemental Resistances (implicit)\n\
         --------\n\
         +90 to maximum Life\n"
    )
}

fn req_quality(data: &GameData, text: &str, force_enable: bool) -> (Option<FilterNumeric>, Option<Value>) {
    let item = parse_clipboard(data, text).unwrap();
    let presets = create_presets(data, &item, &options()).unwrap();
    let mut preset = presets.presets.iter().find(|p| p.id == presets.active).unwrap().clone();
    let orig = preset.filters.quality.clone();
    if force_enable {
        if let Some(q) = preset.filters.quality.as_mut() {
            q.disabled = false;
        }
    }
    let req = serde_json::to_value(create_trade_request(data, &preset.filters, &preset.stats).unwrap()).unwrap();
    let rq = req["query"]["filters"]["misc_filters"]["filters"]
        .get("quality")
        .cloned();
    (orig, rq)
}

#[test]
fn armour_quality_bands_and_requests() {
    let data = data();

    // 0% (no Quality line)
    let (f, rq) = req_quality(&data, &body_armour(""), false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (0, Some(0), true));
    assert_eq!(rq, None);
    let (_, rq_on) = req_quality(&data, &body_armour(""), true);
    assert_eq!(rq_on, Some(json!({ "min": 0, "max": 0 })));

    // 1-19%
    let (f, rq) = req_quality(&data, &body_armour("Quality: +12% (augmented)\n"), false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (1, Some(19), true));
    assert_eq!(rq, None);
    let (_, rq_on) = req_quality(&data, &body_armour("Quality: +12% (augmented)\n"), true);
    assert_eq!(rq_on, Some(json!({ "min": 1, "max": 19 })));

    // 20%
    let (f, rq) = req_quality(&data, &body_armour("Quality: +20% (augmented)\n"), false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (20, Some(20), false));
    assert_eq!(rq, Some(json!({ "min": 20, "max": 20 })));

    // >20%
    let (f, rq) = req_quality(&data, &body_armour("Quality: +26% (augmented)\n"), false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (26, None, false));
    assert_eq!(rq, Some(json!({ "min": 26 })));
}

#[test]
fn map_flask_and_jewellery_quality_bands() {
    let data = data();

    let map = "Item Class: Maps\n\
               Rarity: Rare\n\
               Nightmare Grove\n\
               Valdo Map (Tier 16)\n\
               --------\n\
               Map Tier: 16\n\
               Item Quantity: +122% (augmented)\n\
               Item Rarity: +60% (augmented)\n\
               Monster Pack Size: +38% (augmented)\n\
               Quality: +20% (augmented)\n\
               --------\n\
               Item Level: 84\n\
               --------\n\
               Monsters deal 30% extra Damage as Fire\n";
    let (f, rq) = req_quality(&data, map, false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (20, Some(20), false));
    assert_eq!(rq, Some(json!({ "min": 20, "max": 20 })));

    let flask = "Item Class: Life Flasks\n\
                 Rarity: Magic\n\
                 Colossal Life Flask\n\
                 --------\n\
                 Quality: +14% (augmented)\n\
                 Recovers 1400 Life over 3 Seconds\n\
                 Consumes 15 of 25 Charges on use\n\
                 Currently has 25 Charges\n\
                 --------\n\
                 Item Level: 70\n";
    let (f, rq) = req_quality(&data, flask, false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (1, Some(19), true));
    assert_eq!(rq, None);

    let ring = "Item Class: Rings\n\
                Rarity: Rare\n\
                Dragon Knot\n\
                Ruby Ring\n\
                --------\n\
                Quality (Attack Modifiers): +20% (augmented)\n\
                --------\n\
                Item Level: 84\n\
                --------\n\
                +25% to Fire Resistance (implicit)\n\
                --------\n\
                +70 to maximum Life\n";
    let (f, rq) = req_quality(&data, ring, false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (20, Some(20), false));
    assert_eq!(rq, Some(json!({ "min": 20, "max": 20 })));

    let ring_zero = "Item Class: Rings\n\
                     Rarity: Rare\n\
                     Dragon Knot\n\
                     Ruby Ring\n\
                     --------\n\
                     Item Level: 84\n\
                     --------\n\
                     +25% to Fire Resistance (implicit)\n\
                     --------\n\
                     +70 to maximum Life\n";
    let (f, rq) = req_quality(&data, ring_zero, false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (0, Some(0), true));
    assert_eq!(rq, None);
}

#[test]
fn gems_keep_existing_quality_behavior() {
    let data = data();
    let gem = "Item Class: Active Skill Gems\n\
               Rarity: Gem\n\
               Grace\n\
               --------\n\
               Aura, Spell, Duration\n\
               Level: 20 (Max)\n\
               Quality: +14% (augmented)\n\
               --------\n\
               Experience: 0/1\n";
    let (f, rq) = req_quality(&data, gem, false);
    let f = f.unwrap();
    assert_eq!((f.value, f.max, f.disabled), (12, None, false));
    assert_eq!(rq, Some(json!({ "min": 12 })));
}

#[test]
fn non_quality_items_have_no_quality_filter() {
    let data = data();
    let currency = "Item Class: Stackable Currency\nRarity: Currency\nDivine Orb\n--------\nStack Size: 1/10\n";
    assert!(req_quality(&data, currency, false).0.is_none());

    let jewel = "Item Class: Jewels\n\
                 Rarity: Rare\n\
                 Blight Shard\n\
                 Crimson Jewel\n\
                 --------\n\
                 Item Level: 80\n\
                 --------\n\
                 7% increased maximum Life\n";
    assert!(req_quality(&data, jewel, false).0.is_none());
}
