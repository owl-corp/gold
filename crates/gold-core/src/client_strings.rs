//! Reads `data/en/client_strings.json` (the game's UI strings and regexes);
//! regexes are `{"re": "...", "flags": "i"}`.
use anyhow::{bail, Context, Result};
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Deserializer};
use std::collections::HashMap;

enum Entry {
    Str(String),
    Re(Regex),
    List(Vec<String>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawEntry {
    Str(String),
    Re { re: String, flags: String },
    List(Vec<String>),
}

impl<'de> Deserialize<'de> for Entry {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match RawEntry::deserialize(d)? {
            RawEntry::Str(s) => Self::Str(s),
            RawEntry::List(l) => Self::List(l),
            RawEntry::Re { re, flags } => Self::Re(
                RegexBuilder::new(&re)
                    .case_insensitive(flags.contains('i'))
                    .multi_line(flags.contains('m'))
                    .dot_matches_new_line(flags.contains('s'))
                    .build()
                    .map_err(serde::de::Error::custom)?,
            ),
        })
    }
}

/// Never matches any clipboard text (NUL cannot appear in copied items).
const NEVER_STR: &str = "\0";

fn never_regex() -> Regex {
    #[expect(clippy::expect_used, reason = "compile-time constant regex")]
    Regex::new(r"^\b$").expect("constant regex")
}

macro_rules! client_strings {
    (
        str: [$($s:ident),* $(,)?],
        opt_str: [$($os:ident),* $(,)?],
        re: [$($r:ident),* $(,)?],
        opt_re: [$($or:ident),* $(,)?],
        list: [$($l:ident),* $(,)?],
        opt_list: [$($ol:ident),* $(,)?] $(,)?
    ) => {
        #[expect(non_snake_case, reason = "field names mirror the game constants")]
        pub struct ClientStrings {
            pub UNIDENTIFIED: String,
            /// `PoE` 2's `UNIDENTIFIED` regex (matches `Unidentified` and `Unidentified (Tier N)`).
            pub UNIDENTIFIED_RE: Option<Regex>,
            pub MAP_TIER: Regex,
            $(pub $s: String,)*
            $(pub $os: String,)*
            $(pub $r: Regex,)*
            $(pub $or: Regex,)*
            $(pub $l: Vec<String>,)*
            $(pub $ol: Vec<String>,)*
        }

        impl ClientStrings {
            fn from_entries(mut map: HashMap<String, Entry>) -> Result<Self> {
                let unidentified_entry = map.remove("UNIDENTIFIED");
                let (unidentified_str, unidentified_re) = match unidentified_entry {
                    Some(Entry::Str(v)) => (v, None),
                    Some(Entry::Re(re)) => ("Unidentified".to_string(), Some(re)),
                    _ => bail!("client_strings: UNIDENTIFIED missing or invalid"),
                };
                // PoE 1 has MAP_TIER as a regex (` (Tier (\d+))$`), PoE 2 as a string (`Map Tier: `).
                let map_tier = match map.remove("MAP_TIER") {
                    Some(Entry::Re(v)) => v,
                    Some(Entry::Str(_)) | None => never_regex(),
                    _ => bail!("client_strings: MAP_TIER invalid"),
                };
                Ok(ClientStrings {
                    UNIDENTIFIED: unidentified_str,
                    UNIDENTIFIED_RE: unidentified_re,
                    MAP_TIER: map_tier,
                    $($s: match map.remove(stringify!($s)) {
                        Some(Entry::Str(v)) => v,
                        _ => bail!("client_strings: {} missing or not a string", stringify!($s)),
                    },)*
                    $($os: match map.remove(stringify!($os)) {
                        Some(Entry::Str(v)) => v,
                        None => NEVER_STR.to_string(),
                        _ => bail!("client_strings: {} is not a string", stringify!($os)),
                    },)*
                    $($r: match map.remove(stringify!($r)) {
                        Some(Entry::Re(v)) => v,
                        _ => bail!("client_strings: {} missing or not a regex", stringify!($r)),
                    },)*
                    $($or: match map.remove(stringify!($or)) {
                        Some(Entry::Re(v)) => v,
                        None => never_regex(),
                        _ => bail!("client_strings: {} is not a regex", stringify!($or)),
                    },)*
                    $($l: match map.remove(stringify!($l)) {
                        Some(Entry::List(v)) => v,
                        _ => bail!("client_strings: {} missing or not a list", stringify!($l)),
                    },)*
                    $($ol: match map.remove(stringify!($ol)) {
                        Some(Entry::List(v)) => v,
                        None => Vec::new(),
                        _ => bail!("client_strings: {} is not a list", stringify!($ol)),
                    },)*
                })
            }
        }
    };
}

