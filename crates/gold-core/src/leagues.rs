//! Trade leagues.
use crate::Game;
use anyhow::{bail, Result};
use serde::Deserialize;

/// Names of the permanent leagues.
pub const PERMANENT_SC: [&str; 1] = ["Standard"];
const PERMANENT_HC: [&str; 1] = ["Hardcore"];

#[derive(Deserialize)]
struct ApiLeague {
    id: String,
    #[serde(default)]
    event: bool,
    #[serde(default)]
    rules: Vec<ApiRule>,
}

#[derive(Deserialize)]
struct ApiRule {
    id: String,
}

#[derive(Deserialize)]
struct Trade2Leagues {
    result: Vec<Trade2League>,
}

#[derive(Deserialize)]
struct Trade2League {
    id: String,
}

/// The `PoE` 1 leagues worth trading in, in the API's order. Index 0 is Standard and
/// index 1 is the current challenge league.
pub async fn load(client: &reqwest::Client) -> Result<Vec<String>> {
    load_for(client, Game::Poe1).await
}

/// The leagues worth trading in for `game`.
pub async fn load_for(client: &reqwest::Client, game: Game) -> Result<Vec<String>> {
    match game {
        Game::Poe1 => {
            let response = client
                .get("https://www.pathofexile.com/api/leagues?type=main&realm=pc")
                .send()
                .await?;
            if !response.status().is_success() {
                bail!("leagues request failed: HTTP {}", response.status());
            }
            let leagues: Vec<ApiLeague> = response.json().await?;
            Ok(select_leagues(leagues))
        }
        Game::Poe2 => {
            let response = client
                .get("https://www.pathofexile.com/api/trade2/data/leagues")
                .send()
                .await?;
            if !response.status().is_success() {
                bail!("poe2 leagues request failed: HTTP {}", response.status());
            }
            let leagues: Trade2Leagues = response.json().await?;
            Ok(select_poe2_leagues(leagues.result))
        }
    }
}

fn select_leagues(leagues: Vec<ApiLeague>) -> Vec<String> {
    leagues
        .into_iter()
        .filter(|l| {
            !PERMANENT_HC.contains(&l.id.as_str())
                && !l
                    .rules
                    .iter()
                    .any(|r| r.id == "NoParties" || (r.id == "HardMode" && !l.event))
        })
        .map(|l| l.id)
        .collect()
}

fn select_poe2_leagues(leagues: Vec<Trade2League>) -> Vec<String> {
    leagues
        .into_iter()
        .filter(|l| !PERMANENT_HC.contains(&l.id.as_str()))
        .map(|l| l.id)
        .collect()
}

/// The league to use when none is configured, or the configured one is gone.
#[must_use]
pub fn default_league(leagues: &[String]) -> Option<&str> {
    default_league_for(leagues, Game::Poe1)
}

/// The default trade league for `game`.
#[must_use]
pub fn default_league_for(leagues: &[String], game: Game) -> Option<&str> {
    match game {
        // PoE 1: index 0 is Standard, index 1 is the challenge league.
        Game::Poe1 => leagues.get(1).or_else(|| leagues.first()).map(String::as_str),
        // PoE 2: the trade2 endpoint lists the challenge league first, then HC, then Standard.
        Game::Poe2 => leagues
            .iter()
            .find(|l| !PERMANENT_SC.contains(&l.as_str()) && !l.starts_with("HC "))
            .or_else(|| leagues.first())
            .map(String::as_str),
    }
}

/// Private leagues have no public prices.
#[must_use]
pub fn is_private(id: &str) -> bool {
    if id.contains("Ruthless") {
        return true;
    }
    // "(PL12345)" suffix
    id.strip_suffix(')')
        .and_then(|rest| rest.rsplit_once("(PL"))
        .is_some_and(|(_, digits)| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
#[expect(clippy::unwrap_used, reason = "tests")]
mod tests {
    use super::*;

    #[test]
    fn selection_and_private_leagues() {
        let json = r#"[
          {"id":"Standard","rules":[]},{"id":"Hardcore","rules":[{"id":"Hardcore"}]},
          {"id":"Solo Self-Found","rules":[{"id":"NoParties"}]},
          {"id":"Ruthless","rules":[{"id":"HardMode"}]},
          {"id":"Covens","rules":[]},{"id":"Hardcore Covens","rules":[{"id":"Hardcore"}]}]"#;
        let leagues = select_leagues(serde_json::from_str(json).unwrap());
        assert_eq!(leagues, ["Standard", "Covens", "Hardcore Covens"]);
        assert_eq!(default_league(&leagues), Some("Covens"));
        assert!(is_private("My League (PL12345)"));
        assert!(is_private("Ruthless Covens"));
        assert!(!is_private("Covens"));
    }
}
