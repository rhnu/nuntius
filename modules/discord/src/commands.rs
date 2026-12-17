use nuntius_application::{
    delivery::{self, Images, Reply},
    personal::{self, Edit},
};
use nuntius_core::{BotError, Spread, Ttl, TweetTranslation, validate_message};

use crate::{
    Bot,
    catalog::{
        self, Action,
        model::{Draw, Hype, Latex, Mimic, Replies, Settings, Speak, Tarot},
    },
    interaction::{Invocation, Responder, View},
    publish::Outgoing,
    sessions::Panel,
    upload::Upload,
    views,
};

impl Bot {
    pub async fn command(&self, r: &mut Responder<'_>, action: Action) -> Result<(), BotError> {
        match action {
            Action::Speak(input) => self.speak(r, input).await,
            Action::Hype(input) => self.hype(r, input).await,
            Action::Latex(input) => self.formula(r, input).await,
            Action::Tarot(Tarot::Draw(input)) => self.draw(r, input).await,
            Action::Settings(input) => self.settings(r, input).await,
            Action::Replies(input) => self.replies(r, input).await,
            Action::Mimic(input) => self.mimic(r, input).await,
            Action::Menu { target, quick } => {
                if quick {
                    self.paged(
                        r,
                        Panel::Picker {
                            target,
                            ids: vec![],
                        },
                    )
                    .await
                } else {
                    let session = self.sessions.start(r.current, Panel::Write { target })?;
                    let view = views::prompt(&session, &r.current.locale.messages());
                    self.show(r, &session, view).await
                }
            },
        }
    }

    /// Send once, then independently edit the private interaction. A failed
    /// report never triggers another call to the publisher.
    pub async fn send(
        &self,
        r: &mut Responder<'_>,
        origin: &Invocation,
        message: Outgoing<'_>,
    ) -> Result<(), BotError> {
        let report = self.publisher.send(r.current, origin, message).await?;
        r.finish(views::report(&r.current.locale.messages(), report))
            .await
    }

    async fn speak(&self, r: &mut Responder<'_>, mut input: Box<Speak>) -> Result<(), BotError> {
        let current = r.current;
        let attachments = [&input.image1, &input.image2, &input.image3, &input.image4];
        let mut declared = 0_u64;
        for file in attachments.into_iter().flatten() {
            if file
                .content_type
                .as_deref()
                .is_some_and(|value| !value.starts_with("image/"))
            {
                return Err(BotError::ImageType);
            }
            declared = declared.saturating_add(file.size);
            if file.size > current.upload_limit || declared > delivery::MAX_UPLOAD_BYTES as u64 {
                return Err(BotError::ImageSize);
            }
        }
        let images = Images::collect(
            attachments.into_iter().flatten().map(|a| a.url.as_str()),
            input.image_links.as_deref().unwrap_or_default(),
        );
        let body = input.body.take().unwrap_or_default();
        validate_message(&body, !images.is_empty())?;
        r.progress(&current.locale.messages().status_processing())
            .await?;
        let ttl = personal::lifetime(&self.store, current.user, input.ttl.as_deref()).await?;
        let mut message = Outgoing::text(body, ttl);
        message.reply = input.reply.as_deref().map_or(Reply::None, Reply::Link);
        message.discarded = images.discarded;
        message.upload =
            Upload::images(&self.pool, &self.download, images, current.upload_limit).await?;
        self.send(r, current, message).await
    }

    async fn hype(&self, r: &mut Responder<'_>, input: Hype) -> Result<(), BotError> {
        let current = r.current;
        r.progress(&current.locale.messages().status_processing())
            .await?;
        let settings = self.store.settings(current.user).await?;
        let ttl = match input.ttl.as_deref() {
            Some(value) => Ttl::parse(Some(value))?,
            None => settings.ttl,
        };
        let body = delivery::post(
            &input.link,
            input.comment.as_deref(),
            input.spoiler.unwrap_or(false),
            settings.translation,
        )?;
        self.send(r, current, Outgoing::text(body, ttl)).await
    }

