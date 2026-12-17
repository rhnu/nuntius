//! The only entry from the gateway to command and session logic.
use std::time::Duration;

use nuntius_application::personal;
use nuntius_core::BotError;
use tokio::time::{Instant, timeout};
use tracing::Instrument;
use twilight_model::{
    application::interaction::{InteractionData, InteractionType},
    gateway::payload::incoming::InteractionCreate,
};

use crate::{
    Bot,
    interaction::{Invocation, Responder},
};

impl Bot {
    pub async fn handle(
        &self,
        mut event: Box<InteractionCreate>,
        received: Instant,
        overloaded: bool,
    ) {
        let current = match Invocation::take(&mut event, self.locale) {
            Ok(value) => value,
            Err(error) => {
                tracing::warn!(
                    interaction = %event.id,
                    error = %error.report(),
                    "missing or invalid interaction context"
                );
                return;
            },
        };
        let data = event.data.take();
        // Incoming resolved messages may be large. Only retain the selected arguments.
        drop(event);
        let span = tracing::info_span!(
            "interaction",
            id = %current.id,
            user = current.user,
            channel = current.destination.channel_id,
            kind = current.kind.kind(),
            locale = current.locale.tag(),
            command = tracing::field::Empty,
            module = tracing::field::Empty
        );
        async {
            let mut responder = Responder::new(&current, &self.http, &self.store, received);
            let result = if !self.access.allowed(current.user) {
                Err(BotError::NoPermission)
            } else if overloaded {
                Err(BotError::Busy)
            } else {
                self.dispatch(&mut responder, data).await
            };
            if let Err(error) = result {
                log_failure(&error);
                responder.failure(&error, &self.access).await;
            }
            tracing::debug!(
                elapsed_ms = received.elapsed().as_millis(),
                "interaction finished"
            );
        }
        .instrument(span)
        .await;
    }

    async fn dispatch(
        &self,
        r: &mut Responder<'_>,
        data: Option<InteractionData>,
    ) -> Result<(), BotError> {
        let current = r.current;
        match data {
            Some(InteractionData::ApplicationCommand(data)) => {
                let route = self
                    .catalog
                    .find(&data, current.destination.guild_id.is_none())?;
                tracing::Span::current()
                    .record("command", route.name())
                    .record("module", route.module.as_ref());
                current.authorize(&self.access, route.module)?;
                if current.kind == InteractionType::ApplicationCommandAutocomplete {
                    let prefix = route.prefix(&data).ok_or(BotError::InvalidResponse)?;
                    let values = timeout(
                        Duration::from_millis(900),
                        personal::suggest(&self.store, current.user, prefix),
                    )
                    .await
                    .map_err(|err| BotError::Storage.context("autocomplete deadline", err))??;
                    return r.choices(values).await;
                }
                self.command(r, (route.decode)(*data)?).await
            },
            Some(InteractionData::MessageComponent(data)) => self.component(r, *data).await,
            Some(InteractionData::ModalSubmit(data)) => self.submit(r, *data).await,
            _ => Err(BotError::UnsupportedContext),
        }
    }
}

fn log_failure(error: &BotError) {
    match error.kind() {
        BotError::Input(_)
        | BotError::InvalidLatex
        | BotError::LatexDiagnostic(_)
        | BotError::LatexSize
        | BotError::NoReplies
        | BotError::InvalidTarot
        | BotError::DuplicateReply
        | BotError::ReplyMissing
        | BotError::ReplyName
        | BotError::ExpiredSession
        | BotError::WrongChannel
        | BotError::ImageType
        | BotError::ImageSize
        | BotError::ModuleDisabled
        | BotError::UnsupportedContext
        | BotError::DuplicateDelivery => {
            tracing::info!(error = %error.report(), "interaction declined");
        },
        BotError::NoPermission
        | BotError::Busy
        | BotError::LatexBusy
        | BotError::TarotBusy
        | BotError::PublicDeliveryDenied
        | BotError::ImageDownload
        | BotError::DeliveryRevoked => {
            tracing::warn!(error = %error.report(), "interaction unavailable");
        },
        _ => tracing::error!(error = %error.report(), "interaction failed"),
    }
}
