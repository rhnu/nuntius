use super::*;

#[test]
fn rewrites_posts_and_discards_query_and_fragment() {
    let link = TweetLink::parse("https://x.com/AIMind_Ai/status/2107435499686154557?s=20#content")
        .unwrap();
    assert_eq!(
        link.fixup_url(TweetTranslation::Off),
        "https://fixupx.com/AIMind_Ai/status/2107435499686154557"
    );
    assert_eq!(
        link.fixup_url(TweetTranslation::Zh),
        "https://fixupx.com/AIMind_Ai/status/2107435499686154557/zh"
    );
    assert_eq!(
        link.fixup_url(TweetTranslation::ZhHk),
        "https://fixupx.com/AIMind_Ai/status/2107435499686154557/zh-hk"
    );
}

#[test]
fn share_paths_and_trailing_slashes_keep_a_single_suffix() {
    let link = TweetLink::parse(" https://x.com/i/web/status/42/?s=20 ").unwrap();
    assert_eq!(
        link.fixup_url(TweetTranslation::ZhHk),
        "https://fixupx.com/i/web/status/42/zh-hk"
    );
}

#[test]
fn rejects_untrusted_hosts_and_non_post_links() {
    for value in [
        "https://x.com.evil.example/user/status/1",
        "https://fixupx.com.evil.example/user/status/1",
        "https://fixup.com/user/status/1",
        "http://fixupx.com/user/status/1",
        "https://user:password@fixupx.com/user/status/1",
        "https://fixupx.com:444/user/status/1",
        "https://fixupx.com/user/status/0/zh",
        "https://fixupx.com/user/status/1/zh/zh-hk",
        "https://fixupx.com/user/status/1/photo/1",
        "https://fixupx.com/user/status/1/unsupported",
        "http://x.com/user/status/1",
        "https://user@x.com/user/status/1",
        "https://x.com:444/user/status/1",
        "https://x.com/user",
        "https://x.com/user/status/",
        "https://x.com/user/status/0",
        "https://x.com/user/status/-1",
        "https://x.com/user/status/18446744073709551616",
        "https://x.com/user/status/1/photo/1",
        "https://x.com/user/status/1/zh",
        "https://x.com//user/status/1",
        "https://x.com/user/status/1//",
        "https://x.com/invalid%20user/status/1",
        "not a URL",
    ] {
        assert!(
            matches!(TweetLink::parse(value), Err(DomainError::InvalidTweetLink)),
            "{value}"
        );
    }
}

#[test]
fn fixup_posts_discard_tracking_and_replace_existing_translation() {
    for value in [
        "https://fixupx.com/cat/status/42?s=20#content",
        "https://fixupx.com/cat/status/42/zh?s=20#content",
        "https://fixupx.com/cat/status/42/zh-hk/?s=20#content",
    ] {
        let link = TweetLink::parse(value).unwrap();
        for (translation, expected) in [
            (TweetTranslation::Off, "https://fixupx.com/cat/status/42"),
            (TweetTranslation::Zh, "https://fixupx.com/cat/status/42/zh"),
            (
                TweetTranslation::ZhHk,
                "https://fixupx.com/cat/status/42/zh-hk",
            ),
        ] {
            assert_eq!(link.fixup_url(translation), expected, "{value}");
        }
    }
    let link = TweetLink::parse("https://fixupx.com/i/web/status/42/zh-hk/").unwrap();
    assert_eq!(
        link.fixup_url(TweetTranslation::Zh),
        "https://fixupx.com/i/web/status/42/zh"
    );
}

#[test]
fn translation_is_off_by_default_and_rejects_unknown_values() {
    assert_eq!(TweetTranslation::default(), TweetTranslation::Off);
    assert_eq!(TweetTranslation::parse("off"), Ok(TweetTranslation::Off));
    assert_eq!(TweetTranslation::parse("zh"), Ok(TweetTranslation::Zh));
    assert_eq!(TweetTranslation::parse("zh-hk"), Ok(TweetTranslation::ZhHk));
    for value in ["", "disabled", "/zh", "../zh", "zh?x=1"] {
        assert_eq!(
            TweetTranslation::parse(value),
            Err(DomainError::InvalidTranslation)
        );
    }
}
