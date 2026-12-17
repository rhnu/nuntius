//! Native messages can be deleted with the bot's identity. A followup and
//! the original private response each need their own interaction token.

use nuntius_application::delivery::{Rejection, classify};
use nuntius_core::{BotError, Destination, now};
use nuntius_i18n::Locale;
use nuntius_storage::{Job, Notice, Outcome, SavedToken};
use secrecy::ExposeSecret as _;
use tokio::time::timeout;
use twilight_model::id::Id;

use super::failed;
use crate::http::Discord;

pub(super) async fn channel(http: &Discord, job: &Job, channel: u64, message: u64) -> Outcome {
    let request = http
        .client()
        .delete_message(Id::new(channel), Id::new(message));
    let result = http.empty("delete channel message", request).await;
    outcome(job, result, i64::MAX)
}

pub(super) async fn interaction(
    http: &Discord,
    job: &Job,
    credential: &SavedToken,
    message: Option<u64>,
) -> Outcome {
    let remaining = super::until(credential.expires_at);
    if remaining.is_zero() {
        tracing::warn!(job_id = %job.id, "deletion token expired before dispatch");
        return failed("token_expired");
    }
    let token = match &credential.token {
        Ok(token) => token.expose_secret(),
        Err(error) => {
            tracing::warn!(job_id = %job.id, error = %error.report(), "invalid deletion credential");
            return failed("credential_invalid");
        },
    };
    let client = http.client().interaction(http.app_id);
    let result = timeout(remaining, async {
        if let Some(id) = message {
            let request = client.delete_followup(token, Id::new(id));
            http.empty("delete interaction followup", request).await
        } else {
            let request = client.delete_response(token);
            http.empty("delete private response", request).await
        }
    })
    .await;
    match result {
        Ok(result) => outcome(job, result, credential.expires_at),
        Err(error) => {
            tracing::warn!(job_id = %job.id, %error, "token expired during deletion");
            failed("token_expired")
        },
    }
}

fn outcome(job: &Job, result: Result<(), BotError>, expires: i64) -> Outcome {
    let Err(error) = result else {
        return Outcome::Done;
    };
    let outcome = on_error(&error, job.attempts, now(), expires);
    match &outcome {
        Outcome::Done => tracing::debug!(job_id = %job.id, "message already deleted"),
        Outcome::RetryAt(next) => {
            tracing::warn!(job_id = %job.id, next, error = %error.report(), "deletion will retry");
        },
        Outcome::Failed { reason, .. } => {
            tracing::warn!(job_id = %job.id, reason, error = %error.report(), "deletion failed");
        },
    }
    outcome
}

fn on_error(error: &BotError, attempts: u32, at: i64, expires: i64) -> Outcome {
    if error.discord_code() == Some(10008) {
        return Outcome::Done;
    }
    if at >= expires {
        return failed("token_expired");
    }
    if error.discord_status() != Some(429) && classify(error) != Rejection::Unknown {
        return failed("discord_rejected");
    }
    // DELETE is idempotent. The delay caps at 32 seconds, and an interaction
    // must still have time to issue the next request.
    let next = at.saturating_add(1_i64 << attempts.min(5));
    if next >= expires {
        failed("retry_window_expired")
    } else {
        Outcome::RetryAt(next)
    }
}

pub(super) fn notice(
    user_id: u64,
    locale: &str,
    destination: Destination,
    message: u64,
    reason: &str,
) -> Notice {
    let m = Locale::from_tag(locale).unwrap_or_default().messages();
    let explanation = match reason {
        "token_expired" => m.notifications_reasons_token_expired(),
        "credential_invalid" => m.notifications_reasons_credential_invalid(),
        "retry_window_expired" => m.notifications_reasons_retry_window_expired(),
        "discord_rejected" => m.notifications_reasons_discord_rejected(),
        _ => m.notifications_reasons_unknown(),
    };
    let failure = m.notifications_deletion_failed(&*explanation);
    let link = m.notifications_message_link(destination.link(message));
    Notice {
        id: format!("d:{message}"),
        user_id,
        content: format!("{failure}\n\n{link}"),
    }
}

#[cfg(test)]
mod tests;
