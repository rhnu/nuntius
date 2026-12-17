use super::*;

#[test]
fn only_missing_member_allows_using_other_sources() {
    let rejected = |status, code| BotError::Discord {
        status: Some(status),
        code: Some(code),
    };
    assert!(missing_member(&rejected(404, 10007)));
    assert!(!missing_member(&rejected(404, 10004)));
    assert!(!missing_member(&rejected(403, 50001)));
    assert!(!missing_member(&BotError::Discord {
        status: None,
        code: None
    }));
}
