//! Public message preparation and decisions that do not require a Discord client.
use nuntius_core::{
    BotError, Destination, MessageLink, Ttl, TweetLink, TweetTranslation, validate_body,
    validate_message,
};

pub const MAX_IMAGES: usize = 10;
pub const MAX_UPLOAD_BYTES: usize = 24 * 1024 * 1024;

/// Preserve attachment priority even if excess links would have failed validation.
pub struct Images<'a> {
    pub attachments: Vec<&'a str>,
    pub links: Vec<&'a str>,
    pub discarded: usize,
}

impl<'a> Images<'a> {
    pub fn collect(attachments: impl Iterator<Item = &'a str>, links: &'a str) -> Self {
        let mut attachments = attachments.collect::<Vec<_>>();
        let mut discarded = attachments.len().saturating_sub(MAX_IMAGES);
        attachments.truncate(MAX_IMAGES);
        let mut candidates = links.split_whitespace();
        let links = candidates
            .by_ref()
            .take(MAX_IMAGES - attachments.len())
            .collect();
        discarded += candidates.count();
        Self {
            attachments,
            links,
            discarded,
        }
    }

    pub fn is_empty(&self) -> bool { self.attachments.is_empty() && self.links.is_empty() }
}

/// # Errors
/// Rejects malformed posts and content exceeding the final UTF-16 budget.
pub fn post(
    link: &str,
    comment: Option<&str>,
    spoiler: bool,
    translation: TweetTranslation,
) -> Result<String, BotError> {
    let link = TweetLink::parse(link)?.fixup_url(translation);
    let mut body = if let Some(input) = comment.filter(|s| !s.trim().is_empty()) {
        validate_body(input)?;
        let mut label = String::with_capacity(input.len());
        for c in input.replace("\r\n", "\n").chars() {
            if "\\[]*_`~|<>".contains(c) {
                label.push('\\');
            }
            label.push(if matches!(c, '\r' | '\n') { ' ' } else { c });
        }
        format!("[{label}]({link})")
    } else {
        link
    };
    if spoiler {
        body = format!("||{body}||");
    }
    validate_body(&body)?;
    Ok(body)
}

#[derive(Debug, Clone, Copy, Default)]
pub enum Reply<'a> {
    #[default]
    None,
    Link(&'a str),
    Menu(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyOutcome {
    NotRequested,
    Replied,
    Quoted,
    Unavailable,
}

#[derive(Debug, Clone, Copy)]
pub struct Report {
    pub discarded: usize,
    pub delete_at: Option<i64>,
    pub reply: ReplyOutcome,
}

/// Only a native reply can use the link option. The menu retains a target
/// even when sent through the original user interaction.
#[derive(Debug, Clone, Copy, Default)]
pub struct Plan {
    native: bool,
    target: Option<u64>,
    quoted: bool,
}

impl Plan {
    /// # Errors
    /// Rejects mismatched targets and replies that no longer fit after quoting.
    pub fn prepare(
        destination: Destination,
        reply: Reply<'_>,
        can_reply: bool,
        body: &mut String,
    ) -> Result<Self, BotError> {
        let target = match reply {
            Reply::None => return Ok(Self::default()),
            Reply::Link(_) if !can_reply => return Ok(Self::default()),
            Reply::Link(link) => {
                let target = MessageLink::parse(link)?;
                if Some(target.guild_id) != destination.guild_id
                    || target.channel_id != destination.channel_id
                {
                    return Err(BotError::WrongChannel);
                }
                target.message_id
            },
            Reply::Menu(id) if destination.guild_id.is_none() => {
                validate_body(body)?;
                let quoted = format!("> {}\n{body}", destination.link(id));
                validate_message(&quoted, false)?;
                *body = quoted;
                return Ok(Self {
                    quoted: true,
                    ..Self::default()
                });
            },
            Reply::Menu(id) => id,
        };
        Ok(Self {
            native: can_reply,
            target: Some(target),
            quoted: false,
        })
    }

    pub fn native_target(self) -> Option<u64> { self.target.filter(|_| self.native) }

    pub fn outcome(self, channel: u64, reference: Option<(u64, u64)>) -> ReplyOutcome {
        if self.quoted {
            return ReplyOutcome::Quoted;
        }
        match self.target {
            None => ReplyOutcome::NotRequested,
            Some(id) if reference == Some((channel, id)) => ReplyOutcome::Replied,
            Some(_) => ReplyOutcome::Unavailable,
        }
    }
}

/// A followup needs a usable token through both the send and the requested deletion.
pub fn token_fits(now: i64, expires_at: i64, ttl: Ttl) -> bool {
    expires_at.saturating_sub(now) > i64::from(ttl.seconds()) + 22
}

/// Only a confirmed rejection allows a second route. In particular Discord's
/// general invalid-form response says nothing about the referenced message.
#[derive(Debug, PartialEq, Eq)]
pub enum Rejection {
    MissingTarget,
    Permission,
    Other,
    Unknown,
}

pub fn classify(error: &BotError) -> Rejection {
    match (error.discord_status(), error.discord_code()) {
        (Some(404), Some(10008)) => Rejection::MissingTarget,
        (Some(403 | 404), Some(50001 | 50013 | 10003 | 10004)) => Rejection::Permission,
        (Some(400..=499), _) => Rejection::Other,
        _ => Rejection::Unknown,
    }
}
