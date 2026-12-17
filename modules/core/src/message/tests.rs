use super::*;

#[test]
fn ttl_construction_enforces_the_bound_for_every_caller() {
    for seconds in [0, 1, MAX_TTL_SECONDS] {
        assert_eq!(
            u64::from(Ttl::from_seconds(seconds).unwrap().seconds()),
            seconds
        );
    }
    for seconds in [MAX_TTL_SECONDS + 1, u64::MAX] {
        assert_eq!(Ttl::from_seconds(seconds), Err(DomainError::TtlOutOfRange));
    }
}

#[test]
fn ttl_default_disabled_and_boundaries() {
    assert_eq!(Ttl::parse(None), Ok(Ttl::from_seconds(300).unwrap()));
    assert_eq!(Ttl::parse(Some(" 0 ")), Ok(Ttl::DISABLED));
    for (value, expected) in [
        ("1s", 1),
        ("300 seconds", 300),
        ("5m", 300),
        ("2 MINUTES", 120),
        ("30秒", 30),
        ("3分钟", 180),
        ("4 分鐘", 240),
        ("1min30sec", 90),
        ("2 minutes 15 seconds", 135),
    ] {
        assert_eq!(
            Ttl::parse(Some(value)),
            Ok(Ttl::from_seconds(expected).unwrap()),
            "{value}"
        );
    }
    assert_eq!(Ttl::parse(Some("301s")), Err(DomainError::TtlOutOfRange));
    assert_eq!(Ttl::parse(Some("5m1s")), Err(DomainError::TtlOutOfRange));
}

#[test]
fn ttl_rejects_malformed_and_overflowing_values() {
    for value in [
        "",
        " ",
        "00",
        "1",
        "-1s",
        "1.5m",
        "0s",
        "0 minutes",
        "1h",
        "1m0s",
        "1s garbage",
        "1s, 2s",
        "1 s 2",
        "18446744073709551616s",
    ] {
        assert_eq!(
            Ttl::parse(Some(value)),
            Err(DomainError::InvalidTtl),
            "{value}"
        );
    }
    assert_eq!(
        Ttl::parse(Some("18446744073709551615minutes")),
        Err(DomainError::TtlOutOfRange)
    );
    assert_eq!(
        Ttl::parse(Some("18446744073709551615s1s")),
        Err(DomainError::TtlOutOfRange)
    );
}

#[test]
fn message_links_accept_official_hosts_and_exact_ids() {
    for host in ["discord.com", "canary.discord.com", "ptb.discord.com"] {
        assert_eq!(
            MessageLink::parse(&format!("https://{host}/channels/12/34/56?jump=true")),
            Ok(MessageLink {
                guild_id: 12,
                channel_id: 34,
                message_id: 56
            })
        );
    }
}

#[test]
fn message_links_reject_untrusted_hosts_and_invalid_paths() {
    for value in [
        "https://discord.com.evil.example/channels/1/2/3",
        "https://evil.example/channels/1/2/3",
        "http://discord.com/channels/1/2/3",
        "https://user@discord.com/channels/1/2/3",
        "https://discord.com:444/channels/1/2/3",
        "https://discord.com/channels/@me/2/3",
        "https://discord.com/channels/1/2",
        "https://discord.com/channels/1/2/3/extra",
        "https://discord.com/channels/0/2/3",
        "https://discord.com/channels/1/+2/3",
        "https://discord.com/channels/1/2/18446744073709551616",
    ] {
        assert_eq!(
            MessageLink::parse(value),
            Err(DomainError::InvalidMessageLink),
            "{value}"
        );
    }
}

#[test]
fn body_validation_handles_blank_unicode_and_utf16_length() {
    assert_eq!(validate_body(" \n\t"), Err(DomainError::EmptyBody));
    assert_eq!(validate_body("你好"), Ok(()));
    assert_eq!(validate_body(&"a".repeat(2_000)), Ok(()));
    assert_eq!(
        validate_body(&"a".repeat(2_001)),
        Err(DomainError::BodyTooLong)
    );
    assert_eq!(validate_body(&"🐱".repeat(1_000)), Ok(()));
    assert_eq!(
        validate_body(&format!("{}a", "🐱".repeat(1_000))),
        Err(DomainError::BodyTooLong)
    );
}

#[test]
fn message_validation_requires_text_or_images_and_limits_optional_content() {
    for body in ["", " \n\t", "\u{3000}"] {
        assert_eq!(
            validate_message(body, false),
            Err(DomainError::EmptyMessage)
        );
        assert_eq!(validate_message(body, true), Ok(()));
    }
    for has_images in [false, true] {
        assert_eq!(validate_message("你好", has_images), Ok(()));
        assert_eq!(validate_message(&"🐱".repeat(1_000), has_images), Ok(()));
        assert_eq!(
            validate_message(&format!("{}a", "🐱".repeat(1_000)), has_images),
            Err(DomainError::BodyTooLong)
        );
    }
    assert_eq!(
        validate_message(&" ".repeat(2_001), true),
        Err(DomainError::BodyTooLong)
    );
}

#[test]
fn excerpt_preserves_exact_fit_and_budgets_for_the_ellipsis() {
    assert_eq!(excerpt("abc", 3), "abc");
    assert_eq!(excerpt("a🐈", 3), "a🐈");
    assert_eq!(excerpt("a🐈b", 3), "a…");
    assert_eq!(excerpt("🐈", 1), "…");
    assert_eq!(excerpt("猫", 0), "");
}
