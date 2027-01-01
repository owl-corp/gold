//! poe.ninja prices.
use crate::Game;
use anyhow::{bail, Result};
use serde::Deserialize;
use std::collections::HashMap;
use unicode_normalization::UnicodeNormalization;

/// poe.ninja overview type -> (namespace in our item data, url segment on poe.ninja)
const NAMESPACE_MAP: &[(&str, &str, &str)] = &[
    ("Currency", "ITEM", "currency"),
    ("Fragment", "ITEM", "fragments"),
    ("DeliriumOrb", "ITEM", "delirium-orbs"),
    ("Artifact", "ITEM", "artifacts"),
    ("BaseType", "ITEM", "base-types"),
    ("Fossil", "ITEM", "fossils"),
    ("Resonator", "ITEM", "resonators"),
    ("Incubator", "ITEM", "incubators"),
    ("Oil", "ITEM", "oils"),
    ("Vial", "ITEM", "vials"),
    ("Invitation", "ITEM", "invitations"),
    ("BlightedMap", "ITEM", "blighted-maps"),
    ("BlightRavagedMap", "ITEM", "blight-ravaged-maps"),
    ("Essence", "ITEM", "essences"),
    ("Map", "ITEM", "maps"),
    ("Tattoo", "ITEM", "tattoos"),
    ("Omen", "ITEM", "omens"),
    ("Coffin", "ITEM", "coffins"),
    ("AllflameEmber", "ITEM", "allflame-embers"),
    ("DjinnCoin", "ITEM", "djinn-coins"),
    ("Astrolabe", "ITEM", "astrolabes"),
    ("Runegraft", "ITEM", "runegrafts"),
    ("Ducat", "ITEM", "ducats"),
    ("EnshroudingCrystal", "ITEM", "enshrouding-crystals"),
    ("Corpse", "ITEM", "corpses"),
    ("Thread", "ITEM", "threads"),
    ("DivinationCard", "DIVINATION_CARD", "divination-cards"),
    ("Beast", "CAPTURED_BEAST", "beasts"),
    ("UniqueJewel", "UNIQUE", "unique-jewels"),
    ("UniqueFlask", "UNIQUE", "unique-flasks"),
    ("UniqueWeapon", "UNIQUE", "unique-weapons"),
    ("UniqueArmour", "UNIQUE", "unique-armours"),
    ("UniqueAccessory", "UNIQUE", "unique-accessories"),
    ("UniqueMap", "UNIQUE", "unique-maps"),
    ("UniqueRelic", "UNIQUE", "unique-relics"),
    ("UniqueTincture", "UNIQUE", "unique-tinctures"),
    ("SkillGem", "GEM", "skill-gems"),
];

/// `PoE` 2 poe.ninja overviews: `(type, namespace, url segment, is_exchange)`.
const POE2_OVERVIEWS: &[(&str, &str, &str, bool)] = &[
    ("Currency", "ITEM", "currency", true),
    ("Fragments", "ITEM", "fragments", true),
    ("Essences", "ITEM", "essences", true),
    ("Runes", "ITEM", "runes", true),
    ("SoulCores", "ITEM", "soul-cores", true),
    ("Ritual", "ITEM", "omens", true),
    ("Delirium", "ITEM", "liquid-emotions", true),
    ("Breach", "ITEM", "catalysts", true),
    ("Expedition", "ITEM", "expedition", true),
    ("UncutGems", "ITEM", "uncut-gems", true),
    ("LineageSupportGems", "GEM", "lineage-support-gems", true),
    ("Abyss", "ITEM", "abyssal-bones", true),
    ("Idols", "ITEM", "idols", true),
    ("Verisium", "ITEM", "verisium", true),
    ("Forgemarks", "ITEM", "forgemarks-and-bloodmarks", true),
    ("UniqueWeapons", "UNIQUE", "unique-weapons", false),
    ("UniqueArmours", "UNIQUE", "unique-armours", false),
    ("UniqueAccessories", "UNIQUE", "unique-accessories", false),
    ("UniqueFlasks", "UNIQUE", "unique-flasks", false),
    ("UniqueCharms", "UNIQUE", "unique-charms", false),
    ("UniqueJewels", "UNIQUE", "unique-jewels", false),
    ("UniqueTablets", "UNIQUE", "unique-tablets", false),
    ("UniqueSanctumRelics", "UNIQUE", "unique-relics", false),
    ("PrecursorTablets", "ITEM", "precursor-tablets", false),
];

