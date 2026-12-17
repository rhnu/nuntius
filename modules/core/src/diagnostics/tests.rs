use super::sanitize;

#[test]
fn diagnostics_limit_the_visible_fragment_after_escaping_controls() {
    assert_eq!(sanitize("猫\n", 3), r"猫\n");
    assert_eq!(sanitize("猫\n🐈犬", 4), r"猫\n…");
    assert_eq!(sanitize("🐈\u{202e}a", 3), "🐈�a");
    assert_eq!(sanitize("text", 0), "");
}
