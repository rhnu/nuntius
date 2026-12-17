use url::Url;

use crate::DomainError;

/// A user's translation preference controls only the outgoing `FixupX` suffix.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TweetTranslation {
    #[default]
    Off,
    Zh,
    ZhHk,
}

impl TweetTranslation {
    /// Parse the stable values shared by command choices and persisted settings.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTranslation`] for an unsupported value.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        match value {
            "off" => Ok(Self::Off),
            "zh" => Ok(Self::Zh),
            "zh-hk" => Ok(Self::ZhHk),
            _ => Err(DomainError::InvalidTranslation),
        }
    }

    /// Stable storage and Discord choice value, independent of UI language.
    pub fn value(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Zh => "zh",
            Self::ZhHk => "zh-hk",
        }
    }

    fn suffix(self) -> &'static str {
        match self {
            Self::Off => "",
            Self::Zh => "/zh",
            Self::ZhHk => "/zh-hk",
        }
    }
}

/// Retain only a validated post path; tracking parameters never reach delivery.
#[derive(Debug)]
pub struct TweetLink {
    path: String,
}

impl TweetLink {
    /// Accept HTTPS X and `FixupX` posts, including `/i/web/status/ID` share links.
    ///
    /// # Errors
    /// Returns [`DomainError::InvalidTweetLink`] for a different host, credentials,
    /// a custom port, a non-post path, or a missing or invalid post ID.
    pub fn parse(value: &str) -> Result<Self, DomainError> {
        let url = Url::parse(value.trim()).map_err(|_error| DomainError::InvalidTweetLink)?;
        if url.scheme() != "https"
            || !matches!(url.host_str(), Some("x.com" | "fixupx.com"))
            || !url.username().is_empty()
            || url.password().is_some()
            || url.port().is_some()
        {
            return Err(DomainError::InvalidTweetLink);
        }
        let path = url.path().strip_suffix('/').unwrap_or(url.path());
        // Saved translation preferences replace an incoming FixupX translation suffix.
        let path = if url.host_str() == Some("fixupx.com") {
            path.strip_suffix("/zh")
                .or_else(|| path.strip_suffix("/zh-hk"))
                .unwrap_or(path)
        } else {
            path
        };
        let parts: Vec<_> = path.strip_prefix('/').unwrap_or(path).split('/').collect();
        let id = match parts.as_slice() {
            [user, "status", id]
                if !user.is_empty()
                    && user
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_') =>
            {
                id
            },
            ["i", "web", "status", id] => id,
            _ => return Err(DomainError::InvalidTweetLink),
        };
        if id.is_empty()
            || !id.bytes().all(|byte| byte.is_ascii_digit())
            || !id.parse::<u64>().is_ok_and(|id| id > 0)
        {
            return Err(DomainError::InvalidTweetLink);
        }
        Ok(Self {
            path: path.to_owned(),
        })
    }

    /// Produce the public link with the user's current translation preference.
    pub fn fixup_url(&self, translation: TweetTranslation) -> String {
        format!("https://fixupx.com{}{}", self.path, translation.suffix())
    }
}

#[cfg(test)]
mod tests;
