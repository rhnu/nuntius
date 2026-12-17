use nuntius_core::{BotError, Ttl};
use nuntius_i18n::Messages;
use nuntius_storage::ReplyPage;
use twilight_model::{
    application::interaction::modal::{ModalInteractionComponent, ModalInteractionData},
    channel::message::{
        Component,
        component::{ButtonStyle, SelectMenuType, TextInput, TextInputStyle},
    },
    http::interaction::InteractionResponseData,
};
use twilight_util::builder::{
    embed::{EmbedBuilder, EmbedFieldBuilder, EmbedFooterBuilder},
    message::{ActionRowBuilder, LabelBuilder, SelectMenuBuilder, SelectMenuOptionBuilder},
};

use super::{ACCENT, button, cancel};
use crate::{
    interaction::View,
    sessions::{Draft, Form, Panel, Session, Verb},
};

pub(crate) fn reply_page(
    session: &Session,
    m: &Messages,
    page: &ReplyPage,
) -> Result<View, BotError> {
    let pages = page.total.div_ceil(session.panel.size()?);
    let mut view = View::default();
    let position = m.labels_page(session.page + 1, pages).to_string();
    match &session.panel {
        Panel::Picker { .. } => {
            let mut select =
                SelectMenuBuilder::new(session.control(Verb::Select), SelectMenuType::Text)
                    .min_values(1)
                    .max_values(1)
                    .placeholder(m.labels_select_reply().to_string());
            for item in &page.items {
                let description = excerpt(&item.body, 96)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let mut option = SelectMenuOptionBuilder::new(&item.name, item.id.to_string());
                if !description.is_empty() {
                    option = option.description(description);
                }
                select = select.option(option);
            }
            view.components.push(
                ActionRowBuilder::new()
                    .component(select.build())
                    .build()
                    .into(),
            );
            view.content = Some(format!("{} · {position}", m.labels_quick_title()));
        },
        Panel::List => {
            let mut embed = EmbedBuilder::new()
                .color(ACCENT)
                .title(m.status_list_title().to_string())
                .footer(EmbedFooterBuilder::new(position));
            for item in &page.items {
                embed = embed.field(EmbedFieldBuilder::new(&item.name, excerpt(&item.body, 320)));
            }
            view.embeds.push(embed.build());
        },
        _ => return Err(BotError::ExpiredSession),
    }
    let mut row = ActionRowBuilder::new();
    if pages > 1 {
        row = row
            .component(button(
                session,
                Verb::Previous,
                &m.labels_previous(),
                ButtonStyle::Secondary,
                session.page == 0,
            ))
            .component(button(
                session,
                Verb::Next,
                &m.labels_next(),
                ButtonStyle::Secondary,
                session.page + 1 >= pages,
            ));
    }
    view.components
        .push(row.component(cancel(session, m)).build().into());
    Ok(view)
}

/// A shortened display value never changes the user's saved reply.
fn excerpt(input: &str, max: usize) -> String {
    let mut remaining = max;
    for (index, c) in input.char_indices() {
        if remaining <= c.len_utf16() {
            return format!("{}…", &input[..index]);
        }
        remaining -= c.len_utf16();
    }
    input.into()
}

pub(crate) fn form(
    session: &Session,
    m: &Messages,
    form: &Form,
    default: Option<Ttl>,
) -> InteractionResponseData {
    let mut components = Vec::new();
    let title = if form.item.is_some() {
        m.labels_quick_title()
    } else {
        components.push(input(&m.labels_body(), true, form.draft.body.clone(), None));
        m.labels_reply_title()
    };
    let duration = form.draft.duration.clone().or_else(|| {
        default.map(|ttl| {
            if ttl == Ttl::DISABLED {
                "0".into()
            } else {
                format!("{}s", ttl.seconds())
            }
        })
    });
    components.push(input(
        &m.labels_ttl(),
        false,
        duration,
        Some(m.ttl_placeholder().to_string()),
    ));
    InteractionResponseData {
        title: Some(title.to_string()),
        components: Some(components),
        custom_id: Some(session.modal_id(form.nonce)),
        ..Default::default()
    }
}

#[expect(
    deprecated,
    reason = "Twilight still requires the legacy label field, Discord uses the parent Label"
)]
fn input(label: &str, body: bool, value: Option<String>, placeholder: Option<String>) -> Component {
    let field = TextInput {
        custom_id: if body { "body" } else { "ttl" }.into(),
        style: if body {
            TextInputStyle::Paragraph
        } else {
            TextInputStyle::Short
        },
        id: None,
        label: None,
        required: Some(body),
        min_length: body.then_some(1),
        max_length: Some(if body { 2000 } else { 64 }),
        value: value.filter(|text| !text.is_empty()),
        placeholder,
    };
    LabelBuilder::new(label, field.into()).build().into()
}

pub(crate) fn read_form(data: ModalInteractionData) -> Result<Draft, BotError> {
    let mut draft = Draft::default();
    for component in data.components {
        let ModalInteractionComponent::Label(label) = component else {
            return Err(BotError::InvalidResponse);
        };
        let ModalInteractionComponent::TextInput(field) = *label.component else {
            return Err(BotError::InvalidResponse);
        };
        match field.custom_id.as_str() {
            "body" => draft.body = Some(field.value),
            "ttl" => draft.duration = Some(field.value),
            _ => return Err(BotError::InvalidResponse),
        }
    }
    Ok(draft)
}
