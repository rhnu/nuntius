//! Owner-only changes to the bot account or its member profile in selected guilds.

mod images;

use std::{path::PathBuf, time::Duration};

use nuntius_application::profile::{ProfileAction, ProfileReport, ProfileScope, bounded_name};
use nuntius_core::BotError;
use nuntius_media::{
    Media, MediaPool, MediaReservation,
    download::{Downloader, ImageSource},
};
use nuntius_storage::backup::{Backups, MAX_PROFILE_IMAGE_BYTES, ProfileBackup};
use tokio::{sync::Mutex, time::Instant};
use tokio_util::sync::CancellationToken;
use twilight_http::request::AuditLogReason;
use twilight_model::{
    guild::Member,
    id::{Id, marker::UserMarker},
    user::{CurrentUser, User},
    util::ImageHash,
};

use self::images::{Asset, Banner, DataUri, Patch, default_avatar};
use crate::http::Discord;

const OPERATION_LIMIT: Duration = Duration::from_secs(120);

pub(crate) struct ProfileService {
    http: Discord,
    pool: MediaPool,
    download: Downloader,
    backups: Backups,
    stop: CancellationToken,
    lock: Mutex<()>,
}

impl ProfileService {
    pub(crate) fn new(
        http: Discord,
        pool: MediaPool,
        download: Downloader,
        directory: PathBuf,
        stop: CancellationToken,
    ) -> Self {
        Self {
            http,
            backups: Backups::new(directory, pool.budget.clone()),
            pool,
            download,
            stop,
            lock: Mutex::new(()),
        }
    }

    /// The common command policy checks the invoking user and application owner.
    #[tracing::instrument(name = "profile.change", skip_all, fields(?scope, action = ?scope.action(target)))]
    pub(crate) async fn change(
        &self,
        guild: u64,
        target: Option<u64>,
        scope: ProfileScope,
    ) -> Result<ProfileReport, BotError> {
        let _exclusive = self.lock.try_lock().map_err(|_busy| BotError::Busy)?;
        let _slot = self.pool.admit()?;
        let run = Operation {
            service: self,
            deadline: Instant::now() + OPERATION_LIMIT,
        };
        let action = scope.action(target);
        let target = target
            .map(|user| Id::new_checked(user).ok_or(BotError::UnsupportedContext))
            .transpose()?;
        let report = if scope == ProfileScope::Global {
            run.global(guild, target, action).await?
        } else {
            run.guilds(guild, target, scope, action).await?
        };
        tracing::info!(
            applied = report.applied,
            incomplete = report.failed(),
            unknown = report.unknown,
            outcome = ?report.outcome(),
            "profile operation finished"
        );
        Ok(report)
    }

    async fn joined(&self) -> Result<Vec<u64>, BotError> {
        let mut guilds = Vec::new();
        let mut after = None;
        loop {
            let mut request = self.http.client().current_user_guilds().limit(200);
            if let Some(cursor) = after {
                request = request.after(cursor);
            }
            let page = self.http.list("list bot guilds", request).await?;
            let full = page.len() == 200;
            let next = page.last().map(|guild| guild.id);
            if full && next == after {
                return Err(BotError::InvalidResponse);
            }
            guilds.extend(page.into_iter().map(|guild| guild.id.get()));
            if !full {
                return Ok(guilds);
            }
            after = next;
        }
    }

