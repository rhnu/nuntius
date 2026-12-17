//! Source fragments are only displayed to the user in the private interaction.
use nuntius_core::{
    BotError, DomainError,
    diagnostics::{LatexDiagnostic, LatexIssue, MAX_MESSAGE_CHARS, MAX_SNIPPET_CHARS, sanitize},
};

use crate::Messages;

impl Messages {
    /// Notifications use a generic description even when an input contained a parser diagnostic.
    pub fn error_summary(&self, error: &BotError) -> String {
        match error.kind() {
            BotError::NoPermission => self.errors_no_permission(),
            BotError::ModuleDisabled => self.errors_module_disabled(),
            BotError::Input(error) => match error {
                DomainError::InvalidTtl => self.errors_invalid_ttl(),
                DomainError::TtlOutOfRange => self.errors_ttl_range(),
                DomainError::InvalidMessageLink => self.errors_invalid_message_link(),
                DomainError::InvalidTweetLink => self.errors_invalid_tweet_link(),
                DomainError::InvalidTranslation => self.errors_invalid_translation(),
                DomainError::InvalidImageUrl => self.errors_image_url(),
                DomainError::EmptyBody => self.errors_empty_body(),
                DomainError::EmptyMessage => self.errors_empty_message(),
                DomainError::BodyTooLong => self.errors_body_long(),
            },
            BotError::Storage | BotError::Encryption => self.errors_storage(),
            BotError::Busy => self.errors_busy(),
            BotError::DeliveryUnknown => self.errors_delivery_unknown(),
            BotError::DuplicateDelivery => self.errors_duplicate_delivery(),
            BotError::ImageDownload => self.errors_image_download(),
            BotError::ImageSize => self.errors_image_size(),
            BotError::ImageType => self.errors_image_type(),
            BotError::InvalidLatex | BotError::LatexDiagnostic(_) => self.errors_invalid_latex(),
            BotError::LatexSize => self.errors_latex_size(),
            BotError::LatexBusy => self.errors_latex_busy(),
            BotError::LatexRender => self.errors_latex_render(),
            BotError::InvalidTarot => self.errors_invalid_tarot(),
            BotError::TarotBusy => self.errors_tarot_busy(),
            BotError::TarotRender => self.errors_tarot_render(),
            BotError::ExpiredSession => self.errors_expired_session(),
            BotError::ReplyMissing => self.errors_reply_missing(),
            BotError::DuplicateReply => self.errors_duplicate_reply(),
            BotError::ReplyName => self.errors_reply_name(),
            BotError::NoReplies => self.errors_no_replies(),
            BotError::WrongChannel => self.errors_wrong_channel(),
            BotError::UnsupportedContext => self.errors_unsupported_context(),
            BotError::DeliveryRevoked => self.errors_delivery_revoked(),
            BotError::DeliveryUntracked => self.errors_delivery_untracked(),
            BotError::PublicDeliveryDenied => self.errors_public_delivery_denied(),
            BotError::InvalidResponse | BotError::Context { .. } | BotError::Discord { .. } => {
                self.errors_failure()
            },
        }
        .to_string()
    }

    pub fn private_error(&self, error: &BotError) -> String {
        match error.kind() {
            BotError::LatexDiagnostic(diagnostic) => self.diagnostic(diagnostic),
            _ => self.error_summary(error),
        }
    }

    fn diagnostic(&self, diagnostic: &LatexDiagnostic) -> String {
        let reason = match diagnostic.issue {
            LatexIssue::EmptyInput => self.latex_diagnostics_empty(),
            LatexIssue::NoVisibleContent => self.latex_diagnostics_invisible(),
            LatexIssue::UnknownCommand => self.latex_diagnostics_unknown_command(),
            LatexIssue::IncompleteArgument => self.latex_diagnostics_incomplete_argument(),
            LatexIssue::UnexpectedToken => self.latex_diagnostics_unexpected_token(),
            LatexIssue::DoubleSuperscript => self.latex_diagnostics_double_superscript(),
            LatexIssue::DoubleSubscript => self.latex_diagnostics_double_subscript(),
            LatexIssue::MismatchedEnvironment => self.latex_diagnostics_mismatched_environment(),
            LatexIssue::UnknownEnvironment => self.latex_diagnostics_unknown_environment(),
            LatexIssue::InvalidSize => self.latex_diagnostics_invalid_size(),
            LatexIssue::RecursionLimit => self.latex_diagnostics_recursion_limit(),
            LatexIssue::Other => self.latex_diagnostics_other(),
        };
        let mut text = self.latex_diagnostics_title(&*reason).to_string();
        if !diagnostic.message.is_empty() {
            let detail = escape_markdown(&sanitize(&diagnostic.message, MAX_MESSAGE_CHARS));
            text.push('\n');
            text.push_str(&self.latex_diagnostics_detail(detail));
        }
        if let Some(location) = &diagnostic.location {
            text.push('\n');
            text.push_str(&self.latex_diagnostics_location(
                location.line.to_string(),
                location.column.to_string(),
            ));
            if !location.snippet.is_empty() {
                let snippet = escape_markdown(&sanitize(&location.snippet, MAX_SNIPPET_CHARS));
                text.push('\n');
                text.push_str(&self.latex_diagnostics_excerpt(snippet));
            }
        }
        truncate_units(&text, nuntius_core::MAX_BODY_UTF16_UNITS)
    }
}

fn escape_markdown(text: &str) -> String {
    let mut output = String::new();
    for character in text.chars() {
        if character == '@' {
            output.push('＠');
        } else {
            if matches!(
                character,
                '\\' | '`' | '*' | '_' | '~' | '|' | '[' | ']' | '(' | ')' | '<' | '>' | '#'
            ) {
                output.push('\\');
            }
            output.push(character);
        }
    }
    output
}

fn truncate_units(text: &str, limit: usize) -> String {
    if text.encode_utf16().count() <= limit {
        return text.to_owned();
    }
    let mut used = 0;
    let mut output = String::new();
    for character in text.chars() {
        if used + character.len_utf16() >= limit {
            break;
        }
        output.push(character);
        used += character.len_utf16();
    }
    output.push('…');
    output
}
