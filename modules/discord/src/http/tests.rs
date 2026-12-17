use std::io;

use super::safe_cause;

#[test]
fn json_diagnostics_include_position_but_omit_values() {
    let invalid = serde_json::from_str::<u64>("\n\"private-data\"").unwrap_err();
    let report = safe_cause(&invalid).unwrap().to_string();
    assert!(report.contains("line 2"));
    assert!(!report.contains("private-data"));
}

#[test]
fn transport_diagnostics_discard_embedded_request_urls() {
    let source = io::Error::new(
        io::ErrorKind::ConnectionReset,
        "https://example.org/private",
    );
    let report = safe_cause(&source).unwrap();
    assert_eq!(
        report.downcast_ref::<io::Error>().unwrap().kind(),
        io::ErrorKind::ConnectionReset
    );
    assert!(!format!("{report:?}").contains("private"));
}
