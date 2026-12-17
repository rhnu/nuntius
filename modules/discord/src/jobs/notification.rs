//! A lost response from opening a DM is safe to retry. A lost response from
//! posting its message is ambiguous, even with Discord's temporary nonce cache.

use nuntius_application::{
    Access,
    delivery::{Rejection, classify},
};
use nuntius_core::{BotError, now};
use nuntius_storage::{Job, Notice, Outcome, Store, is_transient};
use serde::Serialize;
use twilight_http::{request::Request, routing::Route};
use twilight_model::{
    channel::message::{AllowedMentions, MessageFlags},
    id::Id,
};

use super::failed;
use crate::http::{Discord, api_error};

const RETRIES: [i64; 2] = [5, 30];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    OpenChannel,
    Post,
}

pub(super) async fn send(
    http: &Discord,
    access: &Access,
    store: &Store,
    job: &Job,
    notice: &Notice,
) -> Outcome {
    if !access.allowed(notice.user_id) {
        tracing::warn!(notice_id = %notice.id, "recipient no longer authorized");
        return failed("recipient_unauthorized");
    }
    let attempts = job.attempts as usize;
    if attempts > RETRIES.len() {
        return failed("retry_limit");
    }
    let request = http
        .client()
        .create_private_channel(Id::new(notice.user_id));
    let channel = match http.request("open notification DM", request).await {
        Ok(channel) => channel,
        Err(error) => return on_error(notice, Stage::OpenChannel, &error, attempts),
    };
    if let Err(error) = store.begin_notice(job).await {
        tracing::warn!(
            notice_id = %notice.id,
            error = %error.report(),
            "could not claim notification"
        );
        if is_transient(&error)
            && let Some(delay) = RETRIES.get(attempts)
        {
            return Outcome::RetryAt(now() + delay);
        }
        return failed("claim_failed");
    }
    match post(http, channel.id.get(), notice).await {
        Ok(()) => Outcome::Done,
        Err(error) => on_error(notice, Stage::Post, &error, attempts),
    }
}

// Twilight's typed message builder only accepts numeric nonces and omits enforce_nonce.
#[derive(Serialize)]
struct Payload<'a> {
    nonce: &'a str,
    enforce_nonce: bool,
    content: &'a str,
    allowed_mentions: AllowedMentions,
    flags: MessageFlags,
}

async fn post(http: &Discord, channel_id: u64, notice: &Notice) -> Result<(), BotError> {
    let request = Request::builder(&Route::CreateMessage { channel_id })
        .json(&Payload {
            nonce: &notice.id,
            enforce_nonce: true,
            content: &notice.content,
            allowed_mentions: AllowedMentions::default(),
            flags: MessageFlags::SUPPRESS_EMBEDS,
        })
        .build()
        .map_err(|error| api_error("prepare notification DM", error))?;
    http.empty("send notification DM", http.client().request(request))
        .await
}

fn on_error(notice: &Notice, stage: Stage, error: &BotError, attempts: usize) -> Outcome {
    let result = decision(stage, error, attempts, now());
    match &result {
        Outcome::RetryAt(next) => {
            tracing::warn!(notice_id = %notice.id, next, error = %error.report(), "notification will retry");
        },
        Outcome::Failed { reason, .. } => {
            tracing::warn!(notice_id = %notice.id, reason, error = %error.report(), "notification stopped");
        },
        Outcome::Done => {},
    }
    result
}

fn decision(stage: Stage, error: &BotError, attempts: usize, at: i64) -> Outcome {
    if classify(error) == Rejection::Unknown {
        if stage == Stage::Post {
            return failed("unknown");
        }
    } else if error.discord_status() != Some(429) {
        return failed("discord_rejected");
    }
    match RETRIES.get(attempts) {
        Some(delay) => Outcome::RetryAt(at.saturating_add(*delay)),
        None => failed("retry_limit"),
    }
}

#[cfg(test)]
mod tests;
