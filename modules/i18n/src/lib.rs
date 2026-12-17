//! Fluent resources are translated to typed Rust methods at compile time.
mod errors;

use fluent_static::{MessageBundle as _, message_bundle};
use nuntius_core::{Spread, Ttl, TweetTranslation};

#[message_bundle(
    resources = [
        ("../../locales/en/commands.ftl", "en"),
        ("../../locales/en/errors.ftl", "en"),
        ("../../locales/en/messages.ftl", "en"),
        ("../../locales/en/profile.ftl", "en"),
        ("../../locales/en/rendering.ftl", "en"),
        ("../../locales/zh-CN/commands.ftl", "zh-CN"),
        ("../../locales/zh-CN/errors.ftl", "zh-CN"),
        ("../../locales/zh-CN/messages.ftl", "zh-CN"),
        ("../../locales/zh-CN/profile.ftl", "zh-CN"),
        ("../../locales/zh-CN/rendering.ftl", "zh-CN"),
        ("../../locales/zh-TW/commands.ftl", "zh-TW"),
        ("../../locales/zh-TW/errors.ftl", "zh-TW"),
        ("../../locales/zh-TW/messages.ftl", "zh-TW"),
        ("../../locales/zh-TW/profile.ftl", "zh-TW"),
        ("../../locales/zh-TW/rendering.ftl", "zh-TW")
    ],
    default_language = "en"
)]
pub struct Messages;

/// Keep locale selection per interaction. Queued notifications use the saved locale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Locale {
    En,
    #[default]
    ZhCn,
    ZhTw,
}

impl Locale {
    pub const ALL: [Self; 3] = [Self::En, Self::ZhCn, Self::ZhTw];

    pub fn from_tag(tag: &str) -> Option<Self> {
        match tag {
            "zh-CN" | "zh" | "zh-Hans" => Some(Self::ZhCn),
            "zh-TW" | "zh-HK" | "zh-Hant" => Some(Self::ZhTw),
            "en" | "en-US" | "en-GB" => Some(Self::En),
            _ => None,
        }
    }

    pub const fn tag(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::ZhCn => "zh-CN",
            Self::ZhTw => "zh-TW",
        }
    }

    pub fn messages(self) -> Messages {
        let mut messages = Messages::get(self.tag()).unwrap_or_default();
        // Keep links, timestamps and Discord Markdown intact.
        messages.set_use_isolating(false);
        messages
    }

    pub fn translation(self, preference: TweetTranslation) -> String {
        let m = self.messages();
        match preference {
            TweetTranslation::Off => m.translation_off(),
            TweetTranslation::Zh => m.translation_zh(),
            TweetTranslation::ZhHk => m.translation_zh_hk(),
        }
        .to_string()
    }

    pub fn ttl(self, ttl: Ttl) -> String {
        let m = self.messages();
        if ttl == Ttl::DISABLED {
            m.status_deletion_disabled()
        } else {
            m.status_ttl_duration(ttl.seconds())
        }
        .to_string()
    }

    pub fn spread(self, spread: Spread) -> String {
        let m = self.messages();
        match spread {
            Spread::Single => m.tarot_spreads_single(),
            Spread::ThreeCard => m.tarot_spreads_three_card(),
            Spread::Relationship => m.tarot_spreads_relationship(),
            Spread::Crossroad => m.tarot_spreads_crossroad(),
            Spread::CelticCross => m.tarot_spreads_celtic_cross(),
        }
        .to_string()
    }

    /// Position IDs can describe different roles in the Celtic Cross.
    pub fn position(self, id: &str, spread: Spread) -> Option<String> {
        let m = self.messages();
        let label = match id {
            "self" if spread == Spread::CelticCross => m.tarot_positions_celtic_self(),
            "present" if spread == Spread::CelticCross => m.tarot_positions_celtic_present(),
            "focus" => m.tarot_positions_focus(),
            "past" => m.tarot_positions_past(),
            "present" => m.tarot_positions_present(),
            "future" => m.tarot_positions_future(),
            "self" => m.tarot_positions_self(),
            "other" => m.tarot_positions_other(),
            "connection" => m.tarot_positions_connection(),
            "advice" => m.tarot_positions_advice(),
            "hidden-factor" => m.tarot_positions_hidden_factor(),
            "path-a" => m.tarot_positions_path_a(),
            "context" => m.tarot_positions_context(),
            "path-b" => m.tarot_positions_path_b(),
            "challenge" => m.tarot_positions_challenge(),
            "foundation" => m.tarot_positions_foundation(),
            "goal" => m.tarot_positions_goal(),
            "near-future" => m.tarot_positions_near_future(),
            "environment" => m.tarot_positions_environment(),
            "hopes-fears" => m.tarot_positions_hopes_fears(),
            "outcome" => m.tarot_positions_outcome(),
            _ => return None,
        };
        Some(label.to_string())
    }
}

#[cfg(test)]
mod tests;