    async fn member(&self, guild: u64, user: Id<UserMarker>) -> Result<Option<Member>, BotError> {
        let request = self.http.client().guild_member(Id::new(guild), user);
        match self.http.request("look up member profile", request).await {
            Ok(member) => Ok(Some(member)),
            Err(error) if missing_member(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Prefer how the user is seen here. Only confirmed absence permits searching elsewhere.
    async fn source_member(
        &self,
        current: u64,
        joined: &[u64],
        target: Id<UserMarker>,
    ) -> Result<Option<(u64, Member)>, BotError> {
        if joined.contains(&current)
            && let Some(member) = self.member(current, target).await?
        {
            return Ok(Some((current, member)));
        }
        for &guild in joined {
            if guild != current
                && let Some(member) = self.member(guild, target).await?
                && (member.nick.is_some() || member.avatar.is_some() || member.banner.is_some())
            {
                return Ok(Some((guild, member)));
            }
        }
        Ok(None)
    }

    async fn appearance(
        &self,
        current: u64,
        joined: &[u64],
        target: Id<UserMarker>,
    ) -> Result<Patch, BotError> {
        let user: User = self
            .http
            .request("look up profile", self.http.client().user(target))
            .await?;
        let source = self.source_member(current, joined, target).await?;
        let member = source.as_ref().map(|(_, member)| member);
        let name = member
            .and_then(|member| member.nick.as_deref())
            .or(user.global_name.as_deref())
            .unwrap_or(&user.name);
        let image_url =
            |kind: Asset, member_hash: Option<ImageHash>, account_hash: Option<ImageHash>| {
                if let Some((guild, _)) = &source
                    && let Some(hash) = member_hash
                {
                    return Some(kind.url(target.get(), Some(*guild), hash));
                }
                account_hash.map(|hash| kind.url(target.get(), None, hash))
            };
        let avatar_url = image_url(Asset::Avatar, member.and_then(|m| m.avatar), user.avatar)
            .unwrap_or_else(|| default_avatar(target.get(), user.discriminator));
        let avatar = self.image_uri(&avatar_url).await?;
        let banner = match image_url(Asset::Banner, member.and_then(|m| m.banner), user.banner) {
            None => Banner::Update(None),
            Some(url) => match self.image_uri(&url).await {
                Ok(image) => Banner::Update(Some(image)),
                Err(error) if self.stop.is_cancelled() => return Err(error),
                Err(error) => {
                    tracing::warn!(error = %error.report(), "unable to copy banner, keeping existing image");
                    Banner::Keep
                },
            },
        };
        Ok(Patch {
            name: Some(bounded_name(name).to_owned()),
            avatar: Some(avatar),
            banner,
        })
    }

    async fn image_uri(&self, url: &str) -> Result<DataUri, BotError> {
        let bytes = self
            .download
            .image(ImageSource::Discord(url), MAX_PROFILE_IMAGE_BYTES)
            .await?;
        DataUri::encode(&bytes, &self.pool.budget)
    }

    async fn original_image(
        &self,
        bot: u64,
        asset: Asset,
        hash: Option<ImageHash>,
    ) -> Result<Option<Media>, BotError> {
        let Some(hash) = hash else {
            return Ok(None);
        };
        let url = asset.url(bot, None, hash);
        self.download
            .image(ImageSource::Discord(&url), MAX_PROFILE_IMAGE_BYTES)
            .await
            .map(Some)
    }

    async fn preserve_original(&self, bot: &CurrentUser) -> Result<(), BotError> {
        let id = bot.id.get();
        let original = ProfileBackup {
            username: bot.name.clone(),
            avatar: self.original_image(id, Asset::Avatar, bot.avatar).await?,
            banner: self.original_image(id, Asset::Banner, bot.banner).await?,
        };
        self.backups.save_original(id, original).await?;
        tracing::info!(bot_id = id, "saved original global profile");
        Ok(())
    }
}

fn missing_member(error: &BotError) -> bool {
    error.discord_status() == Some(404) && error.discord_code() == Some(10007)
}

/// All preparation, updates and recovery share one deadline.
struct Operation<'a> {
    service: &'a ProfileService,
    deadline: Instant,
}

impl Operation<'_> {
    async fn wait<T>(
        &self,
        work: impl Future<Output = Result<T, BotError>>,
    ) -> Result<T, BotError> {
        if !self.active() {
            return Err(BotError::Busy);
        }
        tokio::select! {
            biased;
            () = self.service.stop.cancelled() => Err(BotError::Busy),
            () = tokio::time::sleep_until(self.deadline) =>
                Err(BotError::Busy.context("profile operation", anyhow::anyhow!("deadline reached after {OPERATION_LIMIT:?}"))),
            result = work => result,
        }
    }

    fn active(&self) -> bool { !self.service.stop.is_cancelled() && Instant::now() < self.deadline }

    /// A stop during preparation must not be reported as an attempted update.
    fn prepare_upload(
        &self,
        patch: &Patch,
        report: &mut ProfileReport,
    ) -> Result<MediaReservation, BotError> {
        if !self.active() {
            return Err(BotError::Busy);
        }
        report.banner_preserved = matches!(patch.banner, Banner::Keep);
        patch.reserve_payload(&self.service.pool.budget)
    }

    /// A connection failure or cancellation after submission does not prove rejection.
    /// Never retry these requests or discard the backup after an ambiguous result.
    async fn update<T>(
        &self,
        report: &mut ProfileReport,
        guild_id: Option<u64>,
        request: impl Future<Output = Result<T, BotError>>,
    ) -> bool {
        if !self.active() {
            return false;
        }
        match self.wait(request).await {
            Ok(_) => {
                report.applied += 1;
                true
            },
            Err(error) => {
                let uncertain = !matches!(error.discord_status(), Some(400..=499));
                if uncertain {
                    report.unknown += 1;
                }
                tracing::warn!(guild_id, uncertain, error = %error.report(), "profile update not confirmed");
                false
            },
        }
    }

    async fn guilds(
        &self,
        current: u64,
        target: Option<Id<UserMarker>>,
        scope: ProfileScope,
        action: ProfileAction,
    ) -> Result<ProfileReport, BotError> {
        let service = self.service;
        let joined = self.wait(service.joined()).await?;
        let targets = scope.destinations(current, &joined);
        let mut report = ProfileReport::new(scope, action, targets.len());
        if targets.is_empty() {
            return Ok(report);
        }
        let patch = match target {
            Some(user) => {
                self.wait(service.appearance(current, &joined, user))
                    .await?
            },
            None => Patch::reset(),
        };
        let _payload = self.prepare_upload(&patch, &mut report)?;
        for &guild in targets {
            if !self.active() {
                break;
            }
            let mut request = service
                .http
                .client()
                .update_current_member(Id::new(guild))
                .nick(patch.name.as_deref())
                .avatar(patch.avatar.as_deref())
                .reason("Owner-requested bot profile change");
            if let Banner::Update(image) = &patch.banner {
                request = request.banner(image.as_deref());
            }
            self.update(
                &mut report,
                Some(guild),
                service.http.empty("update guild profile", request),
            )
            .await;
        }
        Ok(report)
    }

    async fn global(
        &self,
        current: u64,
        target: Option<Id<UserMarker>>,
        action: ProfileAction,
    ) -> Result<ProfileReport, BotError> {
        let service = self.service;
        let http = &service.http;
        let bot = self
            .wait(http.request("read current bot", http.client().current_user()))
            .await?;
        let bot_id = bot.id.get();
        let original = self.wait(service.backups.load(bot_id)).await?;
        let patch = if let Some(user) = target {
            let saved = original.is_some();
            drop(original);
            let joined = self.wait(service.joined()).await?;
            let patch = self
                .wait(service.appearance(current, &joined, user))
                .await?;
            if !saved {
                self.wait(service.preserve_original(&bot)).await?;
            }
            patch
        } else if let Some(original) = original {
            let encode = |image: &Media| DataUri::encode(image, &service.pool.budget);
            Patch {
                name: Some(original.username),
                avatar: original.avatar.as_ref().map(encode).transpose()?,
                banner: Banner::Update(original.banner.as_ref().map(encode).transpose()?),
            }
        } else {
            return Ok(ProfileReport::new(ProfileScope::Global, action, 0));
        };

        let rename = patch.name.as_deref().filter(|name| *name != bot.name);
        let mut report = ProfileReport::new(
            ProfileScope::Global,
            action,
            1 + usize::from(rename.is_some()),
        );
        let payload = self.prepare_upload(&patch, &mut report)?;
        let mut images = http
            .client()
            .update_current_user()
            .avatar(patch.avatar.as_deref());
        if let Banner::Update(image) = &patch.banner {
            images = images.banner(image.as_deref());
        }
        let images_applied = self
            .update(
                &mut report,
                None,
                http.request("update global profile images", images),
            )
            .await;
        // Discord applies separate username limits. Release all image memory
        // before waiting for a rename or a backup cleanup.
        drop((patch.avatar, patch.banner, payload));
        if images_applied && let Some(name) = rename {
            let request = http.client().update_current_user().username(name);
            report.name_pending = !self
                .update(&mut report, None, http.request("rename bot", request))
                .await;
        }
        if report.can_remove_backup() && self.active() {
            match self.wait(service.backups.remove(bot_id)).await {
                Ok(()) => report.backup_retained = false,
                Err(error) => {
                    tracing::warn!(bot_id, error = %error.report(), "profile restored, backup removal not confirmed");
                },
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests;
