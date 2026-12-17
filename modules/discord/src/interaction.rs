//! One private response lifecycle for slash commands, menus, components and modals.
use std::{sync::Arc, time::Duration};

use nuntius_application::Access;
use nuntius_core::{BotError, Destination, Module, now};
use nuntius_i18n::Locale;
use nuntius_storage::{Credential, Notice, Store};
use secrecy::{ExposeSecret as _, SecretString};
use tokio::time::{Instant, timeout_at};
use twilight_model::{
    application::{
        command::{CommandOptionChoice, CommandOptionChoiceValue},
        interaction::{Interaction, InteractionContextType, InteractionType},
    },
    channel::message::{Component, Embed, MessageFlags},
    http::interaction::{
        InteractionResponse, InteractionResponseData, InteractionResponseType as ResponseType,
    },
    id::{Id, marker::InteractionMarker},
};
use twilight_util::snowflake::Snowflake as _;

use crate::{http::Discord, upload::Upload};

pub(crate) const FEEDBACK_SECONDS: i64 = 6;
pub(crate) const SESSION_SECONDS: i64 = 600;
// The last valid click needs time for the initial Discord callback and SQLite
// write. This only postpones idle cleanup, never the session acceptance cutoff.
const CLEANUP_GRACE_SECONDS: i64 = 10;

/// A menu keeps only the values needed for a future reply, never the original
/// Discord event, extensive resolved objects, or contents of the target message.
#[derive(Clone)]
pub(crate) struct Invocation {
    pub id: Id<InteractionMarker>,
    pub user: u64,
    pub destination: Destination,
    pub locale: Locale,
    pub upload_limit: u64,
    pub installation: Option<u64>,
    pub kind: InteractionType,
    token: Arc<SecretString>,
}

impl Invocation {
    pub fn take(event: &mut Interaction, default: Locale) -> Result<Self, BotError> {
        let channel = event.channel.as_ref().ok_or(BotError::UnsupportedContext)?;
        let guild_id = event.guild_id.map(Id::get);
        if guild_id.is_none()
            && !matches!(
                event.context,
                Some(InteractionContextType::BotDm | InteractionContextType::PrivateChannel)
            )
        {
            return Err(BotError::UnsupportedContext);
        }
        Ok(Self {
            id: event.id,
            user: event.author_id().ok_or(BotError::NoPermission)?.get(),
            destination: Destination {
                guild_id,
                channel_id: channel.id.get(),
            },
            locale: event
                .locale
                .as_deref()
                .and_then(Locale::from_tag)
                .unwrap_or(default),
            upload_limit: event.attachment_size_limit,
            installation: event.authorizing_integration_owners.user.map(Id::get),
            kind: event.kind,
            token: Arc::new(SecretString::from(std::mem::take(&mut event.token))),
        })
    }

    pub fn authorize(&self, access: &Access, module: Module) -> Result<(), BotError> {
        access.authorize(
            self.user,
            module,
            self.destination.guild_id.is_none(),
            self.installation,
        )
    }

    pub fn created_at(&self) -> i64 { self.id.timestamp() / 1000 }

    pub fn credential(&self) -> Credential<'_> {
        Credential {
            token: self.token.expose_secret(),
            expires_at: self.created_at() + 900,
        }
    }
}

#[derive(Default)]
pub(crate) struct View {
    pub content: Option<String>,
    pub embeds: Vec<Embed>,
    pub components: Vec<Component>,
    pub upload: Option<Upload>,
}

impl View {
    pub fn text(content: String) -> Self {
        Self {
            content: Some(content),
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Fresh,
    // A lost response does not permit a second callback.
    Attempted,
    Editing(u64),
    Complete,
}

pub(crate) struct Responder<'a> {
    pub current: &'a Invocation,
    http: &'a Discord,
    store: &'a Store,
    state: State,
    deadline: Instant,
}

impl<'a> Responder<'a> {
    pub fn new(
        current: &'a Invocation,
        http: &'a Discord,
        store: &'a Store,
        received: Instant,
    ) -> Self {
        Self {
            current,
            http,
            store,
            state: State::Fresh,
            deadline: received + Duration::from_millis(2800),
        }
    }

    async fn callback(
        &mut self,
        kind: ResponseType,
        data: Option<InteractionResponseData>,
        next: State,
    ) -> Result<(), BotError> {
        if self.state != State::Fresh {
            return Err(BotError::InvalidResponse);
        }
        self.state = State::Attempted;
        let response = InteractionResponse { kind, data };
        let client = self.http.client().interaction(self.http.app_id);
        let request =
            client.create_response(self.current.id, self.current.credential().token, &response);
        timeout_at(
            self.deadline,
            self.http.empty("acknowledge interaction", request),
        )
        .await
        .map_err(|err| {
            BotError::Discord {
                status: None,
                code: None,
            }
            .context("interaction acknowledgment deadline", err)
        })??;
        self.state = next;
        tracing::debug!(?kind, "interaction acknowledged");
        Ok(())
    }

    pub async fn choices(&mut self, values: Vec<String>) -> Result<(), BotError> {
        let choices = values
            .into_iter()
            .map(|name| CommandOptionChoice {
                value: CommandOptionChoiceValue::String(name.clone()),
                name,
                name_localizations: None,
            })
            .collect();
        self.callback(
            ResponseType::ApplicationCommandAutocompleteResult,
            Some(InteractionResponseData {
                choices: Some(choices),
                ..Default::default()
            }),
            State::Complete,
        )
        .await
    }

