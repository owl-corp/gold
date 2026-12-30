//! The official trade site: building searches, rate limiting, search and fetch
//!.
pub mod bulk;
pub mod client;
pub mod limits;
pub mod request;

use crate::parser::meta::ItemCategory;
use serde::Deserialize;

/// The seller, as the trade API reports them.
#[derive(Deserialize)]
pub(super) struct Account {
    pub name: String,
    #[serde(rename = "lastCharacterName", default)]
    pub last_character_name: String,
    #[serde(default)]
    online: Option<Online>,
}

#[derive(Deserialize)]
struct Online {
    #[serde(default)]
    status: Option<String>,
}

impl Account {
    /// "online", "afk" or "offline"
    pub fn status(&self) -> &'static str {
        match &self.online {
            Some(o) if o.status.as_deref() == Some("afk") => "afk",
            Some(_) => "online",
            None => "offline",
        }
    }
}

/// `CATEGORY_TO_TRADE_ID`: the `PoE` 1 trade site's category option for an item category.
#[must_use]
pub const fn category_to_trade_id(c: ItemCategory) -> Option<&'static str> {
    category_to_trade_id_for(crate::Game::Poe1, c)
}

/// The trade site's category option for an item category in `game`.
#[must_use]
pub const fn category_to_trade_id_for(game: crate::Game, c: ItemCategory) -> Option<&'static str> {
    match game {
        crate::Game::Poe1 => poe1_category_to_trade_id(c),
        crate::Game::Poe2 => poe2_category_to_trade_id(c),
    }
}

const fn poe2_category_to_trade_id(c: ItemCategory) -> Option<&'static str> {
    use ItemCategory::{
        Amulet, Belt, BodyArmour, Boots, Bow, Buckler, Charm, Claw, CrestShield, Crossbow, Dagger, FishingRod, Flail,
        Flask, Focus, Gloves, Helmet, Jewel, Map, MapFragment, MetaGem, OneHandedAxe, OneHandedMace, OneHandedSword,
        Quiver, Relic, Ring, SanctumRelic, Sceptre, Shield, SkillGem, Spear, Staff, SupportGem, Tablet, Talisman,
        Targe, Trap, TwoHandedAxe, TwoHandedMace, TwoHandedSword, Wand, Warstaff, Waystone,
    };
    Some(match c {
        Map => "map",
        Waystone => "map.waystone",
        Tablet => "map.tablet",
        MapFragment => "map.fragment",
        Amulet => "accessory.amulet",
        Belt => "accessory.belt",
        Ring => "accessory.ring",
        BodyArmour => "armour.chest",
        Boots => "armour.boots",
        Gloves => "armour.gloves",
        Helmet => "armour.helmet",
        Quiver => "armour.quiver",
        Focus => "armour.focus",
        Buckler => "armour.buckler",
        Shield => "armour.towershield",
        Targe => "armour.targe",
        CrestShield => "armour.crestshield",
        Bow => "weapon.bow",
        Crossbow => "weapon.crossbow",
        Claw => "weapon.claw",
        Dagger => "weapon.dagger",
        Flail => "weapon.flail",
        Spear => "weapon.spear",
        OneHandedAxe => "weapon.oneaxe",
        OneHandedMace => "weapon.onemace",
        OneHandedSword => "weapon.onesword",
        TwoHandedAxe => "weapon.twoaxe",
        TwoHandedMace => "weapon.twomace",
        TwoHandedSword => "weapon.twosword",
        Sceptre => "weapon.sceptre",
        Staff => "weapon.staff",
        Warstaff => "weapon.warstaff",
        Wand => "weapon.wand",
        Talisman => "weapon.talisman",
        Trap => "weapon.trap",
        FishingRod => "weapon.rod",
        Flask => "flask",
        Charm => "flask.charm",
        Jewel => "jewel",
        SkillGem => "gem.activegem",
        SupportGem => "gem.supportgem",
        MetaGem => "gem.metagem",
        SanctumRelic | Relic => "sanctum.relic",
        _ => return None,
    })
}

const fn poe1_category_to_trade_id(c: ItemCategory) -> Option<&'static str> {
    use ItemCategory::{
        AbyssJewel, Amulet, Belt, BodyArmour, Boots, Bow, Charm, Chart, Claw, ClusterJewel, Dagger, FishingRod, Flask,
        Gloves, Graft, HeistBlueprint, HeistBrooch, HeistCloak, HeistContract, HeistGear, HeistTool, Helmet, Idol,
        Jewel, Map, OneHandedAxe, OneHandedMace, OneHandedSword, Quiver, Ring, RuneDagger, SanctumRelic, Sceptre,
        Shield, Staff, Tincture, Trinket, TwoHandedAxe, TwoHandedMace, TwoHandedSword, Wand, Warstaff,
    };
    Some(match c {
        Map => "map",
        AbyssJewel => "jewel.abyss",
        Amulet => "accessory.amulet",
        Belt => "accessory.belt",
        BodyArmour => "armour.chest",
        Boots => "armour.boots",
        Bow => "weapon.bow",
        Claw => "weapon.claw",
        Dagger => "weapon.dagger",
        FishingRod => "weapon.rod",
        Flask => "flask",
        Gloves => "armour.gloves",
        Helmet => "armour.helmet",
        Jewel => "jewel",
        OneHandedAxe => "weapon.oneaxe",
        OneHandedMace => "weapon.onemace",
        OneHandedSword => "weapon.onesword",
        Quiver => "armour.quiver",
        Ring => "accessory.ring",
        RuneDagger => "weapon.runedagger",
        Sceptre => "weapon.sceptre",
        Shield => "armour.shield",
        Staff => "weapon.staff",
        TwoHandedAxe => "weapon.twoaxe",
        TwoHandedMace => "weapon.twomace",
        TwoHandedSword => "weapon.twosword",
        Wand => "weapon.wand",
        Warstaff => "weapon.warstaff",
        ClusterJewel => "jewel.cluster",
        HeistBlueprint => "heistmission.blueprint",
        HeistContract => "heistmission.contract",
        HeistTool => "heistequipment.heisttool",
        HeistBrooch => "heistequipment.heistreward",
        HeistGear => "heistequipment.heistweapon",
        HeistCloak => "heistequipment.heistutility",
        Trinket => "accessory.trinket",
        SanctumRelic => "sanctum.relic",
        Tincture => "tincture",
        Charm => "azmeri.charm",
        Idol => "idol",
        Graft => "graft",
        Chart => "chart",
        _ => return None,
    })
}
