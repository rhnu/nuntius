//! Shared private views are updated in place. Modal validation uses a separate
//! response so invalid input can be edited from the original menu.
use std::time::Duration;

use nuntius_application::{delivery::Reply, personal};
use nuntius_core::{BotError, now, validate_body};
use tokio::time::timeout;
use twilight_model::application::interaction::{
    message_component::MessageComponentInteractionData, modal::ModalInteractionData,
};

use crate::{
    Bot,
    interaction::{Responder, View},
    publish::Outgoing,
    sessions::{Control, Form, Panel, Session, Verb},
    upload::Upload,
    views,
};

impl Bot {
    pub async fn show(
        &self,
        r: &mut Responder<'_>,
        session: &Session,
        view: View,
    ) -> Result<(), BotError> {
        let result = r.present(view, session.expires()).await;
        if result.is_err() {
            self.sessions.end(session);
        }
        result
    }

    pub async fn paged(&self, r: &mut Responder<'_>, panel: Panel) -> Result<(), BotError> {
        let m = r.current.locale.messages();
        r.progress(&m.status_replies_processing()).await?;
        let (index, page) = personal::page(&self.store, r.current.user, 0, panel.size()?).await?;
        if page.items.is_empty() {
            return if matches!(panel, Panel::List) {
                r.finish(View::text(m.status_list_empty().to_string()))
                    .await
            } else {
                Err(BotError::NoReplies)
            };
        }
        let mut session = self.sessions.start(r.current, panel)?;
        session.set_page(index, page.items.iter().map(|item| item.id).collect());
        let view = views::reply_page(&session, &m, &page)?;
        self.show(r, &session, view).await
    }

    pub async fn component(
        &self,
        r: &mut Responder<'_>,
        data: MessageComponentInteractionData,
    ) -> Result<(), BotError> {
        let action = Control::parse(&data.custom_id)?;
        let mut session = self.sessions.open(action, r.current, &self.access)?;
        let original = session.origin.id.get();
        tracing::debug!(original,verb=?action.verb,"component accepted");
        match action.verb {
            Verb::Cancel => {
                r.update(original).await?;
                self.sessions.end(&session);
                r.finish(View::text(
                    r.current.locale.messages().labels_cancelled().to_string(),
                ))
                .await
            },
            Verb::Send => self.confirm(r, &session).await,
            Verb::Next | Verb::Previous => self.navigate(r, &mut session, action.verb).await,
            Verb::Write if matches!(session.panel, Panel::Write { .. }) => {
                self.open_form(r, &mut session, None).await
            },
            Verb::Select => {
                let Panel::Picker { ids, .. } = &session.panel else {
                    return Err(BotError::ExpiredSession);
                };
                let [value] = data.values.as_slice() else {
                    return Err(BotError::InvalidResponse);
                };
                let id = value
                    .parse::<i64>()
                    .ok()
                    .filter(|id| ids.contains(id))
                    .ok_or(BotError::ExpiredSession)?;
                self.open_form(r, &mut session, Some(id)).await
            },
            _ => Err(BotError::ExpiredSession),
        }
    }

    async fn navigate(
        &self,
        r: &mut Responder<'_>,
        session: &mut Session,
        verb: Verb,
    ) -> Result<(), BotError> {
        let size = session.panel.size()?;
        let index = if verb == Verb::Next {
            session.page + 1
        } else {
            session.page.saturating_sub(1)
        };
        r.update(session.origin.id.get()).await?;
        let result = personal::page(&self.store, session.origin.user, index, size).await;
        let (index, page) = result.inspect_err(|_error| self.sessions.end(session))?;
        if page.items.is_empty() {
            self.sessions.end(session);
            return Err(BotError::NoReplies);
        }
        session.set_page(index, page.items.iter().map(|item| item.id).collect());
        let view = views::reply_page(session, &r.current.locale.messages(), &page)?;
        self.show(r, session, view).await
    }

    async fn open_form(
        &self,
        r: &mut Responder<'_>,
        session: &mut Session,
        item: Option<i64>,
    ) -> Result<(), BotError> {
        // Modal responses cannot be deferred. When SQLite is busy, a blank
        // duration still resolves the saved default at submission time.
        let draft = session
            .form
            .as_ref()
            .filter(|old| old.item == item)
            .map_or_default(|old| old.draft.clone());
        let default = if draft.duration.is_none() {
            match timeout(
                Duration::from_millis(800),
                self.store.settings(r.current.user),
            )
            .await
            {
                Ok(Ok(settings)) => Some(settings.ttl),
                Ok(Err(error)) => {
                    tracing::warn!(error=%error.report(),"could not prefill modal TTL");
                    None
                },
                Err(error) => {
                    tracing::warn!(%error,"modal TTL lookup timed out");
                    None
                },
            }
        } else {
            None
        };
        let form = Form {
            item,
            draft,
            nonce: rand::random(),
        };
        r.modal(views::form(
            session,
            &r.current.locale.messages(),
            &form,
            default,
        ))
        .await?;
        session.form = Some(form);
        Ok(())
    }

    async fn confirm(&self, r: &mut Responder<'_>, session: &Session) -> Result<(), BotError> {
        let Panel::Preview { png, ttl, .. } = &session.panel else {
            return Err(BotError::ExpiredSession);
        };
        // Capacity failures leave the preview and its original controls intact.
        let slot = self.pool.admit()?;
        let upload = Upload::png(
            &self.pool,
            slot,
            views::FORMULA_FILE,
            png.clone(),
            r.current.upload_limit,
        )?;
        let operation = session.origin.id.get();
        r.update(operation).await?;
        self.sessions.end(session);
        let mut message = Outgoing::text(String::new(), *ttl);
        message.upload = Some(upload);
        self.send(r, r.current, operation, message).await
    }

    pub async fn submit(
        &self,
        r: &mut Responder<'_>,
        data: ModalInteractionData,
    ) -> Result<(), BotError> {
        let action = Control::parse(&data.custom_id)?;
        if action.verb != Verb::Submit {
            return Err(BotError::ExpiredSession);
        }
        let mut session = self.sessions.open(action, r.current, &self.access)?;
        let target = session.panel.target()?;
        let form = session.form.as_mut().ok_or(BotError::ExpiredSession)?;
        form.draft = views::read_form(data)?;
        form.nonce = rand::random();
        r.progress(&r.current.locale.messages().status_processing())
            .await?;
        let user = r.current.user;
        let ttl = personal::lifetime(
            &self.store,
            user,
            form.draft
                .duration
                .as_deref()
                .filter(|s| !s.trim().is_empty()),
        )
        .await?;
        let body = match form.item {
            Some(id) => self.store.reply(user, id).await?.body,
            None => form.draft.body.clone().unwrap_or_default(),
        };
        validate_body(&body)?;
        let mut message = Outgoing::text(body, ttl);
        message.reply = Reply::Menu(target);
        let origin = &session.origin;
        let original = origin.id.get();
        let result = self.send(r, origin, original, message).await;
        // These failures occurred before claiming a public request. Preserve
        // the original prompt and the draft for another edit.
        if result.as_ref().is_err_and(|error| {
            matches!(
                error.kind(),
                BotError::Input(_) | BotError::Busy | BotError::Storage
            )
        }) {
            return result;
        }
        self.sessions.end(&session);
        if let Err(error) = self
            .store
            .save_private(original, origin.credential(), now())
            .await
        {
            tracing::warn!(original,error=%error.report(),"could not accelerate reply prompt cleanup");
        }
        result
    }
}
