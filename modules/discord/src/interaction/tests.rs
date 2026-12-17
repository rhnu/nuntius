use std::{collections::HashSet, sync::Arc};

use nuntius_application::Access;
use nuntius_core::{BotError, Destination, Module};
use nuntius_i18n::Locale;
use secrecy::SecretString;
use twilight_model::{application::interaction::InteractionType, id::Id};

use super::Invocation;
use crate::sessions::{Control, Draft, Form, Panel, Sessions, Verb};

fn private_invocation() -> Invocation {
    Invocation {
        // The largest snowflake stays fresh independently of the test clock.
        id: Id::new(u64::MAX),
        user: 1,
        destination: Destination {
            guild_id: None,
            channel_id: 3,
        },
        locale: Locale::En,
        upload_limit: 0,
        installation: Some(1),
        kind: InteractionType::ApplicationCommand,
        token: Arc::new(SecretString::from("example")),
    }
}

#[test]
fn continuing_a_private_reply_rechecks_user_installation_channel_and_module() {
    let current = private_invocation();
    let sessions = Sessions::new(64);
    let access = Access::new([1, 2].into(), HashSet::new(), None);
    let session = sessions
        .start(&current, Panel::Write { target: 12 })
        .unwrap();
    let action = Control::parse(&session.control(Verb::Write)).unwrap();
    drop(session);
    let mut other = current.clone();
    other.user = 2;
    other.installation = Some(2);
    assert!(matches!(
        sessions.open(action, &other, &access),
        Err(BotError::NoPermission)
    ));
    other.user = 1;
    assert!(matches!(
        sessions.open(action, &other, &access),
        Err(BotError::UnsupportedContext)
    ));
    other.installation = Some(1);
    other.destination.channel_id = 4;
    assert!(matches!(
        sessions.open(action, &other, &access),
        Err(BotError::WrongChannel)
    ));
    let disabled = Access::new([1].into(), [Module::Replies].into(), None);
    assert!(matches!(
        sessions.open(action, &current, &disabled),
        Err(BotError::ModuleDisabled)
    ));
    assert!(sessions.open(action, &current, &access).is_ok());
}

#[test]
fn an_active_action_excludes_competing_clicks_and_cannot_be_reused_after_consumption() {
    let current = private_invocation();
    let sessions = Sessions::new(64);
    let access = Access::new([1].into(), HashSet::new(), None);
    let session = sessions.start(&current, Panel::List).unwrap();
    let action = Control::parse(&session.control(Verb::Cancel)).unwrap();
    assert!(matches!(
        sessions.open(action, &current, &access),
        Err(BotError::Busy)
    ));
    drop(session);
    let session = sessions.open(action, &current, &access).unwrap();
    sessions.end(&session);
    drop(session);
    assert!(matches!(
        sessions.open(action, &current, &access),
        Err(BotError::ExpiredSession)
    ));
}

#[test]
fn a_reopened_form_replaces_the_previous_submission_and_paging_invalidates_both() {
    let current = private_invocation();
    let sessions = Sessions::new(64);
    let access = Access::new([1].into(), HashSet::new(), None);
    let mut session = sessions
        .start(
            &current,
            Panel::Picker {
                target: 12,
                ids: vec![4],
            },
        )
        .unwrap();
    let old_page = Control::parse(&session.control(Verb::Select)).unwrap();
    let first = Control::parse(&session.modal_id(8)).unwrap();
    let latest = Control::parse(&session.modal_id(9)).unwrap();
    session.form = Some(Form {
        nonce: 9,
        item: Some(4),
        draft: Draft::default(),
    });
    drop(session);
    let open = |action| sessions.open(action, &current, &access);
    assert!(matches!(open(first), Err(BotError::ExpiredSession)));
    assert!(open(latest).is_ok());
    let mut session = open(old_page).unwrap();
    session.set_page(1, vec![5]);
    let next_page = Control::parse(&session.control(Verb::Select)).unwrap();
    drop(session);
    assert!(matches!(open(old_page), Err(BotError::ExpiredSession)));
    assert!(matches!(open(latest), Err(BotError::ExpiredSession)));
    assert!(open(next_page).is_ok());
}

#[test]
fn expired_sessions_are_inaccessible_before_periodic_collection() {
    let current = private_invocation();
    let mut expired = current.clone();
    expired.id = Id::new(1);
    let sessions = Sessions::new(64);
    let access = Access::new([1].into(), HashSet::new(), None);
    let session = sessions.start(&expired, Panel::List).unwrap();
    let action = Control::parse(&session.control(Verb::Next)).unwrap();
    drop(session);
    assert!(matches!(
        sessions.open(action, &current, &access),
        Err(BotError::ExpiredSession)
    ));
}
