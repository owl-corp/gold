//! Pure logic (MIT): no UI, no compositor code.
//!
//! The code keeps a stable structure so it can be compared line by line; these
//! lints would push it away from that.
#![expect(
    clippy::missing_errors_doc,
    reason = "internal app crates, errors are anyhow/ParseError with obvious meaning"
)]
pub mod client_strings;
pub mod data;
pub mod data_update;
pub mod http;
pub mod js;
pub mod leagues;
pub mod parser;
pub mod price_check;
pub mod stash;

/// Which Path of Exile game a dataset, search, or session belongs to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Game {
    #[default]
    Poe1,
    Poe2,
}

impl Game {
    /// Trade API path segment (`api/<seg>/...`).
    #[must_use]
    pub const fn trade_api_segment(self) -> &'static str {
        match self {
            Self::Poe1 => "trade",
            Self::Poe2 => "trade2",
        }
    }

    /// Browser URL prefix for trade searches (`<prefix>/<league>/<id>`).
    #[must_use]
    pub const fn trade_url_prefix(self) -> &'static str {
        match self {
            Self::Poe1 => "https://www.pathofexile.com/trade/search",
            Self::Poe2 => "https://www.pathofexile.com/trade2/search/poe2",
        }
    }

    /// Subdirectory inside the data directory holding `client_strings.json`, `items.ndjson`, `stats.ndjson`.
    #[must_use]
    pub const fn data_subdir(self) -> &'static str {
        match self {
            Self::Poe1 => "en",
            Self::Poe2 => "poe2/en",
        }
    }
}
