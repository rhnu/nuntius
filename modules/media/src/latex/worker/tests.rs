use super::*;

#[test]
fn validates_discord_utf16_length_before_parsing() {
    assert!(validate_source(&"🦀".repeat(1000)).is_ok());
    assert!(matches!(
        validate_source(&"🦀".repeat(1001)),
        Err(BotError::LatexSize)
    ));
    assert!(matches!(
        validate_source(" \t\n"),
        Err(BotError::LatexDiagnostic(_))
    ));
}

#[test]
fn rejects_unbounded_or_oversized_canvases_before_rasterization() {
    let dimensions = |width, height| DisplayList {
        items: Vec::new(),
        width,
        height,
        depth: 0.0,
    };
    assert!(validate_dimensions(&dimensions(20.0, 5.0)).is_ok());
    for (width, height) in [
        (64.0, 1.0),
        (1.0, 32.0),
        (63.0, 31.0),
        (f64::NAN, 1.0),
        (1.0, f64::INFINITY),
    ] {
        assert!(matches!(
            validate_dimensions(&dimensions(width, height)),
            Err(BotError::LatexSize)
        ));
    }
}
