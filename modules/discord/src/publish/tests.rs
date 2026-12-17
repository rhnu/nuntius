use nuntius_core::{BotError, Ttl};
use nuntius_storage::Credential;

use super::{followup_credential, receipt_time};

#[test]
fn menu_delivery_keeps_a_valid_association_and_allows_time_for_deletion() {
    let menu = Credential {
        token: "menu",
        expires_at: 900,
    };
    let submit = Credential {
        token: "submit",
        expires_at: 1490,
    };
    let early = followup_credential(Some(menu), submit, 50, Ttl::default()).unwrap();
    assert_eq!(early.token, "menu");
    let late = followup_credential(Some(menu), submit, 590, Ttl::default()).unwrap();
    assert_eq!(late.token, "submit");
    let keep = followup_credential(Some(menu), submit, 590, Ttl::DISABLED).unwrap();
    assert_eq!(keep.token, "menu");
    assert!(matches!(
        followup_credential(None, submit, 1489, Ttl::DISABLED),
        Err(BotError::ExpiredSession)
    ));
}

#[test]
fn subsecond_receipts_never_shorten_the_lifetime() {
    assert_eq!(receipt_time(10_000_000), 10);
    assert_eq!(receipt_time(10_000_001), 11);
    assert_eq!(receipt_time(10_999_999), 11);
}
