use super::{Control, Verb};

#[test]
fn reject_malformed_or_unrecognized_controls() {
    assert!(Control::parse("9:submit").is_err());
    assert!(Control::parse("9:4:submit:extra").is_err());
    assert!(Control::parse("9:4:other").is_err());
    let valid = Control::parse("aa:b:submit").unwrap();
    assert_eq!(valid.verb, Verb::Submit);
    assert_eq!(valid.key, 170);
    assert_eq!(valid.version, 11);
}
