use nuntius_core::{BotError, Destination, DomainError, Module, Ttl, TweetTranslation};

use crate::{
    Access,
    delivery::{Images, Plan, Rejection, Reply, ReplyOutcome, classify, post, token_fits},
    personal::normalize_name,
};

const GUILD: Destination = Destination {
    guild_id: Some(12),
    channel_id: 22,
};

#[test]
fn private_replies_require_personal_install_and_consent() {
    let policy = Access::new([1, 2].into(), [Module::Speak].into(), Some(1));
    assert!(policy.authorize(2, Module::Replies, true, Some(2)).is_ok());
    assert!(policy.authorize(2, Module::Replies, true, Some(1)).is_err());
    assert!(policy.authorize(2, Module::Profile, false, None).is_err());
    assert!(policy.authorize(1, Module::Profile, true, Some(1)).is_err());
    assert!(policy.authorize(1, Module::Profile, false, None).is_ok());
    assert!(policy.authorize(1, Module::Speak, false, None).is_err());
    assert!(policy.authorize(3, Module::Replies, true, Some(3)).is_err());
}

#[test]
fn unicode_names_are_canonical_and_bounded() {
    assert_eq!(normalize_name("  RéPlY_中% ").unwrap(), "réply_中%");
    assert!(normalize_name(&"🙂".repeat(40)).is_ok());
    assert!(normalize_name(&"🙂".repeat(41)).is_err());
    assert!(normalize_name("a\nb").is_err());
}

#[test]
fn link_text_cannot_close_a_spoiler_or_add_a_second_link() {
    let link = "https://x.com/a/status/9?discard";
    assert_eq!(
        post(link, Some("a]\r\n||"), true, TweetTranslation::Zh).unwrap(),
        r"||[a\] \|\|](https://fixupx.com/a/status/9/zh)||"
    );
    assert_eq!(
        post(link, Some("  "), false, TweetTranslation::Off).unwrap(),
        "https://fixupx.com/a/status/9"
    );
    assert!(post(link, Some(&"中".repeat(1999)), false, TweetTranslation::Off).is_err());
}

#[test]
fn excess_urls_never_displace_attachments() {
    let images = Images::collect(["A", "B"].into_iter(), "a b c d\ne f g h i j");
    assert_eq!(images.links.last(), Some(&"h"));
    assert_eq!(images.discarded, 2);
}

#[test]
fn ignore_unusable_slash_reply_but_verify_menu_receipts() {
    let mut body = "reply".to_owned();
    let invalid = Reply::Link("not a link");
    assert!(Plan::prepare(GUILD, invalid, true, &mut body).is_err());
    let skipped = Plan::prepare(GUILD, invalid, false, &mut body).unwrap();
    assert_eq!(skipped.outcome(22, None), ReplyOutcome::Unavailable);
    let plain = Plan::prepare(GUILD, Reply::None, false, &mut body).unwrap();
    assert_eq!(plain.outcome(22, None), ReplyOutcome::NotRequested);
    let menu = Plan::prepare(GUILD, Reply::Menu(99), false, &mut body).unwrap();
    assert_eq!(menu.outcome(22, Some((23, 99))), ReplyOutcome::Unavailable);
    assert_eq!(menu.outcome(22, Some((22, 99))), ReplyOutcome::Replied);
    assert_eq!(menu.native_target(), None);
    assert_eq!(
        Plan::prepare(GUILD, Reply::Menu(99), true, &mut body)
            .unwrap()
            .native_target(),
        Some(99)
    );
}

#[test]
fn private_quote_counts_toward_the_body_limit() {
    let private = Destination {
        guild_id: None,
        channel_id: 22,
    };
    let mut body = "reply".to_owned();
    let quoted = Plan::prepare(private, Reply::Menu(99), false, &mut body).unwrap();
    assert_eq!(body, "> https://discord.com/channels/@me/22/99\nreply");
    assert_eq!(quoted.outcome(22, None), ReplyOutcome::Quoted);
    assert!(matches!(
        Plan::prepare(private, Reply::Menu(99), false, &mut "🙂".repeat(1000)),
        Err(BotError::Input(DomainError::BodyTooLong))
    ));
}

#[test]
fn uncertain_posts_are_never_replayed() {
    let kind = |status, code| {
        classify(&BotError::Discord {
            status: Some(status),
            code: Some(code),
        })
    };
    assert_eq!(kind(400, 10008), Rejection::MissingTarget);
    assert_eq!(kind(404, 10008), Rejection::MissingTarget);
    assert_eq!(kind(403, 50013), Rejection::Permission);
    assert_eq!(kind(400, 50035), Rejection::Other);
    assert_eq!(kind(500, 10008), Rejection::Unknown);
    assert_eq!(classify(&BotError::InvalidResponse), Rejection::Unknown);
    assert!(!token_fits(500, 801, Ttl::default()));
    assert!(token_fits(500, 801, Ttl::DISABLED));
}
