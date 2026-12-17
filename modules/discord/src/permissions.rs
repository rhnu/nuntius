//! Native replies use the bot's guild membership, independent of the interaction's installer.

use std::time::{Duration, Instant};

use moka::{Expiry, future::Cache, ops::compute::Op};
use nuntius_core::{BotError, Destination};
use twilight_model::{
    channel::{Channel, ChannelType, permission_overwrite::PermissionOverwrite},
    guild::Permissions,
    id::{
        Id,
        marker::{ChannelMarker, GuildMarker},
    },
};
use twilight_util::permission_calculator::PermissionCalculator;

use crate::http::Discord;

type Key = (Id<GuildMarker>, Id<ChannelMarker>);

/// A slow optional probe must leave time for delivery through the interaction.
const PROBE_LIMIT: Duration = Duration::from_secs(5);

pub(crate) struct ReplyPermissions {
    http: Discord,
    cache: Cache<Key, Access>,
}

impl ReplyPermissions {
    pub(crate) fn new(http: Discord) -> Self {
        let cache = Cache::builder()
            .max_capacity(256)
            .expire_after(Lifetime)
            .build();
        Self { http, cache }
    }

    #[tracing::instrument(
        name = "reply.permissions",
        skip_all,
        fields(guild_id = destination.guild_id, channel_id = destination.channel_id, has_images)
    )]
    pub(crate) async fn can_reply(&self, destination: Destination, has_images: bool) -> bool {
        let Some(key) = key(destination) else {
            return false;
        };
        // Lookups and revocations share Moka's per-key lock. Unrelated channels proceed
        // independently and an older probe cannot overwrite a later rejection.
        let entry = self
            .cache
            .entry(key)
            .and_compute_with(|cached| async move {
                if cached.is_some() {
                    Op::Nop
                } else {
                    Op::Put(self.refresh(key).await)
                }
            })
            .await
            .into_entry();
        let access = entry.map_or(Access::Denied, moka::Entry::into_value);
        let allowed = access.allows(has_images);
        tracing::debug!(?access, allowed, "checked native reply permissions");
        allowed
    }

    /// A known API rejection should immediately suppress another native attempt.
    pub(crate) async fn invalidate(&self, destination: Destination) {
        if let Some(key) = key(destination) {
            self.cache
                .entry(key)
                .and_upsert_with(|_| async { Access::Denied })
                .await;
            tracing::debug!(guild_id = %key.0, channel_id = %key.1, "revoked native reply access");
        }
    }

    async fn refresh(&self, key: Key) -> Access {
        let error = match tokio::time::timeout(PROBE_LIMIT, self.probe(key)).await {
            Ok(Ok(access)) => return access,
            Ok(Err(error)) => error,
            Err(error) => BotError::Busy.context("check reply permissions", error),
        };
        if matches!(error.discord_status(), Some(403 | 404)) {
            tracing::debug!(error = %error.report(), "bot cannot access reply channel");
        } else {
            tracing::warn!(error = %error.report(), "reply permission check failed, using interaction");
        }
        Access::Denied
    }

    async fn probe(&self, (guild_id, channel_id): Key) -> Result<Access, BotError> {
        let http = &self.http;
        let client = http.client();
        // A user-installed app may have no bot member here. Stop after the first
        // request in that common case.
        let member = http
            .request(
                "read bot membership",
                client.guild_member(guild_id, http.bot_id),
            )
            .await?;
        let (guild, channel) = tokio::try_join!(
            http.request("read guild permissions", client.guild(guild_id)),
            self.channel(guild_id, channel_id),
        )?;
        let kind = channel.kind;
        let source = if kind.is_thread() {
            let parent = channel.parent_id.ok_or(BotError::InvalidResponse)?;
            self.channel(guild_id, parent).await?
        } else {
            channel
        };
        let mut overwrites = source
            .permission_overwrites
            .ok_or(BotError::InvalidResponse)?;
        let everyone = guild
            .roles
            .iter()
            .find(|role| role.id == guild_id.cast())
            .ok_or(BotError::InvalidResponse)?;
        let roles: Vec<_> = guild
            .roles
            .iter()
            .filter(|role| member.roles.contains(&role.id))
            .map(|role| (role.id, role.permissions))
            .collect();
        let calculator =
            PermissionCalculator::new(guild_id, http.bot_id, everyone.permissions, &roles)
                .owner_id(guild.owner_id);
        Ok(access(calculator, kind, &mut overwrites))
    }

    async fn channel(
        &self,
        guild: Id<GuildMarker>,
        channel: Id<ChannelMarker>,
    ) -> Result<Channel, BotError> {
        let channel = self
            .http
            .request("read reply channel", self.http.client().channel(channel))
            .await?;
        // A public thread can have a forum parent. Twilight 0.18 excludes
        // GuildForum from is_guild(), so use the actual guild identifier.
        if channel.guild_id != Some(guild) {
            return Err(BotError::UnsupportedContext);
        }
        Ok(channel)
    }
}

fn key(destination: Destination) -> Option<Key> {
    Some((
        Id::new_checked(destination.guild_id?)?,
        Id::new_checked(destination.channel_id)?,
    ))
}

fn access(
    calculator: PermissionCalculator<'_>,
    kind: ChannelType,
    overwrites: &mut [PermissionOverwrite],
) -> Access {
    let mut required = Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY;
    if kind.is_thread() {
        // Threads inherit everything except SEND_MESSAGES. Leaving its denial in
        // place would also make Twilight strip ATTACH_FILES from an allowed thread.
        for overwrite in overwrites.iter_mut() {
            overwrite.deny.remove(Permissions::SEND_MESSAGES);
        }
        required |= Permissions::SEND_MESSAGES_IN_THREADS;
    } else {
        required |= Permissions::SEND_MESSAGES;
    }
    // Twilight 0.18 separates voice and chat permissions. Access to message
    // history in a voice channel also requires permission to connect.
    let chat = match kind {
        ChannelType::GuildVoice | ChannelType::GuildStageVoice => {
            if !calculator
                .clone()
                .in_channel(kind, overwrites)
                .contains(Permissions::CONNECT)
            {
                return Access::Denied;
            }
            ChannelType::GuildText
        },
        other => other,
    };
    let effective = calculator.in_channel(chat, overwrites);
    if !effective.contains(required) {
        Access::Denied
    } else if effective.contains(Permissions::ATTACH_FILES) {
        Access::Images
    } else {
        Access::Text
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    Denied,
    Text,
    Images,
}

impl Access {
    fn allows(self, has_images: bool) -> bool {
        self == Self::Images || (!has_images && self == Self::Text)
    }

    fn ttl(self) -> Duration {
        // Text-only access is also a negative answer for replies with attachments.
        Duration::from_secs(if self == Self::Images { 30 } else { 10 })
    }
}

struct Lifetime;

impl Expiry<Key, Access> for Lifetime {
    fn expire_after_create(&self, _: &Key, access: &Access, _: Instant) -> Option<Duration> {
        Some(access.ttl())
    }

    fn expire_after_update(
        &self,
        _: &Key,
        access: &Access,
        _: Instant,
        _: Option<Duration>,
    ) -> Option<Duration> {
        Some(access.ttl())
    }
}

#[cfg(test)]
mod tests;
