//! Each send has one durable operation ID. An uncertain POST cannot be retried.
//! Both delivery routes share the same receipt, TTL and compensation logic.
use std::time::Duration;

use nuntius_application::delivery::{Plan, Rejection, Reply, Report, classify};
use nuntius_core::{BotError, Ttl, now, validate_message};
use nuntius_storage::{Credential, DeliveryIntent, DeliveryState, Notice, Store, is_transient};
use tokio_util::sync::CancellationToken;
use twilight_model::{
    channel::{
        Message,
        message::{Embed, MessageFlags},
    },
    id::Id,
};

use crate::{
    http::{Discord, HTTP_TIMEOUT},
    interaction::Invocation,
    permissions::ReplyPermissions,
    upload::Upload,
};

pub(crate) struct Outgoing<'a> {
    pub body: String,
    pub ttl: Ttl,
    pub upload: Option<Upload>,
    pub embeds: Vec<Embed>,
    pub reply: Reply<'a>,
    pub discarded: usize,
}

impl Outgoing<'_> {
    pub fn text(body: String, ttl: Ttl) -> Self {
        Self {
            body,
            ttl,
            upload: None,
            embeds: vec![],
            reply: Reply::None,
            discarded: 0,
        }
    }
}

pub(crate) struct Publisher {
    http: Discord,
    store: Store,
    permissions: ReplyPermissions,
    stop: CancellationToken,
}

struct Receipt<'a> {
    message: Message,
    credential: Option<Credential<'a>>,
}

impl Publisher {
    pub fn new(http: Discord, store: Store, stop: CancellationToken) -> Self {
        Self {
            permissions: ReplyPermissions::new(http.clone()),
            http,
            store,
            stop,
        }
    }

    #[tracing::instrument(name = "publish", skip_all, fields(operation = %origin.id))]
    pub async fn send(
        &self,
        current: &Invocation,
        origin: &Invocation,
        mut payload: Outgoing<'_>,
    ) -> Result<Report, BotError> {
        let dest = origin.destination;
        validate_message(&payload.body, payload.upload.is_some())?;
        let native = !matches!(payload.reply, Reply::None)
            && self
                .permissions
                .can_reply(dest, payload.upload.is_some())
                .await;
        let plan = Plan::prepare(dest, payload.reply, native, &mut payload.body)?;
        if self.stop.is_cancelled() {
            return Err(BotError::Busy);
        }
        let intent = DeliveryIntent {
            id: origin.id.to_string(),
            user_id: origin.user,
            guild_id: dest.guild_id,
            channel_id: dest.channel_id,
            locale: origin.locale.tag().into(),
            ttl: payload.ttl,
        };
        self.store.begin_delivery(&intent).await?;
        let sent = self.dispatch(origin, current, plan, &payload).await;
        let discarded = payload.discarded;
        // Release all upload buffers before any DB retries or cleanup requests.
        drop(payload);
        let receipt = match sent {
            Ok(receipt) => receipt,
            Err(err) => {
                let unknown = classify(&err) == Rejection::Unknown
                    && !matches!(err.kind(), BotError::Busy | BotError::ExpiredSession);
                self.mark(
                    &intent.id,
                    if unknown {
                        DeliveryState::Unknown
                    } else {
                        DeliveryState::Rejected
                    },
                )
                .await;
                if unknown {
                    return Err(BotError::DeliveryUnknown.context("send public message", err));
                }
                return Err(err);
            },
        };
        let message = &receipt.message;
        let credential = receipt.credential;
        if message
            .flags
            .is_some_and(|flags| flags.contains(MessageFlags::EPHEMERAL))
        {
            let result = self.revoke(&intent, &receipt).await;
            if let Err(error) = result {
                tracing::warn!(
                    message_id = %message.id,
                    error = %error.report(),
                    "could not remove forced private followup"
                );
            }
            return Err(BotError::PublicDeliveryDenied);
        }
        let delete_at = match self.record(&intent, message, credential).await {
            Ok(at) => at,
            Err(error) => {
                tracing::error!(
                    message_id = %message.id,
                    error = %error.report(),
                    "could not persist public receipt, attempting immediate removal"
                );
                if let Err(err) = self.revoke(&intent, &receipt).await {
                    self.notify_untracked(origin, message.id.get()).await;
                    return Err(
                        BotError::DeliveryUntracked.context("revoke untracked message", err)
                    );
                }
                return Err(BotError::DeliveryRevoked);
            },
        };
        let reference = message
            .reference
            .as_ref()
            .and_then(|r| Some((r.channel_id?.get(), r.message_id?.get())));
        let reply = plan.outcome(dest.channel_id, reference);
        tracing::info!(
            message_id = %message.id,
            native = credential.is_none(),
            ?reply,
            delete_at,
            discarded,
            "public message recorded"
        );
        Ok(Report {
            reply,
            delete_at,
            discarded,
        })
    }

