//! Item categories and category groups.
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One table gives the enum, `as_str` and `from_name`, so they can't drift apart.
macro_rules! item_categories {
    ($($variant:ident => $name:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum ItemCategory {
            $($variant,)*
        }

        impl ItemCategory {
            pub const fn as_str(self) -> &'static str {
                match self {
                    $(ItemCategory::$variant => $name,)*
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($name => Some(ItemCategory::$variant),)*
                    // PoE 2 items.ndjson category names
                    "One Hand Axe" => Some(Self::OneHandedAxe),
                    "Two Hand Axe" => Some(Self::TwoHandedAxe),
                    "One Hand Mace" => Some(Self::OneHandedMace),
                    "Two Hand Mace" => Some(Self::TwoHandedMace),
                    "One Hand Sword" => Some(Self::OneHandedSword),
                    "Two Hand Sword" => Some(Self::TwoHandedSword),
                    "Active Skill Gem" => Some(Self::SkillGem),
                    "Support Skill Gem" => Some(Self::SupportGem),
                    "MetaSkillGem" => Some(Self::MetaGem),
                    "UncutSkillGem" => Some(Self::UncutGem),
                    "TowerAugment" => Some(Self::Tablet),
                    "BrequelFruit" => Some(Self::Wombgift),
                    "TrapTool" => Some(Self::Trap),
                    "ExpeditionLogbook" => Some(Self::ExpeditionLogbook),
                    _ => None,
                }
            }
        }
    };
}

item_categories! {
    Map => "Map",
    CapturedBeast => "Captured Beast",
    MetamorphSample => "Metamorph Sample",
    Helmet => "Helmet",
    BodyArmour => "Body Armour",
    Gloves => "Gloves",
    Boots => "Boots",
    Shield => "Shield",
    Amulet => "Amulet",
    Belt => "Belt",
    Ring => "Ring",
    Flask => "Flask",
    AbyssJewel => "Abyss Jewel",
    Jewel => "Jewel",
    Quiver => "Quiver",
    Claw => "Claw",
    Bow => "Bow",
    Sceptre => "Sceptre",
    Wand => "Wand",
    FishingRod => "Fishing Rod",
    Staff => "Staff",
    Warstaff => "Warstaff",
    Dagger => "Dagger",
    RuneDagger => "Rune Dagger",
    OneHandedAxe => "One-Handed Axe",
    TwoHandedAxe => "Two-Handed Axe",
    OneHandedMace => "One-Handed Mace",
    TwoHandedMace => "Two-Handed Mace",
    OneHandedSword => "One-Handed Sword",
    TwoHandedSword => "Two-Handed Sword",
    ClusterJewel => "Cluster Jewel",
    HeistBlueprint => "Heist Blueprint",
    HeistContract => "Heist Contract",
    HeistTool => "Heist Tool",
    HeistBrooch => "Heist Brooch",
    HeistGear => "Heist Gear",
    HeistCloak => "Heist Cloak",
    Trinket => "Trinket",
    Invitation => "Invitation",
    ExpeditionLogbook => "Expedition Logbook",
    Gem => "Gem",
    Currency => "Currency",
    DivinationCard => "Divination Card",
    Voidstone => "Voidstone",
    Sentinel => "Sentinel",
    MemoryLine => "Memory Line",
    SanctumRelic => "Sanctum Relic",
    Tincture => "Tincture",
    Charm => "Charm",
    Idol => "Idol",
    Graft => "Graft",
    Chart => "Chart",
    MercenaryWarrant => "Mercenary Warrant",
    Viscera => "Viscera",
    // PoE 2
    Crossbow => "Crossbow",
    Spear => "Spear",
    Flail => "Flail",
    Talisman => "Talisman",
    Trap => "Trap",
    Focus => "Focus",
    Buckler => "Buckler",
    Targe => "Targe",
    CrestShield => "CrestShield",
    Waystone => "Waystone",
    Tablet => "Tablet",
    Relic => "Relic",
    MapFragment => "MapFragment",
    SkillGem => "Skill Gem",
    SupportGem => "Support Gem",
    MetaGem => "Meta Gem",
    UncutGem => "Uncut Gem",
    Augment => "Augment",
    Wombgift => "Wombgift",
    AssassinCoin => "AssassinCoin",
}

/// A category as the data files and the parser use it.
///
/// The data also holds categories that `ItemCategory` doesn't list (like "Unique Fragment"); they are kept as
/// plain strings that never match any comparison.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    Known(ItemCategory),
    Other(String),
}

impl Category {
    #[must_use]
    pub const fn known(&self) -> Option<ItemCategory> {
        match self {
            Self::Known(c) => Some(*c),
            Self::Other(_) => None,
        }
    }
}

impl From<ItemCategory> for Category {
    fn from(c: ItemCategory) -> Self {
        Self::Known(c)
    }
}

impl Default for Category {
    fn default() -> Self {
        Self::Other(String::new())
    }
}

impl Serialize for Category {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(c) => s.serialize_str(c.as_str()),
            Self::Other(o) => s.serialize_str(o),
        }
    }
}

impl<'de> Deserialize<'de> for Category {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let name = String::deserialize(d)?;
        Ok(ItemCategory::from_name(&name)
            .map(Category::Known)
            .unwrap_or(Self::Other(name)))
    }
}

/// `item.category === X` where `item.category` may be unset.
#[must_use]
pub fn is(category: &Option<Category>, wanted: ItemCategory) -> bool {
    matches!(category, Some(Category::Known(c)) if *c == wanted)
}

/// The known category, if the item has one.
pub fn known(category: &Option<Category>) -> Option<ItemCategory> {
    category.as_ref().and_then(Category::known)
}

use ItemCategory::{
    Amulet, Belt, BodyArmour, Boots, Bow, Buckler, Claw, CrestShield, Crossbow, Dagger, FishingRod, Flail, Focus, Gem,
    Gloves, HeistBrooch, HeistCloak, HeistGear, HeistTool, Helmet, MetaGem, OneHandedAxe, OneHandedMace,
    OneHandedSword, Ring, RuneDagger, Sceptre, Shield, SkillGem, Spear, Staff, SupportGem, Talisman, Targe, Trap,
    TwoHandedAxe, TwoHandedMace, TwoHandedSword, Wand, Warstaff,
};

#[must_use]
pub const fn is_weapon(c: ItemCategory) -> bool {
    matches!(
        c,
        FishingRod
            | Bow
            | Crossbow
            | Wand
            | OneHandedAxe
            | OneHandedMace
            | OneHandedSword
            | Claw
            | Dagger
            | RuneDagger
            | Sceptre
            | Spear
            | Flail
            | TwoHandedAxe
            | TwoHandedMace
            | TwoHandedSword
            | Staff
            | Warstaff
            | Talisman
            | Trap
    )
}

#[must_use]
pub const fn is_armour(c: ItemCategory) -> bool {
    matches!(
        c,
        BodyArmour | Boots | Gloves | Helmet | Shield | Focus | Buckler | Targe | CrestShield
    )
}

#[must_use]
pub const fn is_gem(c: ItemCategory) -> bool {
    matches!(c, Gem | SkillGem | SupportGem | MetaGem)
}

#[must_use]
pub const fn is_jewellery(c: ItemCategory) -> bool {
    matches!(c, Amulet | Belt | Ring)
}

#[must_use]
pub const fn is_heist_equipment(c: ItemCategory) -> bool {
    matches!(c, HeistTool | HeistBrooch | HeistGear | HeistCloak)
}