const UPDATE_INTERVAL_SECS: u64 = 31 * 60;

enum Poe2OverviewResp {
    Exchange(Poe2ExchangeResponse),
    Stash(Poe2StashResponse),
}

impl Poe2OverviewResp {
    const fn core(&self) -> Option<&Poe2Core> {
        match self {
            Self::Exchange(r) => r.core.as_ref(),
            Self::Stash(r) => r.core.as_ref(),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct DenseInfo {
    pub name: String,
    #[serde(default)]
    pub variant: Option<String>,
    pub chaos: f64,
    #[serde(default)]
    pub graph: Vec<Option<f64>>,
    /// Exact poe.ninja URL slug when provided by the API (`PoE` 2).
    #[serde(default)]
    pub details_id: Option<String>,
}

#[derive(Deserialize)]
struct Overview {
    #[serde(rename = "type")]
    type_: String,
    #[serde(default)]
    lines: Vec<DenseInfo>,
}

#[derive(Deserialize)]
struct Response {
    #[serde(rename = "currencyOverviews", default)]
    currency: Vec<Overview>,
    #[serde(rename = "itemOverviews", default)]
    items: Vec<Overview>,
}

struct Section {
    ns: &'static str,
    url: &'static str,
    lines: Vec<DenseInfo>,
}

#[derive(Clone, Debug)]
pub struct Price {
    pub info: DenseInfo,
    pub url: String,
}

pub struct NinjaDb {
    game: Game,
    league: String,
    /// Unit abbreviation for the base currency (`"c"` for `PoE` 1, `"ex"` or `"c"` for `PoE` 2).
    core_unit: &'static str,
    /// Core currency units per Divine Orb, when known from the API (`PoE` 2).
    core_rate: Option<f64>,
    sections: Vec<Section>,
    fetched_at: std::time::Instant,
}

#[derive(Deserialize)]
struct Poe2Core {
    #[serde(default)]
    primary: Option<String>,
    #[serde(default)]
    rates: HashMap<String, f64>,
}

#[derive(Deserialize)]
struct Poe2Sparkline {
    #[serde(default)]
    data: Vec<Option<f64>>,
}

#[derive(Deserialize)]
struct Poe2ExchangeItem {
    id: String,
    name: String,
    #[serde(rename = "detailsId", default)]
    details_id: Option<String>,
}

#[derive(Deserialize)]
struct Poe2ExchangeLine {
    id: String,
    #[serde(rename = "primaryValue")]
    primary_value: f64,
    #[serde(default)]
    sparkline: Option<Poe2Sparkline>,
}

#[derive(Deserialize)]
struct Poe2ExchangeResponse {
    #[serde(default)]
    core: Option<Poe2Core>,
    #[serde(default)]
    items: Vec<Poe2ExchangeItem>,
    #[serde(default)]
    lines: Vec<Poe2ExchangeLine>,
}

#[derive(Deserialize)]
struct Poe2StashLine {
    name: String,
    #[serde(rename = "baseType", default)]
    base_type: Option<String>,
    #[serde(default)]
    variant: Option<String>,
    #[serde(rename = "detailsId", default)]
    details_id: Option<String>,
    #[serde(rename = "primaryValue")]
    primary_value: f64,
    #[serde(rename = "sparkLine", default)]
    sparkline: Option<Poe2Sparkline>,
}

#[derive(Deserialize)]
struct Poe2StashResponse {
    #[serde(default)]
    core: Option<Poe2Core>,
    #[serde(default)]
    lines: Vec<Poe2StashLine>,
}

impl NinjaDb {
    pub async fn fetch(client: &reqwest::Client, league: &str) -> Result<Self> {
        Self::fetch_for(Game::Poe1, client, league, None).await
    }

    pub async fn fetch_for(
        game: Game,
        client: &reqwest::Client,
        league: &str,
        core_currency: Option<&str>,
    ) -> Result<Self> {
        match game {
            Game::Poe1 => {
                let response = client
                    .get("https://poe.ninja/poe1/api/economy/current/dense/overviews")
                    .query(&[("league", league), ("language", "en")])
                    .send()
                    .await?;
                if !response.status().is_success() {
                    bail!("poe.ninja request failed: HTTP {}", response.status());
                }
                Self::from_json(league, &response.bytes().await?)
            }
            Game::Poe2 => Self::fetch_poe2(client, league, core_currency).await,
        }
    }

    async fn fetch_poe2(client: &reqwest::Client, league: &str, core_currency: Option<&str>) -> Result<Self> {
        let mut set = tokio::task::JoinSet::new();
        for (idx, &(kind, _, _, is_exchange)) in POE2_OVERVIEWS.iter().enumerate() {
            let client = client.clone();
            let league = league.to_string();
            let endpoint = if is_exchange {
                "https://poe.ninja/poe2/api/economy/exchange/current/overview"
            } else {
                "https://poe.ninja/poe2/api/economy/stash/current/item/overview"
            };
            set.spawn(async move {
                let resp = client
                    .get(endpoint)
                    .query(&[("league", league.as_str()), ("type", kind)])
                    .send()
                    .await
                    .ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let bytes = resp.bytes().await.ok()?;
                Some((idx, bytes))
            });
        }

        let mut raw: Vec<Option<Vec<u8>>> = vec![None; POE2_OVERVIEWS.len()];
        while let Some(res) = set.join_next().await {
            if let Ok(Some((idx, bytes))) = res {
                if let Some(slot) = raw.get_mut(idx) {
                    *slot = Some(bytes.to_vec());
                }
            }
        }
        if raw.iter().all(Option::is_none) {
            bail!("poe.ninja poe2 requests all failed");
        }
        Self::from_poe2_overviews(league, core_currency, &raw)
    }

    /// Parses `PoE` 2 overview responses indexed in `POE2_OVERVIEWS` order.
    pub fn from_poe2_overviews(league: &str, core_currency: Option<&str>, raw: &[Option<Vec<u8>>]) -> Result<Self> {
        let use_chaos = core_currency == Some("chaos");
        let rate_key = if use_chaos { "chaos" } else { "exalted" };
        let core_unit = if use_chaos { "c" } else { "ex" };

        let mut parsed_overviews: Vec<Option<Poe2OverviewResp>> = Vec::with_capacity(POE2_OVERVIEWS.len());
        let mut core_rate: Option<f64> = None;

        for (i, &(_, _, _, is_exchange)) in POE2_OVERVIEWS.iter().enumerate() {
            let bytes = raw.get(i).and_then(Option::as_deref);
            let parsed = if is_exchange {
                bytes
                    .and_then(|b| serde_json::from_slice::<Poe2ExchangeResponse>(b).ok())
                    .map(Poe2OverviewResp::Exchange)
            } else {
                bytes
                    .and_then(|b| serde_json::from_slice::<Poe2StashResponse>(b).ok())
                    .map(Poe2OverviewResp::Stash)
            };
            if core_rate.is_none() {
                core_rate = parsed
                    .as_ref()
                    .and_then(Poe2OverviewResp::core)
                    .and_then(|c| poe2_divine_rate(c, rate_key));
            }
            parsed_overviews.push(parsed);
        }

        let mut sections = Vec::new();

        for (i, &(_, ns, url, _)) in POE2_OVERVIEWS.iter().enumerate() {
            let Some(Some(overview)) = parsed_overviews.get(i) else {
                continue;
            };
            let multiplier = poe2_overview_multiplier(overview.core(), rate_key, core_rate);
            let lines = match overview {
                Poe2OverviewResp::Exchange(resp) => {
                    let by_id: HashMap<&str, &Poe2ExchangeItem> =
                        resp.items.iter().map(|it| (it.id.as_str(), it)).collect();
                    let mut out: Vec<DenseInfo> = resp
                        .lines
                        .iter()
                        .filter_map(|l| {
                            let item = by_id.get(l.id.as_str())?;
                            Some(DenseInfo {
                                name: item.name.clone(),
                                variant: None,
                                chaos: l.primary_value * multiplier,
                                graph: l.sparkline.as_ref().map_or_default(|s| s.data.clone()),
                                details_id: item.details_id.clone(),
                            })
                        })
                        .collect();
                    // Currency overview doesn't list Divine Orb as a line because it's the primary currency.
                    if url == "currency" && !out.iter().any(|l| l.name == "Divine Orb") {
                        if let Some(rate) = core_rate {
                            out.push(DenseInfo {
                                name: "Divine Orb".into(),
                                variant: None,
                                chaos: rate,
                                graph: vec![],
                                details_id: Some("divine-orb".into()),
                            });
                        }
                    }
                    out
                }
                Poe2OverviewResp::Stash(resp) => resp
                    .lines
                    .iter()
                    .map(|l| DenseInfo {
                        name: l.name.clone(),
                        variant: if ns == "UNIQUE" {
                            l.base_type.clone().filter(|b| !b.is_empty())
                        } else {
                            l.variant.clone().filter(|v| !v.is_empty())
                        },
                        chaos: l.primary_value * multiplier,
                        graph: l.sparkline.as_ref().map_or_default(|s| s.data.clone()),
                        details_id: l.details_id.clone(),
                    })
                    .collect(),
            };
            if !lines.is_empty() {
                sections.push(Section { ns, url, lines });
            }
        }

        Ok(Self {
            game: Game::Poe2,
            league: league.to_string(),
            core_unit,
            core_rate,
            sections,
            fetched_at: std::time::Instant::now(),
        })
    }

    pub fn from_json(league: &str, json: &[u8]) -> Result<Self> {
        let response: Response = serde_json::from_slice(json)?;
        // sections keep the order of the response: the currency overviews come first
        let sections = response
            .currency
            .into_iter()
            .chain(response.items)
            .filter_map(|o| {
                let (_, ns, url) = NAMESPACE_MAP.iter().find(|(t, _, _)| *t == o.type_)?;
                Some(Section {
                    ns,
                    url,
                    lines: o.lines,
                })
            })
            .collect();
        Ok(Self {
            game: Game::Poe1,
            league: league.to_string(),
            core_unit: "c",
            core_rate: None,
            sections,
            fetched_at: std::time::Instant::now(),
        })
    }

    #[must_use]
    pub const fn game(&self) -> Game {
        self.game
    }

    #[must_use]
    pub const fn core_unit(&self) -> &'static str {
        self.core_unit
    }

    #[must_use]
    pub fn core_per_unit(&self) -> &'static str {
        match self.core_unit {
            "ex" => "per ex",
            _ => "per c",
        }
    }

    #[must_use]
    pub fn league(&self) -> &str {
        &self.league
    }

    #[must_use]
    pub fn is_stale(&self) -> bool {
        self.fetched_at.elapsed().as_secs() > UPDATE_INTERVAL_SECS
    }

    fn item_url(&self, section_url: &str, info: &DenseInfo) -> String {
        let slug = info
            .details_id
            .as_deref()
            .filter(|s| !s.is_empty())
            .map_or_else(|| details_id(info), str::to_string);
        let (game_seg, league_seg) = match self.game {
            Game::Poe1 => ("poe1", league_to_url(&self.league)),
            Game::Poe2 => ("poe2", poe2_league_to_url(&self.league)),
        };
        if let Ok(mut url) = reqwest::Url::parse("https://poe.ninja") {
            let ok = url.path_segments_mut().is_ok_and(|mut segs| {
                segs.extend([game_seg, "economy", &league_seg, section_url, &slug]);
                true
            });
            if ok {
                return url.into();
            }
        }
        format!("https://poe.ninja/{game_seg}/economy/{league_seg}/{section_url}/{slug}")
    }

    /// `findPriceByQuery`: the first entry with exactly this name and variant.
    #[must_use]
    pub fn find(&self, ns: &str, name: &str, variant: Option<&str>) -> Option<Price> {
        for section in self.sections.iter().filter(|s| s.ns == ns) {
            if let Some(info) = section
                .lines
                .iter()
                .find(|l| l.name == name && l.variant.as_deref() == variant)
            {
                return Some(Price {
                    url: self.item_url(section.url, info),
                    info: info.clone(),
                });
            }
        }
        None
    }

    fn find_section(&self, ns: &str, name: &str, variant: Option<&str>) -> Option<&Section> {
        self.sections.iter().filter(|s| s.ns == ns).find(|s| {
            s.lines
                .iter()
                .any(|l| l.name == name && l.variant.as_deref() == variant)
        })
    }

    /// The poe.ninja category URL segment of the section containing this item.
    #[must_use]
    pub fn section_url(&self, ns: &str, name: &str, variant: Option<&str>) -> Option<&str> {
        self.find_section(ns, name, variant).map(|s| s.url)
    }

    /// Every entry of the section that `find` takes this one from, with its url.
    #[must_use]
    pub fn section_prices(&self, ns: &str, name: &str, variant: Option<&str>) -> Option<Vec<Price>> {
        let section = self.find_section(ns, name, variant)?;
        Some(
            section
                .lines
                .iter()
                .map(|info| Price {
                    url: self.item_url(section.url, info),
                    info: info.clone(),
                })
                .collect(),
        )
    }

    /// Mean core currency value of every entry in `ns` whose name ends with `suffix` (None if there is none).
    #[must_use]
    pub fn average_chaos_by_suffix(&self, ns: &str, suffix: &str) -> Option<f64> {
        let values: Vec<f64> = self
            .sections
            .iter()
            .filter(|s| s.ns == ns)
            .flat_map(|s| &s.lines)
            .filter(|l| l.name.ends_with(suffix))
            .map(|l| l.chaos)
            .collect();
        (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64)
    }

    /// Core currency units per Divine Orb, when poe.ninja has a believable value.
    #[must_use]
    pub fn divine_rate(&self) -> Option<f64> {
        if self.game == Game::Poe2 {
            return self.core_rate.filter(|&r| r >= 5.0);
        }
        let divine = self.find("ITEM", "Divine Orb", None)?;
        (divine.info.chaos >= 30.0).then_some(divine.info.chaos)
    }
}

fn poe2_divine_rate(core: &Poe2Core, rate_key: &str) -> Option<f64> {
    match core.primary.as_deref() {
        None | Some("divine") => core.rates.get(rate_key).copied().filter(|&r| r > 0.0),
        Some(p) if p == rate_key => core.rates.get("divine").copied().filter(|&d| d > 0.0).map(|d| 1.0 / d),
        Some(_) => {
            let to_core = core.rates.get(rate_key).copied().filter(|&r| r > 0.0)?;
            let to_div = core.rates.get("divine").copied().filter(|&d| d > 0.0)?;
            Some(to_core / to_div)
        }
    }
}

fn poe2_overview_multiplier(core: Option<&Poe2Core>, rate_key: &str, league_core_rate: Option<f64>) -> f64 {
    if let Some(c) = core {
        if c.primary.as_deref() == Some(rate_key) {
            return 1.0;
        }
        if let Some(&r) = c.rates.get(rate_key) {
            if r > 0.0 {
                return r;
            }
        }
    }
    league_core_rate.unwrap_or(1.0)
}

fn poe2_league_to_url(league: &str) -> String {
    let trimmed = league.trim();
    match trimmed {
        "Standard" => "standard".into(),
        "Hardcore" => "hardcore".into(),
        _ => {
            let normalized = trimmed
                .strip_prefix("Hardcore ")
                .map_or_else(|| trimmed.to_string(), |rest| format!("HC {rest}"));
            normalized
                .split_whitespace()
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
                .join("-")
        }
    }
}

fn league_to_url(league: &str) -> String {
    match league {
        "Standard" => "standard".into(),
        "Hardcore" => "hardcore".into(),
        _ => {
            let mut id = league.replace("Hardcore ", "").to_lowercase();
            if league.starts_with("Hardcore ") {
                id.push_str("hc");
            }
            id
        }
    }
}

fn details_id(info: &DenseInfo) -> String {
    let text = match &info.variant {
        Some(v) if !v.is_empty() => format!("{}, {}", info.name, v),
        _ => info.name.clone(),
    };
    text.nfkd()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '-' | ' '))
        .collect::<String>()
        .to_lowercase()
        .replace(' ', "-")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CurrencyValue {
    pub min: f64,
    pub max: f64,
    pub currency: Currency,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Currency {
    Chaos,
    Div,
}

/// `autoCurrency` for a single value: show it in divines when it is close to one or more.
#[must_use]
pub fn auto_currency(value: f64, xchg_rate: Option<f64>) -> CurrencyValue {
    let rate = xchg_rate.unwrap_or(9999.0);
    if value > rate * 0.94 {
        if value < rate * 1.06 {
            return CurrencyValue {
                min: 1.0,
                max: 1.0,
                currency: Currency::Div,
            };
        }
        let div = value / rate;
        return CurrencyValue {
            min: div,
            max: div,
            currency: Currency::Div,
        };
    }
    CurrencyValue {
        min: value,
        max: value,
        currency: Currency::Chaos,
    }
}

/// JavaScript's `toFixed(1)` for |v| < 10: the exact decimal value, rounded half away from
/// zero. Rust's `{:.1}` rounds exact halves to even (1.25 gives 1.2, JavaScript 1.3).
fn to_fixed_1(v: f64) -> String {
    let exact = format!("{:.60}", v.abs());
    let (int, frac) = exact.split_once('.').unwrap_or((&exact, "0"));
    let mut digits = frac.bytes().map(|b| u64::from(b.saturating_sub(b'0')));
    let mut tenths = int.parse::<u64>().unwrap_or(0) * 10 + digits.next().unwrap_or(0);
    if digits.next().unwrap_or(0) >= 5 {
        tenths += 1;
    }
    let out = format!("{}.{}", tenths / 10, tenths % 10);
    if v < 0.0 && tenths != 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// `displayRounding`
#[must_use]
pub fn display_rounding(value: f64, fraction: bool) -> String {
    if fraction && value.abs() < 1.0 {
        if value == 0.0 {
            return "0".into();
        }
        let r = format!("1\u{200A}/\u{200A}{}", display_rounding(1.0 / value, false));
        return if r == "1\u{200A}/\u{200A}1" { "1".into() } else { r };
    }
    if value.abs() < 10.0 {
        let rounded = to_fixed_1(value);
        let trimmed = rounded.strip_suffix(".0").unwrap_or(&rounded);
        return trimmed.replace('.', "\u{200A}.\u{200A}");
    }
    format!("{}", crate::js::round(value))
}

/// The price movement shown next to a trend (`deltaFromGraph` in `PriceTrend.vue`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Trend {
    pub forecast: &'static str,
    pub text: String,
}

#[must_use]
pub fn delta_from_graph(graph: &[Option<f64>]) -> Option<Trend> {
    let points: Vec<f64> = graph.iter().flatten().copied().collect();
    if points.len() < 2 {
        return None;
    }

    let tail = points.get(4..).unwrap_or_default();
    let forecast = if points.len() != 7 {
        "const"
    } else if points.iter().filter(|p| **p > 0.0).count() >= 4 || tail.iter().all(|p| *p > 0.0) {
        "up"
    } else if points.iter().filter(|p| **p < 0.0).count() >= 4 || tail.iter().all(|p| *p < 0.0) {
        "down"
    } else {
        "const"
    };

    let mean = points.iter().sum::<f64>() / points.len() as f64;
    let variance = points.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (points.len() - 1) as f64;
    let change = variance.sqrt();
    Some(Trend {
        forecast,
        text: format!("{}\u{2009}%", crate::js::round(change * 2.0)),
    })
}

#[cfg(test)]
#[expect(clippy::unwrap_used, clippy::indexing_slicing, reason = "tests")]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "currencyOverviews":[{"type":"Currency","lines":[
        {"name":"Divine Orb","chaos":150.5,"graph":[null,null,null,null,null,null,3.2]}]}],
      "itemOverviews":[{"type":"UniqueAccessory","lines":[
        {"name":"Mageblood","variant":"4 Flasks, Heavy Belt","chaos":7227,"graph":[]}]}]}"#;

    #[test]
    fn finds_exact_name_and_variant() {
        let db = NinjaDb::from_json("Covens", SAMPLE.as_bytes()).unwrap();
        let divine = db.find("ITEM", "Divine Orb", None).unwrap();
        assert_eq!(divine.info.chaos, 150.5);
        assert_eq!(divine.url, "https://poe.ninja/poe1/economy/covens/currency/divine-orb");
        assert_eq!(db.divine_rate(), Some(150.5));
        assert!(db.find("ITEM", "Divine Orb", Some("x")).is_none());
        let m = db.find("UNIQUE", "Mageblood", Some("4 Flasks, Heavy Belt")).unwrap();
        assert!(m.url.ends_with("/unique-accessories/mageblood-4-flasks-heavy-belt"));
        assert!(db.find("UNIQUE", "Mageblood", None).is_none());
    }

    #[test]
    fn thread_overview_is_mapped_and_averaged() {
        let json = r#"{"currencyOverviews":[],"itemOverviews":[{"type":"Thread","lines":[
            {"name":"Abyss Thread","chaos":1,"graph":[]},
            {"name":"Ultimatum Thread","chaos":3,"graph":[]}]}]}"#;
        let db = NinjaDb::from_json("Covens", json.as_bytes()).unwrap();
        assert!(db.find("ITEM", "Ultimatum Thread", None).is_some());
        assert_eq!(db.average_chaos_by_suffix("ITEM", " Thread"), Some(2.0));
    }

    #[test]
    fn rounds_halves_like_javascript() {
        assert_eq!(display_rounding(1.25, false), "1\u{200A}.\u{200A}3");
        assert_eq!(display_rounding(0.25, false), "0\u{200A}.\u{200A}3");
        assert_eq!(display_rounding(-0.04, false), "0");
        assert_eq!(display_rounding(8.75, false), "8\u{200A}.\u{200A}8");
    }

    #[test]
    fn currency_display() {
        assert_eq!(
            auto_currency(100.0, Some(150.0)),
            CurrencyValue {
                min: 100.0,
                max: 100.0,
                currency: Currency::Chaos
            }
        );
        assert_eq!(auto_currency(150.0, Some(150.0)).currency, Currency::Div);
        assert_eq!(auto_currency(150.0, Some(150.0)).min, 1.0);
        assert_eq!(auto_currency(300.0, Some(150.0)).min, 2.0);
        assert_eq!(display_rounding(2.54, false), "2\u{200A}.\u{200A}5");
        assert_eq!(display_rounding(42.4, false), "42");
        assert_eq!(display_rounding(0.5, true), "1\u{200A}/\u{200A}2");
    }

    #[test]
    fn league_urls() {
        assert_eq!(league_to_url("Standard"), "standard");
        assert_eq!(league_to_url("Hardcore Covens"), "covenshc");
        assert_eq!(league_to_url("Covens"), "covens");
        assert_eq!(poe2_league_to_url("Standard"), "standard");
        assert_eq!(poe2_league_to_url("Hardcore"), "hardcore");
        assert_eq!(poe2_league_to_url("Rise of the Abyssal"), "rise-of-the-abyssal");
        assert_eq!(poe2_league_to_url("HC Rise of the Abyssal"), "hc-rise-of-the-abyssal");
        assert_eq!(
            poe2_league_to_url("Hardcore Rise of the Abyssal"),
            "hc-rise-of-the-abyssal"
        );
        assert_eq!(poe2_league_to_url("SSF Rise of the Abyssal"), "ssf-rise-of-the-abyssal");
        assert_eq!(
            poe2_league_to_url("HC SSF Rise of the Abyssal"),
            "hc-ssf-rise-of-the-abyssal"
        );
    }

    #[test]
    fn poe2_section_url_stash_variants_and_core_rates() {
        let cx = br#"{
          "core": {"primary": "divine", "rates": {"exalted": 200.0, "chaos": 10.0}},
          "items": [{"id": "ex", "name": "Exalted Orb", "detailsId": "exalted-orb"}],
          "lines": [{"id": "ex", "primaryValue": 0.005}]
        }"#;
        let soul_cores = br#"{
          "core": {"primary": "exalted", "rates": {"divine": 0.005, "chaos": 0.05}},
          "items": [{"id": "sc", "name": "Atziri's Soul Core of Devotion", "detailsId": "atziris-soul-core-of-devotion"}],
          "lines": [{"id": "sc", "primaryValue": 42.0}]
        }"#;
        let uniq_flasks = br#"{
          "lines": [{"name": "Melting Maelstrom", "baseType": "Ultimate Mana Flask", "detailsId": "melting-maelstrom", "primaryValue": 2.0}]
        }"#;
        let tablets = br#"{
          "lines": [
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Normal", "detailsId": "overseer-tablet-overseer-tablet-normal", "primaryValue": 2.9},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Magic", "detailsId": "overseer-tablet-overseer-tablet-magic", "primaryValue": 0.08},
            {"name": "Overseer Tablet", "baseType": "Overseer Tablet", "variant": "Rare", "detailsId": "overseer-tablet-overseer-tablet-rare", "primaryValue": 0.03}
          ]
        }"#;

        let mut raw: Vec<Option<Vec<u8>>> = vec![None; POE2_OVERVIEWS.len()];
        raw[0] = Some(cx.to_vec()); // Currency
        raw[4] = Some(soul_cores.to_vec()); // SoulCores
        raw[18] = Some(uniq_flasks.to_vec()); // UniqueFlasks (no `core` field)
        raw[23] = Some(tablets.to_vec()); // PrecursorTablets (ns == "ITEM", no `core` field)

        let db = NinjaDb::from_poe2_overviews("Rise of the Abyssal", None, &raw).unwrap();
        assert_eq!(db.game(), Game::Poe2);
        assert_eq!(
            db.section_url("ITEM", "Atziri's Soul Core of Devotion", None),
            Some("soul-cores")
        );
        // Primary already in exalted -> no double multiplication.
        let sc = db.find("ITEM", "Atziri's Soul Core of Devotion", None).unwrap();
        assert!((sc.info.chaos - 42.0).abs() < 1e-6);

        // Stash-only overview without `core` converts using league core_rate (200.0).
        let flask = db
            .find("UNIQUE", "Melting Maelstrom", Some("Ultimate Mana Flask"))
            .unwrap();
        assert!((flask.info.chaos - 400.0).abs() < 1e-6);
        assert_eq!(
            db.section_url("UNIQUE", "Melting Maelstrom", Some("Ultimate Mana Flask")),
            Some("unique-flasks")
        );

        // PrecursorTablets preserves rarity variants from JSON instead of collapsing them.
        let normal = db.find("ITEM", "Overseer Tablet", Some("Normal")).unwrap();
        assert!((normal.info.chaos - 580.0).abs() < 1e-6);
        let magic = db.find("ITEM", "Overseer Tablet", Some("Magic")).unwrap();
        assert!((magic.info.chaos - 16.0).abs() < 1e-6);
        let rare = db.find("ITEM", "Overseer Tablet", Some("Rare")).unwrap();
        assert!((rare.info.chaos - 6.0).abs() < 1e-6);
        assert!(db.find("ITEM", "Overseer Tablet", None).is_none());
        assert!(db.find("ITEM", "Overseer Tablet", Some("Overseer Tablet")).is_none());
        assert_eq!(
            db.section_url("ITEM", "Overseer Tablet", Some("Magic")),
            Some("precursor-tablets")
        );
    }

    #[test]
    fn trend_text() {
        let t = delta_from_graph(&[None, None, None, None, None, None, Some(-17.05)]);
        assert!(t.is_none());
        let t = delta_from_graph(&[
            Some(1.0),
            Some(2.0),
            Some(3.0),
            Some(4.0),
            Some(5.0),
            Some(6.0),
            Some(7.0),
        ])
        .unwrap();
        assert_eq!(t.forecast, "up");
    }
}
