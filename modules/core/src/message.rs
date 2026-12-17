use thiserror::Error;
use url::Url;

pub const MAX_TTL_SECONDS: u64 = 300;
pub const MAX_BODY_UTF16_UNITS: usize = 2_000;

/// Stable error categories let interaction handlers select localized feedback.
#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid TTL; use positive seconds/minutes or the bare number 0")]
    InvalidTtl,
    #[error("TTL must be between 1 and 300 seconds")]
    TtlOutOfRange,
    #[error("invalid Discord server message link")]
    InvalidMessageLink,
    #[error("invalid X post link")]
    InvalidTweetLink,
    #[error("unsupported post translation setting")]
    InvalidTranslation,
    #[error("image links must be valid HTTP or HTTPS URLs")]
    InvalidImageUrl,
    #[error("message body must not be blank")]
    EmptyBody,
    #[error("message requires a nonblank body or at least one image")]
    EmptyMessage,
    #[error("message body exceeds Discord's 2000 UTF-16-unit limit")]
    BodyTooLong,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ttl(u16);

impl Ttl {
    pub const DISABLED: Self = Self(0);

    /// Construct a bounded TTL; zero disables deletion.
    ///
    /// # Errors
    /// Returns [`DomainError::TtlOutOfRange`] above the deletion limit.
    pub fn from_seconds(seconds: u64) -> Result<Self, DomainError> {
        if seconds > MAX_TTL_SECONDS {
            return Err(DomainError::TtlOutOfRange);
        }
        Ok(Self(
            u16::try_from(seconds).map_err(|_error| DomainError::TtlOutOfRange)?,
        ))
    }

    pub fn seconds(self) -> u16 { self.0 }

    /// Parse explicit duration units; only a bare `0` disables deletion tracking.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidTtl`] for malformed input, unsupported units,
    /// zero duration components, or a component too large to parse as `u64`.
    /// Returns [`DomainError::TtlOutOfRange`] when duration arithmetic overflows
    /// or the total exceeds [`MAX_TTL_SECONDS`].
    pub fn parse(value: Option<&str>) -> Result<Self, DomainError> {
        let Some(value) = value else {
            return Ok(Self::default());
        };
        let normalized = value.trim().to_lowercase();
        if normalized == "0" {
            return Ok(Self::DISABLED);
        }
        if normalized.is_empty() {
            return Err(DomainError::InvalidTtl);
        }

        let mut remainder = normalized.as_str();
        let mut total = 0_u64;
        while !remainder.is_empty() {
            let digits_end = remainder
                .find(|character: char| !character.is_ascii_digit())
                .unwrap_or(remainder.len());
            if digits_end == 0 {
                return Err(DomainError::InvalidTtl);
            }
            let amount = remainder[..digits_end]
                .parse::<u64>()
                .map_err(|_error| DomainError::InvalidTtl)?;
            if amount == 0 {
                return Err(DomainError::InvalidTtl);
            }
            remainder = remainder[digits_end..].trim_start();
            let unit_end = remainder
                .find(|character: char| character.is_ascii_digit() || character.is_whitespace())
                .unwrap_or(remainder.len());
            let multiplier = match &remainder[..unit_end] {
                "s" | "sec" | "secs" | "second" | "seconds" | "秒" => 1,
                "m" | "min" | "mins" | "minute" | "minutes" | "分" | "分钟" | "分鐘" => 60,
                _ => return Err(DomainError::InvalidTtl),
            };
            total = amount
                .checked_mul(multiplier)
                .and_then(|seconds| total.checked_add(seconds))
                .ok_or(DomainError::TtlOutOfRange)?;
            remainder = remainder[unit_end..].trim_start();
        }
        Self::from_seconds(total)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageLink {
    pub guild_id: u64,
    pub channel_id: u64,
    pub message_id: u64,
}

impl MessageLink {
    /// Accept official server message permalinks without trusting lookalike hosts.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::InvalidMessageLink`] when the URL is malformed,
    /// lacks an official HTTPS host, includes credentials or a nondefault port,
    /// or does not contain the server message path with three nonzero `u64` IDs.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let url = Url::parse(value.trim()).map_err(|_error| DomainError::InvalidMessageLink)?;
        if url.scheme() != "https"
            || !matches!(
                url.host_str(),
                Some("discord.com" | "canary.discord.com" | "ptb.discord.com")
            )
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(DomainError::InvalidMessageLink);
        }
        let parts: Vec<_> = url
            .path_segments()
            .ok_or(DomainError::InvalidMessageLink)?
            .collect();
        let ["channels", guild, channel, message] = parts.as_slice() else {
            return Err(DomainError::InvalidMessageLink);
        };
        let parse_id = |value: &str| {
            if value.is_empty() || !value.chars().all(|character| character.is_ascii_digit()) {
                return Err(DomainError::InvalidMessageLink);
            }
            value
                .parse::<u64>()
                .ok()
                .filter(|id| *id != 0)
                .ok_or(DomainError::InvalidMessageLink)
        };
        Ok(Self {
            guild_id: parse_id(guild)?,
            channel_id: parse_id(channel)?,
            message_id: parse_id(message)?,
        })
    }
}

/// Discord counts message length in UTF-16 units, so emoji may count as two.
///
/// # Errors
///
/// Returns [`DomainError::EmptyBody`] if the body contains only whitespace, or
/// [`DomainError::BodyTooLong`] if it exceeds [`MAX_BODY_UTF16_UNITS`].
pub fn validate_body(body: &str) -> Result<(), DomainError> {
    if body.trim().is_empty() {
        return Err(DomainError::EmptyBody);
    }
    validate_message(body, false)
}

/// Permit image-only messages while retaining Discord's content length limit.
///
/// # Errors
/// Returns [`DomainError::EmptyMessage`] if neither text nor images are present,
/// or [`DomainError::BodyTooLong`] if content exceeds [`MAX_BODY_UTF16_UNITS`].
pub fn validate_message(body: &str, has_images: bool) -> Result<(), DomainError> {
    if body.trim().is_empty() && !has_images {
        return Err(DomainError::EmptyMessage);
    }
    if body.encode_utf16().count() > MAX_BODY_UTF16_UNITS {
        return Err(DomainError::BodyTooLong);
    }
    Ok(())
}

impl Default for Ttl {
    fn default() -> Self { Self(300) }
}

/// Return the longest prefix that fits Discord's length unit without splitting a character.
pub fn utf16_prefix(text: &str, mut remaining: usize) -> &str {
    for (index, character) in text.char_indices() {
        let Some(left) = remaining.checked_sub(character.len_utf16()) else {
            return &text[..index];
        };
        remaining = left;
    }
    text
}

/// Shorten private display text only when necessary. The ellipsis counts toward the limit.
pub fn excerpt(text: &str, limit: usize) -> String {
    let visible = utf16_prefix(text, limit);
    if visible.len() == text.len() || limit == 0 {
        return visible.to_owned();
    }
    format!("{}…", utf16_prefix(visible, limit - 1))
}

#[cfg(test)]
mod tests;
