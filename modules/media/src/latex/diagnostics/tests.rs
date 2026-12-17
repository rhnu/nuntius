use super::*;

#[test]
fn math_wrappers_preserve_original_unicode_coordinates() {
    for (open, close) in [
        ("", ""),
        ("$", "$"),
        ("$$", "$$"),
        (r"\(", r"\)"),
        (r"\[", r"\]"),
    ] {
        assert!(parse_source(&format!(" {open} x+1 {close} ")).is_ok());
        let source = format!(" \n {open} \n α+\\bad \n {close} ");
        let error = parse_source(&source).unwrap_err();
        assert_eq!(error.issue, LatexIssue::UnknownCommand);
        let location = error.location.unwrap();
        assert_eq!((location.line, location.column), (3, 4));
        assert!(location.snippet.contains(r"\bad"));
        assert_eq!(
            parse_source(&format!("{open} \n {close}")).unwrap_err(),
            LatexDiagnostic::empty()
        );
    }
}

#[test]
fn parser_feedback_is_actionable_without_guessing_macro_positions() {
    for (formula, issue) in [
        (r"\frac{1}", LatexIssue::IncompleteArgument),
        (
            r"\begin{matrix}a\end{cases}",
            LatexIssue::MismatchedEnvironment,
        ),
        (r"\begin{bad}a\end{bad}", LatexIssue::UnknownEnvironment),
        (r"\kern{2zz}", LatexIssue::InvalidSize),
        ("x}", LatexIssue::UnexpectedToken),
        ("x^2^3", LatexIssue::DoubleSuperscript),
        ("x_2_3", LatexIssue::DoubleSubscript),
    ] {
        let error = parse_source(formula).unwrap_err();
        assert_eq!(error.issue, issue);
        assert_ne!(error.message, "");
    }
    let expanded = Parser::new(r"\bad").parse().unwrap_err();
    assert!(
        from_error("x+123", "x+123", 0, &expanded)
            .location
            .is_none()
    );
    let missing = parse_source("  $$ {α $$  ").unwrap_err();
    let location = missing.location.unwrap();
    assert_eq!((location.line, location.column), (1, 8));
}

#[test]
fn private_diagnostic_is_bounded_and_rejects_invalid_fields() {
    let source = format!("{}\t\\bad", "x".repeat(180));
    let diagnostic = parse_source(&source).unwrap_err();
    let bytes = encode(&diagnostic).unwrap();
    assert_eq!(decode(&bytes), Some(diagnostic.clone()));
    let snippet = diagnostic.location.unwrap().snippet;
    assert!(snippet.contains(r"\t\bad"));
    assert!(!snippet.contains('\t'));
    assert!(snippet.chars().count() <= MAX_SNIPPET_CHARS);

    for bytes in [
        br#"{"issue":"other","message":"line\nbreak","location":null}"#.as_slice(),
        br#"{"issue":"other","message":"","location":{"line":0,"column":1,"snippet":""}}"#,
        br#"{"issue":"other","message":"","extra":true}"#,
    ] {
        assert!(decode(bytes).is_none());
    }
    assert!(decode(&vec![b' '; MAX_DIAGNOSTIC_BYTES + 1]).is_none());
}
