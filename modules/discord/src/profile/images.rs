//! Discord serves guild overrides and account defaults at different CDN paths.

use std::ops::Deref;

use base64::prelude::*;
use nuntius_core::BotError;
use nuntius_media::{ByteBudget, Media, MediaReservation, download::image_suffix};
use twilight_model::util::ImageHash;

const CDN: &str = "https://cdn.discordapp.com";

#[derive(Clone, Copy)]
pub(super) enum Asset {
    Avatar,
    Banner,
}

impl Asset {
    pub(super) fn url(self, user: u64, guild: Option<u64>, hash: ImageHash) -> String {
        let extension = if hash.is_animated() { "gif" } else { "png" };
        let field = match self {
            Self::Avatar => "avatars",
            Self::Banner => "banners",
        };
        match guild {
            Some(guild) => {
                format!("{CDN}/guilds/{guild}/users/{user}/{field}/{hash}.{extension}?size=1024")
            },
            None => format!("{CDN}/{field}/{user}/{hash}.{extension}?size=1024"),
        }
    }
}

pub(super) fn default_avatar(user: u64, discriminator: u16) -> String {
    let index = if discriminator == 0 {
        (user >> 22) % 6
    } else {
        u64::from(discriminator % 5)
    };
    format!("{CDN}/embed/avatars/{index}.png")
}

/// Keep the encoded data and allocation permit together for the entire guild batch.
pub(super) struct DataUri {
    encoded: String,
    _lease: MediaReservation,
}

impl DataUri {
    pub(super) fn encode(bytes: &Media, budget: &ByteBudget) -> Result<Self, BotError> {
        let prefix = match image_suffix(bytes) {
            Some("png") => "data:image/png;base64,",
            Some("gif") => "data:image/gif;base64,",
            _ => return Err(BotError::ImageType),
        };
        let length =
            prefix.len() + base64::encoded_len(bytes.len(), true).ok_or(BotError::ImageSize)?;
        let lease = budget.try_reserve(length)?;
        let mut encoded = String::with_capacity(length);
        encoded.push_str(prefix);
        BASE64_STANDARD.encode_string(bytes, &mut encoded);
        Ok(Self {
            encoded,
            _lease: lease,
        })
    }
}

impl Deref for DataUri {
    type Target = str;

    fn deref(&self) -> &Self::Target { &self.encoded }
}

/// Keep means omit this field, while Update(None) clears an existing banner.
pub(super) enum Banner {
    Keep,
    Update(Option<DataUri>),
}

pub(super) struct Patch {
    pub name: Option<String>,
    pub avatar: Option<DataUri>,
    pub banner: Banner,
}

impl Patch {
    pub(super) fn reset() -> Self {
        Self {
            name: None,
            avatar: None,
            banner: Banner::Update(None),
        }
    }

    pub(super) fn reserve_payload(
        &self,
        budget: &ByteBudget,
    ) -> Result<MediaReservation, BotError> {
        let mut bytes = self.avatar.as_deref().map_or(0, str::len);
        if let Banner::Update(Some(image)) = &self.banner {
            bytes += image.len();
        }
        // Twilight serializes borrowed strings directly into a growing JSON Vec.
        // Account for both the old and new allocations plus the bounded escaped name.
        budget.try_reserve(3 * (bytes + 512))
    }
}

#[cfg(test)]
mod tests;
