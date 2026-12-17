//! A single HTTP client owns Discord rate limiting. The error mapper deliberately
//! excludes paths (interaction tokens) and raw response bodies (user content).
use std::{future::IntoFuture, sync::Arc, time::Duration};

use nuntius_core::BotError;
use secrecy::{ExposeSecret as _, SecretString};
use serde::de::DeserializeOwned;
use tokio::time::{Instant, timeout};
use twilight_http::{
    Client, Error, Response,
    api_error::ApiError,
    error::ErrorType,
    response::{
        DeserializeBodyError,
        marker::{EmptyBody, ListBody},
    },
};
use twilight_model::{
    channel::message::AllowedMentions,
    id::{
        Id,
        marker::{ApplicationMarker, UserMarker},
    },
};

pub(crate) const HTTP_TIMEOUT: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub(crate) struct Discord {
    client: Arc<Client>,
    pub app_id: Id<ApplicationMarker>,
    pub bot_id: Id<UserMarker>,
    pub owner: Option<u64>,
}

impl Discord {
    pub async fn connect(token: &SecretString) -> Result<Self, BotError> {
        let client = Client::builder()
            .token(token.expose_secret().to_owned())
            .default_allowed_mentions(AllowedMentions::default())
            .timeout(HTTP_TIMEOUT)
            .build();
        let app = model("get application", client.current_user_application()).await?;
        let bot_id = match app.bot {
            Some(bot) => bot.id,
            None => model("get bot identity", client.current_user()).await?.id,
        };
        let owner = app
            .team
            .map(|team| team.owner_user_id.get())
            .or_else(|| app.owner.map(|owner| owner.id.get()));
        Ok(Self {
            client: Arc::new(client),
            app_id: app.id,
            bot_id,
            owner,
        })
    }

    pub fn client(&self) -> &Client { &self.client }

    pub async fn request<T: DeserializeOwned + Unpin>(
        &self,
        op: &'static str,
        request: impl IntoFuture<Output = Result<Response<T>, Error>>,
    ) -> Result<T, BotError> {
        model(op, request).await
    }

    pub async fn list<T: DeserializeOwned + Unpin>(
        &self,
        op: &'static str,
        request: impl IntoFuture<Output = Result<Response<ListBody<T>>, Error>>,
    ) -> Result<Vec<T>, BotError> {
        bounded(op, async {
            request
                .await
                .map_err(|err| api_error(op, err))?
                .models()
                .await
                .map_err(|err| decode_error(op, &err))
        })
        .await
    }

    pub async fn empty(
        &self,
        op: &'static str,
        request: impl IntoFuture<Output = Result<Response<EmptyBody>, Error>>,
    ) -> Result<(), BotError> {
        bounded(op, async {
            request.await.map(|_| ()).map_err(|err| api_error(op, err))
        })
        .await
    }
}

async fn model<T: DeserializeOwned + Unpin>(
    op: &'static str,
    request: impl IntoFuture<Output = Result<Response<T>, Error>>,
) -> Result<T, BotError> {
    bounded(op, async {
        request
            .await
            .map_err(|err| api_error(op, err))?
            .model()
            .await
            .map_err(|err| decode_error(op, &err))
    })
    .await
}

/// Include SDK rate limiting and reading the response in one deadline.
async fn bounded<T>(
    op: &'static str,
    work: impl Future<Output = Result<T, BotError>>,
) -> Result<T, BotError> {
    let start = Instant::now();
    let result = timeout(HTTP_TIMEOUT, work).await.unwrap_or_else(|err| {
        Err(BotError::Discord {
            status: None,
            code: None,
        }
        .context(op, err))
    });
    tracing::debug!(
        op,
        elapsed_ms = start.elapsed().as_millis(),
        success = result.is_ok(),
        "Discord request finished"
    );
    result
}

fn decode_error(op: &'static str, err: &DeserializeBodyError) -> BotError {
    // The underlying JSON parser may include the offending user-supplied value.
    let reason = safe_cause(err).map_or_else(
        || anyhow::anyhow!("{err}"),
        |cause| cause.context(err.to_string()),
    );
    BotError::InvalidResponse.context(op, reason)
}

pub(crate) fn api_error(op: &'static str, err: Error) -> BotError {
    let (kind, source) = err.into_parts();
    let (status, code, description) = match &kind {
        ErrorType::Response { error, status, .. } => {
            let code = if let ApiError::General(detail) = error {
                Some(detail.code)
            } else {
                None
            };
            (Some(status.get()), code, "Discord rejected the request")
        },
        ErrorType::Unauthorized => (Some(401), None, "Discord authorization failed"),
        ErrorType::Validation
        | ErrorType::BuildingRequest
        | ErrorType::CreatingHeader { .. }
        | ErrorType::Json => (
            Some(400),
            None,
            "Discord request validation failed before dispatch",
        ),
        ErrorType::RequestCanceled => (None, None, "Discord request cancelled"),
        ErrorType::RequestTimedOut => (None, None, "Discord request deadline exceeded"),
        ErrorType::Parsing { .. } => (None, None, "unrecognized Discord error response"),
        _ => (None, None, "Discord transport failed"),
    };
    let cause = source
        .as_deref()
        .and_then(|source| safe_cause(source))
        .map_or_else(
            || anyhow::anyhow!(description),
            |cause| cause.context(description),
        );
    BotError::Discord { status, code }.context(op, cause)
}

/// Only expose structural diagnostics from SDK error chains. Both JSON errors
/// and custom I/O errors can contain untrusted data or complete webhook URLs.
pub(crate) fn safe_cause(mut error: &(dyn std::error::Error + 'static)) -> Option<anyhow::Error> {
    loop {
        if let Some(json) = error.downcast_ref::<serde_json::Error>() {
            return Some(anyhow::anyhow!(
                "JSON {:?} error at line {}, column {}",
                json.classify(),
                json.line(),
                json.column()
            ));
        }
        if let Some(io) = error.downcast_ref::<std::io::Error>() {
            let cause = io.raw_os_error().map_or_else(
                || std::io::Error::from(io.kind()),
                std::io::Error::from_raw_os_error,
            );
            return Some(cause.into());
        }
        error = error.source()?;
    }
}

#[cfg(test)]
mod tests;
