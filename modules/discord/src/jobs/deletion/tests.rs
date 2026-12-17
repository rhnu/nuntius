use super::*;

fn response(status: u16, code: Option<u64>) -> BotError {
    BotError::Discord {
        status: Some(status),
        code,
    }
}

#[test]
fn absent_message_finishes_but_permission_failure_is_terminal() {
    let missing = response(404, Some(10008)).context("delete", anyhow::anyhow!("absent"));
    assert!(matches!(on_error(&missing, 1, 45, 45), Outcome::Done));
    for error in [response(403, Some(50013)), response(404, Some(10003))] {
        assert!(matches!(
            on_error(&error, 0, 40, 60),
            Outcome::Failed {
                reason: "discord_rejected",
                ..
            }
        ));
    }
}

#[test]
fn delete_retries_are_capped_and_end_before_expiry() {
    let limit = response(429, None);
    assert!(matches!(
        on_error(&limit, 0, 100, 120),
        Outcome::RetryAt(101)
    ));
    assert!(matches!(
        on_error(&response(502, None), 20, 100, i64::MAX),
        Outcome::RetryAt(132)
    ));
    assert!(matches!(
        on_error(&limit, 3, 100, 108),
        Outcome::Failed {
            reason: "retry_window_expired",
            ..
        }
    ));
    assert!(matches!(
        on_error(&limit, 0, 100, 100),
        Outcome::Failed {
            reason: "token_expired",
            ..
        }
    ));
}

#[test]
fn deletion_notice_uses_saved_locale_and_private_or_guild_link() {
    let dm = Destination {
        guild_id: None,
        channel_id: 20,
    };
    let guild = Destination {
        guild_id: Some(10),
        ..dm
    };
    let private = notice(50, "en", dm, 30, "token_expired");
    let public = notice(50, "zh-TW", guild, 30, "token_expired");
    assert_eq!(private.id, "d:30");
    assert_eq!(private.user_id, 50);
    assert!(
        private
            .content
            .contains("https://discord.com/channels/@me/20/30")
    );
    assert!(
        public
            .content
            .contains("https://discord.com/channels/10/20/30")
    );
    assert_ne!(
        private.content.lines().next(),
        public.content.lines().next()
    );
}
