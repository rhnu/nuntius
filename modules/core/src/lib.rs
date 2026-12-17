//! Rules shared by the bot, the Discord adapter and durable tasks.
pub mod diagnostics;
mod error;
mod message;
mod post;

pub use error::BotError;
pub use message::{
    DomainError, MAX_BODY_UTF16_UNITS, MAX_TTL_SECONDS, MessageLink, Ttl, excerpt, utf16_prefix,
    validate_body, validate_message,
};
pub use post::{TweetLink, TweetTranslation};
use strum::{AsRefStr, EnumString, VariantArray};

/// Module identifiers belong to configuration, independent of translated command names.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, AsRefStr, EnumString, VariantArray)]
#[strum(serialize_all = "snake_case", ascii_case_insensitive)]
pub enum Module {
    Speak,
    Latex,
    Tarot,
    Hype,
    Settings,
    Replies,
    Profile,
}

/// Closed set of embedded spreads. Stable IDs are shared by commands, assets and presentation.
#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq, AsRefStr, EnumString, VariantArray)]
#[strum(serialize_all = "kebab-case")]
pub enum Spread {
    Single,
    #[default]
    ThreeCard,
    Relationship,
    Crossroad,
    CelticCross,
}

impl Spread {
    pub const ALL: &'static [Self] = Self::VARIANTS;
}

/// The absence of a guild identifies a private conversation. Only permalinks use `@me`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Destination {
    pub guild_id: Option<u64>,
    pub channel_id: u64,
}

impl Destination {
    pub fn link(self, message_id: u64) -> String {
        let guild = self
            .guild_id
            .map_or_else(|| "@me".into(), |id| id.to_string());
        format!(
            "https://discord.com/channels/{guild}/{}/{message_id}",
            self.channel_id
        )
    }
}

/// Epoch timestamps are used for persistence and Discord timestamps only.
pub fn now() -> i64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |elapsed| {
        i64::try_from(elapsed.as_secs()).unwrap_or(i64::MAX)
    })
}
