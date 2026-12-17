use super::application;

#[test]
fn request_and_gateway_diagnostics_are_confined_to_our_adapters() {
    for target in [
        "twilight_gateway::shard",
        "twilight_http",
        "reqwest",
        "sqlx::query",
        "hyper",
    ] {
        assert!(!application(target));
    }
    assert!(application("nuntius_discord::http"));
    assert!(application("nuntius::config"));
}
