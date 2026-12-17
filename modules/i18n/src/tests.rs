use nuntius_core::{
    BotError,
    diagnostics::{LatexDiagnostic, LatexIssue, LatexLocation},
};

use super::*;

#[test]
fn locale_choice_is_local_to_each_call() {
    assert_eq!(Locale::from_tag("zh-HK"), Some(Locale::ZhTw));
    assert_eq!(Locale::from_tag("en-GB"), Some(Locale::En));
    assert_eq!(Locale::from_tag("de"), None);
    assert_eq!(Locale::ZhCn.messages().commands_reply(), "回复");
    assert_eq!(Locale::En.messages().commands_reply(), "Reply");
    assert_eq!(Locale::ZhTw.messages().commands_reply(), "回覆");
}

#[test]
fn reports_distinguish_count_and_do_not_break_links() {
    let m = Locale::En.messages();
    assert_eq!(m.status_latex_ttl(1), "1 second after sending");
    assert_eq!(m.status_latex_ttl(2), "2 seconds after sending");
    assert!(!m.status_sent(0).contains("discarded"));
    assert!(m.status_sent(1).contains('1'));
    let link = "https://discord.com/channels/@me/12/34";
    for locale in Locale::ALL {
        let m = locale.messages();
        assert!(
            m.notifications_message_link(link)
                .contains(&format!("<{link}>"))
        );
        assert!(m.descriptions_formula().contains(r"\text{…}"));
    }
}

#[test]
fn source_detail_stays_in_the_private_diagnostic() {
    let error = BotError::LatexDiagnostic(LatexDiagnostic {
        issue: LatexIssue::UnknownCommand,
        message: "unknown @name".into(),
        location: Some(LatexLocation {
            line: 5,
            column: 8,
            snippet: "invalid-source".into(),
        }),
    });
    for locale in Locale::ALL {
        let m = locale.messages();
        let detail = m.private_error(&error);
        assert!(detail.contains("invalid-source"));
        assert!(detail.contains('5') && detail.contains('8'));
        assert!(!detail.contains("@name"));
        assert!(!m.error_summary(&error).contains("invalid-source"));
        assert!(!error.report().contains("invalid-source"));
    }
}
