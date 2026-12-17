use super::*;

#[test]
fn addresses_are_checked_for_both_literals_and_dns_answers() {
    for value in [
        "0.0.0.0",
        "10.0.0.1",
        "100.64.0.1",
        "127.0.0.1",
        "169.254.0.1",
        "198.18.0.1",
        "192.0.2.1",
        "224.0.0.1",
        "::1",
        "::ffff:127.0.0.1",
        "fe80::1",
        "2001:db8::1",
        "2002:a00:1::1",
        "3fff::1",
    ] {
        assert!(!public_ip(value.parse().unwrap()), "{value}");
    }
    for value in ["1.1.1.1", "::ffff:8.8.8.8", "2606:4700:4700::1111"] {
        assert!(public_ip(value.parse().unwrap()));
    }
    for url in [
        "http://127.1",
        "https://[::ffff:10.0.0.1]/",
        "file:///x",
        "https://user@example.org",
    ] {
        assert!(
            ImageSource::link(url).is_err_and(|err| matches!(
                err.kind(),
                BotError::Input(DomainError::InvalidImageUrl)
            ))
        );
    }
    assert!(ImageSource::link("http://example.org/image").is_ok());
    assert!(ImageSource::discord("https://cdn.discordapp.com/image.png").is_ok());
    for url in [
        "https://cdn.discordapp.com.example.org/x",
        "http://media.discordapp.net/x",
        "https://cdn.discordapp.com:444/x",
    ] {
        assert!(ImageSource::discord(url).is_err());
    }
}

#[test]
fn policy_denials_stop_even_if_nested_inside_an_io_error() {
    let policy = io::Error::new(io::ErrorKind::PermissionDenied, "policy");
    assert!(permanent_cause(&io::Error::other(policy)));
    assert!(!permanent_cause(&io::Error::from(io::ErrorKind::TimedOut)));
}

#[test]
fn retry_respects_the_remote_minimum_deadline_and_attempt_cap() {
    let required = delta_seconds(" 5 ");
    assert_eq!(required, Some(Duration::from_secs(5)));
    assert_eq!(delta_seconds("+5"), None);
    assert_eq!(retry_delay(2, required, Duration::from_secs(6)), required);
    assert!(retry_delay(1, required, Duration::from_secs(4)).is_none());
    assert!(retry_delay(3, Some(Duration::ZERO), TIMEOUT).is_none());
}

#[test]
fn signatures_allow_only_the_supported_uploads() {
    for (bytes, expected) in [
        (b"\x89PNG\r\n\x1a\n".as_slice(), "png"),
        (b"\xff\xd8\xff", "jpg"),
        (b"GIF87a", "gif"),
        (b"RIFF\0\0\0\0WEBP", "webp"),
        (b"\0\0\0\x14ftypmif1\0\0\0\0avif", "avif"),
        (b"\0\0\0\x14ftypavis\0\0\0\0mif1", "avif"),
    ] {
        assert_eq!(image_suffix(bytes), Some(expected));
    }
    assert!(image_suffix(b"BM").is_none());
    assert!(image_suffix(b"RIFF").is_none());
}
