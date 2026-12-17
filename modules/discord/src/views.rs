//! All visible text comes from the locale selected for this interaction.
mod replies;
use nuntius_application::{
    delivery::{ReplyOutcome, Report},
    profile::{ProfileAction, ProfileOutcome, ProfileReport, ProfileScope},
};
use nuntius_core::Ttl;
use nuntius_i18n::Messages;
use nuntius_media::tarot::{Orientation, TarotDraw};
pub(crate) use replies::{form, read_form, reply_page};
use twilight_model::channel::message::{
    Component, Embed,
    component::{Button, ButtonStyle},
};
use twilight_util::builder::{
    embed::{EmbedBuilder, EmbedFieldBuilder, ImageSource},
    message::{ActionRowBuilder, ButtonBuilder},
};

use crate::{
    interaction::View,
    sessions::{Session, Verb},
    upload::Upload,
};

pub(crate) const TAROT_FILE: &str = "tarot.png";
pub(crate) const FORMULA_FILE: &str = "formula.png";
const ACCENT: u32 = 0x5D_62_D5;

fn button(
    session: &Session,
    verb: Verb,
    label: &str,
    style: ButtonStyle,
    disabled: bool,
) -> Button {
    ButtonBuilder::new(style)
        .custom_id(session.control(verb))
        .label(label)
        .disabled(disabled)
        .build()
}

fn cancel(session: &Session, m: &Messages) -> Button {
    button(
        session,
        Verb::Cancel,
        &m.labels_cancel(),
        ButtonStyle::Secondary,
        false,
    )
}

fn actions(session: &Session, m: &Messages, verb: Verb, label: &str) -> Component {
    ActionRowBuilder::new()
        .component(button(session, verb, label, ButtonStyle::Primary, false))
        .component(cancel(session, m))
        .build()
        .into()
}

pub(crate) fn prompt(session: &Session, m: &Messages) -> View {
    View {
        components: vec![actions(session, m, Verb::Write, &m.labels_write_reply())],
        ..View::text(m.status_reply_prompt().to_string())
    }
}

pub(crate) fn preview(session: &Session, m: &Messages, ttl: Ttl, upload: Upload) -> View {
    let lifetime = if ttl == Ttl::DISABLED {
        m.status_deletion_disabled()
    } else {
        m.status_latex_ttl(ttl.seconds())
    };
    let embed = EmbedBuilder::new()
        .color(ACCENT)
        .title(m.labels_latex_preview().to_string())
        .description(m.status_latex_preview().to_string())
        .field(EmbedFieldBuilder::new(
            m.labels_ttl().to_string(),
            lifetime.to_string(),
        ))
        .image(ImageSource::attachment(FORMULA_FILE).expect("constant filename"))
        .build();
    View {
        embeds: vec![embed],
        components: vec![actions(session, m, Verb::Send, &m.labels_send())],
        upload: Some(upload),
        ..View::default()
    }
}

pub(crate) fn report(m: &Messages, report: Report) -> View {
    let mut content = m.status_sent(report.discarded).to_string();
    let reply = match report.reply {
        ReplyOutcome::Unavailable => Some(m.status_reply_failed()),
        ReplyOutcome::Quoted => Some(m.status_reply_quoted()),
        ReplyOutcome::Replied | ReplyOutcome::NotRequested => None,
    };
    if let Some(status) = reply {
        content.push('\n');
        content.push_str(&status);
    }
    let deadline = report.delete_at.map_or_else(
        || m.status_deletion_disabled().to_string(),
        |at| format!("<t:{at}:F> · <t:{at}:R>"),
    );
    let embed = EmbedBuilder::new()
        .color(ACCENT)
        .title(m.labels_send_report().to_string())
        .description(content)
        .field(EmbedFieldBuilder::new(
            m.labels_delete_at().to_string(),
            deadline,
        ))
        .build();
    View {
        embeds: vec![embed],
        ..View::default()
    }
}

pub(crate) fn tarot(m: &Messages, draw: &TarotDraw) -> Embed {
    let mut embed = EmbedBuilder::new()
        .color(ACCENT)
        .title(m.labels_tarot_draw().to_string())
        .field(EmbedFieldBuilder::new(m.labels_tarot_deck().to_string(), &draw.deck_name).inline())
        .field(
            EmbedFieldBuilder::new(m.labels_tarot_spread().to_string(), &draw.spread_name).inline(),
        )
        .image(ImageSource::attachment(TAROT_FILE).expect("constant filename"));
    for card in &draw.cards {
        let orientation = match card.orientation {
            Orientation::Upright => m.tarot_orientations_upright(),
            Orientation::Reversed => m.tarot_orientations_reversed(),
        };
        embed = embed.field(EmbedFieldBuilder::new(
            &card.position,
            format!("{} · {orientation}", card.name),
        ));
    }
    embed.build()
}

pub(crate) fn profile(m: &Messages, report: &ProfileReport) -> View {
    let global = report.scope == ProfileScope::Global;
    let outcome = report.outcome();
    let mut text = match outcome {
        ProfileOutcome::NoBackup => m.profile_no_backup(),
        ProfileOutcome::NoGuilds => m.profile_no_guilds(),
        ProfileOutcome::NoCurrentGuild => m.profile_no_current_guild(),
        ProfileOutcome::Complete if global => {
            if report.action == ProfileAction::Restore {
                m.profile_restored()
            } else {
                m.profile_changed()
            }
        },
        _ if global => m.profile_global_partial(
            report.applied,
            report.total,
            report.failed(),
            report.unknown,
        ),
        _ => m.profile_guild_report(
            report.applied,
            report.total,
            report.failed(),
            report.unknown,
        ),
    }
    .to_string();
    for (include, line) in [
        (report.banner_preserved, m.profile_banner_preserved()),
        (report.name_pending, m.profile_name_pending()),
        (
            report.backup_retained
                && report.action == ProfileAction::Restore
                && outcome != ProfileOutcome::Complete,
            m.profile_backup_retained(),
        ),
    ] {
        if include {
            text.push('\n');
            text.push_str(&line);
        }
    }
    View::text(text)
}