client_strings! {
    str: [
        RARITY_NORMAL, RARITY_MAGIC, RARITY_RARE, RARITY_UNIQUE, RARITY_GEM, RARITY_CURRENCY,
        RARITY_DIVCARD, RARITY_QUEST, RARITY, ITEM_CLASS, ITEM_LEVEL, CORPSE_LEVEL, TALISMAN_TIER,
        GEM_LEVEL, STACK_SIZE, SOCKETS, QUALITY, PHYSICAL_DAMAGE, ELEMENTAL_DAMAGE, CRIT_CHANCE,
        ATTACK_SPEED, ARMOUR, EVASION, ENERGY_SHIELD, BLOCK_CHANCE, CORRUPTED,
        INFLUENCE_SHAPER, INFLUENCE_ELDER, INFLUENCE_CRUSADER, INFLUENCE_HUNTER,
        INFLUENCE_REDEEMER, INFLUENCE_WARLORD, SECTION_SYNTHESISED, VEILED_PREFIX, VEILED_SUFFIX,
        METAMORPH_HELP, BEAST_HELP, VOIDSTONE_HELP, CANNOT_USE_ITEM, AREA_LEVEL,
        HEIST_WINGS_REVEALED, HEIST_BLUEPRINT_ENCHANTS, HEIST_BLUEPRINT_TRINKETS,
        HEIST_BLUEPRINT_GEMS, HEIST_BLUEPRINT_REPLICAS, MIRRORED,
        PREFIX_MODIFIER, SUFFIX_MODIFIER, IMPLICIT_MODIFIER,
        UNSCALABLE_VALUE, CORRUPTED_IMPLICIT, INCURSION_OPEN, INCURSION_OBSTRUCTED,
        ELDRITCH_MOD_R1, ELDRITCH_MOD_R2, ELDRITCH_MOD_R3, ELDRITCH_MOD_R4, ELDRITCH_MOD_R5,
        ELDRITCH_MOD_R6, SENTINEL_CHARGE, FOIL_UNIQUE, UNMODIFIABLE,
    ],
    opt_str: [
        // PoE 1 only
        MAP_ITEM_QUANTITY, MAP_ITEM_RARITY, MAP_MONSTER_PACK_SIZE,
        MAP_MORE_MAPS, MAP_MORE_CURRENCY, MAP_MORE_DIVINATION_CARDS,
        MEMORY_STRANDS, TAG_WARD, SPLIT,
        HEIST_BLUEPRINT_TARGET, HEIST_JOB_LOCKPICKING, HEIST_JOB_BRUTEFORCE,
        HEIST_JOB_PERCEPTION, HEIST_JOB_DEMOLITION, HEIST_JOB_COUNTERTHAUMATURGY,
        HEIST_JOB_TRAPDISARMAMENT, HEIST_JOB_AGILITY, HEIST_JOB_DECEPTION,
        HEIST_JOB_ENGINEERING, HEIST_TARGET_PRICELESS,
        CRAFTED_PREFIX, CRAFTED_SUFFIX, FRACTURED_PREFIX, FRACTURED_SUFFIX,
        ITEM_EATER, ITEM_EXARCH, TWICE_CORRUPTED, FOULBORN_MODIFIER, VESTIGIAL_IMPLICIT,
        MAP_AREA, CHART_SULPHUR, MERCENARY_LEVEL, MERCENARY_BUILD,
        // PoE 2 only
        FIRE_DAMAGE, COLD_DAMAGE, LIGHTNING_DAMAGE, RUNIC_WARD,
        BASE_SPIRIT, CHARM_SLOTS, RELOAD_SPEED, GRANTS_SKILL, REQUIRES, REQUIREMENTS,
        SANCTIFIED, FRACTURED_ITEM, DOUBLE_CORRUPTED,
        ENCHANT_MODIFIER, CORRUPTED_MODIFIER, CRAFTED_MODIFIER, FRACTURED_MODIFIER,
        DESECRATED_MODIFIER, UNIQUE_MODIFIER, VAAL_UNIQUE_MODIFIER,
        WAYSTONE_TIER, WAYSTONE_REVIVES, WAYSTONE_PACK_SIZE, WAYSTONE_MAGIC_MONSTERS,
        WAYSTONE_RARE_MONSTERS, WAYSTONE_DROP_CHANCE, WAYSTONE_RARITY, WAYSTONE_MONSTER_LEVEL,
    ],
    re: [
        ITEM_SUPERIOR, MAP_BLIGHTED, MAP_BLIGHT_RAVAGED,
        ITEM_SYNTHESISED, FLASK_CHARGES, METAMORPH_BRAIN, METAMORPH_EYE, METAMORPH_LUNG,
        METAMORPH_HEART, METAMORPH_LIVER, QUALITY_ANOMALOUS, QUALITY_DIVERGENT,
        QUALITY_PHANTASMAL, MODIFIER_LINE, MODIFIER_INCREASED, EATER_IMPLICIT, EXARCH_IMPLICIT,
        CHAT_SYSTEM, CHAT_TRADE, CHAT_GLOBAL, CHAT_PARTY, CHAT_GUILD, CHAT_WHISPER_TO,
        CHAT_WHISPER_FROM, CHAT_WEBTRADE_GEM,
    ],
    opt_re: [
        // PoE 1 only
        MAP_COMPLETION_REWARD, HEIST_CONTRACT_JOB, HEIST_CONTRACT_TARGET,
        FOULBORN_NAME, VESTIGIAL_NAME,
        // PoE 2 only
        ITEM_EXCEPTIONAL, REQUIRES_LINE,
    ],
    list: [
        SHAPER_MODS, ELDER_MODS, CRUSADER_MODS, HUNTER_MODS, REDEEMER_MODS, WARLORD_MODS,
        DELVE_MODS, VEILED_MODS, INCURSION_MODS,
    ],
    opt_list: [
        ESSENCE_MODS, INFAMOUS_MODS,
    ],
}

impl ClientStrings {
    pub fn parse(source: &str) -> Result<Self> {
        Self::from_entries(serde_json::from_str(source).context("client_strings json")?)
    }
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn parses_english_client_strings() {
        let src = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../assets/en/client_strings.json"
        ))
        .unwrap();
        let cs = ClientStrings::parse(&src).unwrap();
        assert_eq!(cs.ITEM_CLASS, "Item Class: ");
        assert_eq!(cs.HEIST_BLUEPRINT_TRINKETS, "Thieves' Trinkets or Currency");
        assert_eq!(cs.UNSCALABLE_VALUE, " \u{2014} Unscalable Value");
        assert_eq!(&cs.MAP_TIER.captures(" (Tier 14)").unwrap()[1], "14");
        let m = cs
            .HEIST_CONTRACT_JOB
            .captures("Requires Lockpicking (Level 3)")
            .unwrap();
        assert_eq!(&m["job"], "Lockpicking");
        assert_eq!(cs.SHAPER_MODS.len(), 4);
    }
}
