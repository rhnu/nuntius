use super::*;

#[test]
fn preserves_quoted_names_animated_assets_and_absence() {
    let budget = ByteBudget::new(2048);
    let bytes = b"GIF89a\x01\x00\x01\x00";
    let original = ProfileBackup {
        username: "a \"cat\"".into(),
        avatar: Some(
            budget
                .try_reserve(bytes.len())
                .expect("reserve image bytes")
                .finish(bytes.to_vec())
                .expect("store the image"),
        ),
        banner: None,
    };
    let mut buffer = Vec::new();
    original.write(&mut buffer).expect("serialize profile");
    let restored = parse(&buffer, &budget).expect("read original fields");
    assert_eq!(restored.username, original.username);
    assert_eq!(restored.avatar.as_deref(), Some(bytes.as_slice()));
    assert!(restored.banner.is_none());
    drop((original, restored));
    assert!(budget.try_reserve(2048).is_ok());
}

#[test]
fn damaged_originals_cannot_silently_clear_a_profile_field() {
    let budget = ByteBudget::new(1024);
    for invalid in [
        r#"{"username":"bot","avatar":null}"#,
        r#"{"username":"bot","avatar":"Z2FyYmFnZQ==","banner":null}"#,
        r#"{"username":"bot","avatar":null,"banner":"==="}"#,
        r#"{"username":"  ","avatar":null,"banner":null}"#,
        r#"{"username":"bot","avatar":null,"banner":null"#,
    ] {
        assert!(
            matches!(parse(invalid.as_bytes(), &budget), Err(error) if matches!(error.kind(), BotError::Storage))
        );
    }
    assert!(budget.try_reserve(1024).is_ok());
}

#[test]
fn decoding_an_image_requires_room_before_allocation() {
    let backup = br#"{"username":"bot","avatar":"R0lGODlh","banner":null}"#;
    assert!(matches!(
        parse(backup, &ByteBudget::new(5)),
        Err(BotError::Busy)
    ));
    let budget = ByteBudget::new(6);
    let restored = parse(backup, &budget).expect("six bytes fit");
    assert!(budget.try_reserve(1).is_err());
    drop(restored);
    assert!(budget.try_reserve(6).is_ok());
}
