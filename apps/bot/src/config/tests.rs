use super::*;

#[test]
fn the_allowlist_cannot_be_widened_by_an_empty_or_invalid_entry() {
    for value in ["", "1,", "one", "1,0", "-1"] {
        assert!(allowlist(value).is_err());
    }
    assert_eq!(allowlist(" 1, 2,1").unwrap(), [1, 2].into());
}

#[test]
fn reject_unknown_module_names_before_registering_commands() {
    assert!(disabled("speak,letters").is_err());
    assert_eq!(
        disabled(" LATEX , tarot ").unwrap(),
        [Module::Latex, Module::Tarot].into()
    );
    assert_eq!(disabled(" ").unwrap(), HashSet::new());
}

#[test]
fn the_key_must_decode_to_exactly_32_bytes() {
    assert_eq!(decode_key(&"ab".repeat(32)).unwrap(), [0xAB; 32]);
    assert!(decode_key(&"ab".repeat(33)).is_err());
    let secret = "z".repeat(64);
    let error = decode_key(&secret).unwrap_err();
    assert!(!format!("{error:?}").contains(&secret));
}