    async fn dispatch<'a>(
        &self,
        origin: &'a Invocation,
        current: &'a Invocation,
        plan: Plan,
        payload: &Outgoing<'_>,
    ) -> Result<Receipt<'a>, BotError> {
        let dest = origin.destination;
        if self.stop.is_cancelled() {
            return Err(BotError::Busy);
        }
        if let Some(target) = plan.native_target() {
            let mut request = self
                .http
                .client()
                .create_message(Id::new(dest.channel_id))
                .reply(Id::new(target))
                // Discord can send the same request as an ordinary message
                // if the referenced message disappeared during preparation.
                .fail_if_not_exists(false);
            if !payload.body.is_empty() {
                request = request.content(&payload.body);
            }
            if let Some(upload) = &payload.upload {
                request = request.attachments(&upload.files);
            }
            if !payload.embeds.is_empty() {
                request = request.embeds(&payload.embeds);
            }
            match self.http.request("create native reply", request).await {
                Ok(message) => {
                    return Ok(Receipt {
                        message,
                        credential: None,
                    });
                },
                Err(err) => {
                    match classify(&err) {
                        Rejection::Permission => self.permissions.invalidate(dest).await,
                        Rejection::MissingTarget => {},
                        Rejection::Other | Rejection::Unknown => return Err(err),
                    }
                    tracing::info!(
                        error = %err.report(),
                        "native reply rejected, using original interaction"
                    );
                },
            }
        }
        if self.stop.is_cancelled() {
            return Err(BotError::Busy);
        }
        let menu = matches!(payload.reply, Reply::Menu(_)).then(|| origin.credential());
        let token = followup_credential(menu, current.credential(), now(), payload.ttl)?;
        let client = self.http.client().interaction(self.http.app_id);
        let mut request = client.create_followup(token.token);
        if !payload.body.is_empty() {
            request = request.content(&payload.body);
        }
        if let Some(upload) = &payload.upload {
            request = request.attachments(&upload.files);
        }
        if !payload.embeds.is_empty() {
            request = request.embeds(&payload.embeds);
        }
        let message = self.http.request("create public followup", request).await?;
        Ok(Receipt {
            message,
            credential: Some(token),
        })
    }

    async fn record(
        &self,
        intent: &DeliveryIntent,
        message: &Message,
        token: Option<Credential<'_>>,
    ) -> Result<Option<i64>, BotError> {
        let sent_at = receipt_time(message.timestamp.as_micros());
        let due = (intent.ttl != Ttl::DISABLED).then(|| sent_at + i64::from(intent.ttl.seconds()));
        for attempt in 1..=3 {
            let result = self
                .store
                .record_delivery(&intent.id, message.id.get(), sent_at, due, token)
                .await;
            match result {
                Ok(()) => return Ok(due),
                Err(error) if attempt < 3 && is_transient(&error) => {
                    tracing::warn!(
                        attempt,
                        error = %error.report(),
                        "retrying receipt transaction"
                    );
                    tokio::time::sleep(Duration::from_millis(150 * attempt)).await;
                },
                Err(error) => return Err(error),
            }
        }
        unreachable!("the final attempt always returns")
    }

    async fn mark(&self, id: &str, state: DeliveryState) {
        if let Err(error) = self.store.set_delivery_state(id, state).await {
            tracing::error!(error = %error.report(), "failed to save delivery outcome");
        }
    }

    async fn revoke(&self, intent: &DeliveryIntent, receipt: &Receipt<'_>) -> Result<(), BotError> {
        let message = &receipt.message;
        let result = if let Some(credential) = receipt.credential {
            let client = self.http.client().interaction(self.http.app_id);
            self.http
                .empty(
                    "revoke followup",
                    client.delete_followup(credential.token, message.id),
                )
                .await
        } else {
            self.http
                .empty(
                    "revoke native reply",
                    self.http
                        .client()
                        .delete_message(message.channel_id, message.id),
                )
                .await
        };
        if let Err(error) = result
            && error.discord_code() != Some(10008)
        {
            self.mark(&intent.id, DeliveryState::Unknown).await;
            return Err(error);
        }
        self.mark(&intent.id, DeliveryState::Compensated).await;
        Ok(())
    }

    async fn notify_untracked(&self, origin: &Invocation, message: u64) {
        let m = origin.locale.messages();
        let link = m.notifications_message_link(origin.destination.link(message));
        let notice = Notice {
            id: format!("d:{message}"),
            user_id: origin.user,
            content: format!("{}\n{link}", m.notifications_delivery_untracked()),
        };
        if let Err(error) = self.store.enqueue(&notice).await {
            tracing::error!(
                message_id = message,
                error = %error.report(),
                "could not enqueue manual deletion notice"
            );
        }
    }
}

/// Keep a menu's association if the token can cover the whole request, TTL
/// and two seconds for timestamp rounding. Otherwise use the newer interaction.
fn followup_credential<'a>(
    menu: Option<Credential<'a>>,
    current: Credential<'a>,
    at: i64,
    ttl: Ttl,
) -> Result<Credential<'a>, BotError> {
    let required_until = at + HTTP_TIMEOUT.as_secs().cast_signed() + i64::from(ttl.seconds()) + 2;
    menu.into_iter()
        .chain([current])
        .find(|credential| credential.expires_at > required_until)
        .ok_or(BotError::ExpiredSession)
}

/// Discord supplies fractional seconds. Rounding down would delete early.
fn receipt_time(micros: i64) -> i64 {
    micros.div_euclid(1_000_000) + i64::from(micros.rem_euclid(1_000_000) != 0)
}

#[cfg(test)]
mod tests;