    pub async fn modal(&mut self, data: InteractionResponseData) -> Result<(), BotError> {
        self.callback(ResponseType::Modal, Some(data), State::Complete)
            .await
    }

    /// Send an actual private message up front. Deferring a channel message
    /// would make the first followup inherit the private flag.
    pub async fn progress(&mut self, text: &str) -> Result<(), BotError> {
        let id = self.current.id.get();
        self.initial(View::text(text.to_owned()), State::Editing(id))
            .await?;
        self.processing(id).await;
        Ok(())
    }

    /// Acknowledge before any DB or HTTP work and edit the existing private view.
    pub async fn update(&mut self, original: u64) -> Result<(), BotError> {
        self.callback(
            ResponseType::DeferredUpdateMessage,
            None,
            State::Editing(original),
        )
        .await?;
        self.processing(original).await;
        Ok(())
    }

    // Keep one persistent deadline even if the process exits during the edit.
    // In particular a late preview confirmation may still be posting the PNG
    // when the original session expires.
    async fn processing(&self, original: u64) {
        self.cleanup(
            original,
            self.current.created_at() + SESSION_SECONDS + CLEANUP_GRACE_SECONDS,
        )
        .await;
    }

    async fn initial(&mut self, view: View, next: State) -> Result<(), BotError> {
        let data = InteractionResponseData {
            flags: Some(MessageFlags::EPHEMERAL),
            content: view.content,
            components: Some(view.components),
            embeds: Some(view.embeds),
            ..Default::default()
        };
        // Files are uploaded only after acknowledging a render operation.
        if view.upload.is_some() {
            return Err(BotError::InvalidResponse);
        }
        self.callback(ResponseType::ChannelMessageWithSource, Some(data), next)
            .await
    }

    pub async fn finish(&mut self, view: View) -> Result<(), BotError> {
        self.feedback(view, FEEDBACK_SECONDS).await
    }

    pub async fn panel(&mut self, view: View, expires: i64) -> Result<(), BotError> {
        let original = self.present(view).await?;
        self.cleanup(original, expires + CLEANUP_GRACE_SECONDS)
            .await;
        Ok(())
    }

    async fn feedback(&mut self, view: View, seconds: i64) -> Result<(), BotError> {
        let original = self.present(view).await?;
        // Time spent waiting for Discord must not reduce the reading period.
        self.cleanup(original, now() + seconds).await;
        Ok(())
    }

    async fn present(&mut self, view: View) -> Result<u64, BotError> {
        let original = match self.state {
            State::Fresh => {
                self.initial(view, State::Complete).await?;
                self.current.id.get()
            },
            State::Editing(original) => {
                self.state = State::Attempted;
                let client = self.http.client().interaction(self.http.app_id);
                let mut req = client
                    .update_response(self.current.credential().token)
                    .content(view.content.as_deref())
                    .components(Some(&view.components))
                    .embeds(Some(&view.embeds))
                    .keep_attachment_ids(&[]);
                if let Some(upload) = &view.upload {
                    req = req.attachments(&upload.files);
                }
                self.http.request("edit private response", req).await?;
                self.state = State::Complete;
                original
            },
            State::Attempted | State::Complete => return Err(BotError::InvalidResponse),
        };
        Ok(original)
    }

    async fn cleanup(&self, original: u64, at: i64) {
        if let Err(error) = self
            .store
            .save_private(original, self.current.credential(), at)
            .await
        {
            tracing::error!(
                original,
                error = %error.report(),
                "could not schedule private cleanup"
            );
        }
    }

    /// Central error boundary. Autocomplete always returns suggestions or an
    /// empty list. Only an authorized user's missed feedback may result in a DM.
    pub async fn failure(&mut self, error: &BotError, access: &Access) {
        if self.current.kind == InteractionType::ApplicationCommandAutocomplete {
            if self.state == State::Fresh
                && let Err(err) = self.choices(Vec::new()).await
            {
                tracing::warn!(error = %err.report(), "empty autocomplete response failed");
            }
            return;
        }
        let m = self.current.locale.messages();
        match self.state {
            State::Fresh | State::Editing(_) => {
                let text = m.private_error(error);
                let seconds = if matches!(
                    error.kind(),
                    BotError::LatexDiagnostic(_)
                        | BotError::DeliveryUntracked
                        | BotError::DeliveryUnknown
                ) {
                    30
                } else {
                    FEEDBACK_SECONDS
                };
                match self.feedback(View::text(text), seconds).await {
                    Ok(()) => return,
                    Err(err) => {
                        tracing::error!(error = %err.report(), "private error feedback failed");
                    },
                }
            },
            // A callback or final report can fail after the action has succeeded.
            // Only a failed attempt to display an actual operation error needs a DM.
            State::Complete | State::Attempted => return,
        }
        if access.allowed(self.current.user)
            && !matches!(
                error.kind(),
                BotError::NoPermission | BotError::ModuleDisabled | BotError::DeliveryUntracked
            )
        {
            let notice = Notice {
                id: format!("f:{}", self.current.id),
                user_id: self.current.user,
                content: m
                    .notifications_feedback_failed(m.error_summary(error))
                    .to_string(),
            };
            if let Err(err) = self.store.enqueue(&notice).await {
                tracing::error!(error = %err.report(), "could not queue missed feedback");
            }
        }
    }
}

#[cfg(test)]
mod tests;