    async fn formula(&self, r: &mut Responder<'_>, input: Latex) -> Result<(), BotError> {
        let service = self.latex.as_ref().ok_or(BotError::ModuleDisabled)?;
        let current = r.current;
        let m = current.locale.messages();
        r.progress(&m.status_latex_rendering()).await?;
        let ttl = personal::lifetime(&self.store, current.user, input.ttl.as_deref()).await?;
        let slot = self.pool.admit()?;
        let png = service.render(input.formula, current.upload_limit).await?;
        let panel = self.sessions.preview(png.clone(), ttl)?;
        let upload = Upload::png(
            &self.pool,
            slot,
            views::FORMULA_FILE,
            png,
            current.upload_limit,
        )?;
        let session = self.sessions.start(current, panel)?;
        let view = views::preview(&session, &m, ttl, upload);
        self.show(r, &session, view).await
    }

    async fn draw(&self, r: &mut Responder<'_>, input: Draw) -> Result<(), BotError> {
        let service = self.tarot.as_ref().ok_or(BotError::ModuleDisabled)?;
        let current = r.current;
        if input.deck.as_deref().is_some_and(|deck| deck != "waite") {
            return Err(BotError::InvalidTarot);
        }
        let spread = input
            .spread
            .as_deref()
            .map(str::parse::<Spread>)
            .transpose()
            .map_err(|err| BotError::InvalidTarot.context("decode spread", err))?
            .unwrap_or_default();
        let m = current.locale.messages();
        r.progress(&m.status_tarot_drawing()).await?;
        let ttl = personal::lifetime(&self.store, current.user, input.ttl.as_deref()).await?;
        let slot = self.pool.admit()?;
        let draw = service
            .draw(spread, current.locale, current.upload_limit)
            .await?;
        let mut message = Outgoing::text(String::new(), ttl);
        message.embeds.push(views::tarot(&m, &draw));
        message.upload = Some(Upload::png(
            &self.pool,
            slot,
            views::TAROT_FILE,
            draw.png,
            current.upload_limit,
        )?);
        self.send(r, current, message).await
    }

    async fn settings(&self, r: &mut Responder<'_>, input: Settings) -> Result<(), BotError> {
        let current = r.current;
        let m = current.locale.messages();
        r.progress(&m.status_settings_processing()).await?;
        let user = current.user;
        let text = match input {
            Settings::Translation(input) => {
                if let Some(value) = input.suffix {
                    let translation = TweetTranslation::parse(&value)?;
                    self.store.set_translation(user, translation).await?;
                    tracing::info!("translation preference saved");
                    m.status_translation_saved(current.locale.translation(translation))
                } else {
                    let settings = self.store.settings(user).await?;
                    m.status_translation_current(current.locale.translation(settings.translation))
                }
            },
            Settings::DefaultTtl(input) => {
                if let Some(value) = input.duration {
                    let ttl = Ttl::parse(Some(&value))?;
                    self.store.set_default_ttl(user, ttl).await?;
                    tracing::info!("default TTL saved");
                    m.status_default_ttl_saved(current.locale.ttl(ttl))
                } else {
                    let settings = self.store.settings(user).await?;
                    m.status_default_ttl_current(current.locale.ttl(settings.ttl))
                }
            },
        };
        r.finish(View::text(text.to_string())).await
    }

    async fn replies(&self, r: &mut Responder<'_>, input: Replies) -> Result<(), BotError> {
        let m = r.current.locale.messages();
        let (name, edit, result) = match &input {
            Replies::Add(item) => (&item.name, Edit::Add(&item.body), m.status_added()),
            Replies::Edit(item) => (&item.name, Edit::Replace(&item.body), m.status_edited()),
            Replies::Remove(item) => (&item.name, Edit::Remove, m.status_removed()),
            Replies::List(_) => return self.paged(r, Panel::List).await,
        };
        r.progress(&m.status_replies_saving()).await?;
        personal::change(&self.store, r.current.user, name, edit).await?;
        tracing::info!("saved reply collection changed");
        r.finish(View::text(result.to_string())).await
    }

    async fn mimic(&self, r: &mut Responder<'_>, input: Mimic) -> Result<(), BotError> {
        let guild = r
            .current
            .destination
            .guild_id
            .ok_or(BotError::UnsupportedContext)?;
        let (target, scope) = match input {
            Mimic::CopyProfile(input) => (Some(input.target.get()), input.scope),
            Mimic::Restore(input) => (None, input.scope),
        };
        let scope = catalog::scope(scope.as_deref())?;
        let m = r.current.locale.messages();
        r.progress(&m.profile_processing()).await?;
        let report = self.profile.change(guild, target, scope).await?;
        r.finish(views::profile(&m, &report)).await
    }
}
