use super::receipt_time;

#[test]
fn subsecond_receipts_never_shorten_the_lifetime() {
    assert_eq!(receipt_time(10_000_000), 10);
    assert_eq!(receipt_time(10_000_001), 11);
    assert_eq!(receipt_time(10_999_999), 11);
}
