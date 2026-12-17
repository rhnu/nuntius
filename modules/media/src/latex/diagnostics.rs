//! Parser positions refer to original input only when the source span is verified.

use nuntius_core::diagnostics::{
    LatexDiagnostic, LatexIssue, LatexLocation, MAX_DIAGNOSTIC_BYTES, MAX_MESSAGE_CHARS,
    MAX_SNIPPET_CHARS, sanitize,
};
use ratex_parser::{ParseError, ParseNode, Parser};

/// Encode only validated, bounded worker diagnostics.
pub(super) fn encode(diagnostic: &LatexDiagnostic) -> Option<Vec<u8>> {
    if !diagnostic.valid() {
        return None;
    }
    let bytes = serde_json::to_vec(diagnostic).ok()?;
    (bytes.len() <= MAX_DIAGNOSTIC_BYTES).then_some(bytes)
}

/// Worker output is untrusted, including schema, control characters, and field lengths.
pub(super) fn decode(bytes: &[u8]) -> Option<LatexDiagnostic> {
    if bytes.len() > MAX_DIAGNOSTIC_BYTES {
        return None;
    }
    let diagnostic: LatexDiagnostic = serde_json::from_slice(bytes).ok()?;
    diagnostic.valid().then_some(diagnostic)
}

fn from_error(
    source: &str,
    normalized: &str,
    offset: usize,
    error: &ParseError,
) -> LatexDiagnostic {
    let issue = classify(&error.message);
    let location = error.loc.as_ref().and_then(|loc| {
        let token = normalized.get(loc.start..loc.end)?;
        if !trustworthy_token(&error.message, token, loc.start, normalized.len()) {
            return None;
        }
        original_location(source, offset.checked_add(loc.start)?)
    });
    LatexDiagnostic {
        issue,
        message: sanitize(&error.message, MAX_MESSAGE_CHARS),
        location,
    }
}

// RaTeX exposes free text and optional byte offsets, without error codes.
// Wording affects only the localized hint. Keep unfamiliar reasons verbatim.
fn classify(message: &str) -> LatexIssue {
    if message.starts_with("Undefined control sequence:") {
        LatexIssue::UnknownCommand
    } else if message == "Double superscript" {
        LatexIssue::DoubleSuperscript
    } else if message == "Double subscript" {
        LatexIssue::DoubleSubscript
    } else if message.starts_with("Mismatch: \\begin") {
        LatexIssue::MismatchedEnvironment
    } else if message.starts_with("No such environment:") {
        LatexIssue::UnknownEnvironment
    } else if message.starts_with("Invalid size:") || message.starts_with("Invalid unit:") {
        LatexIssue::InvalidSize
    } else if message.contains("Recursion limit exceeded")
        || message.starts_with("Too many expansions:")
    {
        LatexIssue::RecursionLimit
    } else if message.starts_with("Expected group")
        || message.starts_with("Expected argument")
        || message.starts_with("Unexpected end of input")
        || message.contains(", got 'EOF'")
        || message.starts_with("Expected delimiter as")
    {
        LatexIssue::IncompleteArgument
    } else if message.starts_with("Expected ")
        || message.starts_with("Unexpected ")
        || message == "Extra }"
    {
        LatexIssue::UnexpectedToken
    } else {
        LatexIssue::Other
    }
}

/// Preserve the original offset when stripping one complete math wrapper.
pub(super) fn parse_source(source: &str) -> Result<Vec<ParseNode>, LatexDiagnostic> {
    let trimmed = source.trim();
    let (inner, wrapper) = [("$$", "$$"), (r"\(", r"\)"), (r"\[", r"\]"), ("$", "$")]
        .into_iter()
        .find_map(|(open, close)| {
            Some((trimmed.strip_prefix(open)?.strip_suffix(close)?, open.len()))
        })
        .unwrap_or((trimmed, 0));
    let normalized = inner.trim();
    if normalized.is_empty() {
        return Err(LatexDiagnostic::empty());
    }
    Parser::new(normalized).parse().map_err(|error| {
        let leading = |input: &str| input.len() - input.trim_start().len();
        let offset = leading(source) + wrapper + leading(inner);
        from_error(source, normalized, offset, &error)
    })
}

/// Macro expansions may use positions in synthetic strings. Never map an unverified span.
fn trustworthy_token(message: &str, token: &str, start: usize, source_len: usize) -> bool {
    if let Some(command) = message.strip_prefix("Undefined control sequence: ") {
        return token == command;
    }
    if let Some((_, got)) = message.split_once(", got '")
        && let Some(got) = got.strip_suffix('\'')
    {
        return if got == "EOF" {
            token.is_empty() && start == source_len
        } else {
            token == got
        };
    }
    if message.starts_with("Unexpected end of input")
        || message.starts_with("Expected delimiter as")
    {
        return token.is_empty() && start == source_len;
    }
    if let Some(symbol) = message
        .strip_prefix("Expected group after '")
        .and_then(|text| text.strip_suffix('\''))
    {
        return token == symbol;
    }
    if message == "Extra }" {
        return token == "}";
    }
    if message == "Double superscript" || message == "Double subscript" {
        let subscript = message == "Double subscript";
        return token == if subscript { "_" } else { "^" }
            || (!subscript && token == "'")
            || (token.chars().count() == 1
                && token
                    .chars()
                    .next()
                    .and_then(ratex_parser::unicode_sup_sub::unicode_sub_sup)
                    .is_some_and(|(_, is_sub)| is_sub == subscript));
    }
    let content = token
        .strip_prefix('{')
        .and_then(|text| text.strip_suffix('}'))
        .unwrap_or(token);
    if let Some(size) = message
        .strip_prefix("Invalid size: '")
        .and_then(|text| text.strip_suffix('\''))
    {
        return !token.is_empty() && content == size;
    }
    if let Some(unit) = message
        .strip_prefix("Invalid unit: '")
        .and_then(|text| text.strip_suffix('\''))
    {
        return !unit.is_empty() && content.trim_end().ends_with(unit);
    }
    false
}

fn original_location(source: &str, offset: usize) -> Option<LatexLocation> {
    let prefix = source.get(..offset)?;
    let line = prefix.split('\n').count();
    let line_start = prefix.rfind('\n').map_or(0, |index| index + 1);
    let column = source.get(line_start..offset)?.chars().count() + 1;
    let line_end = source
        .get(offset..)?
        .find('\n')
        .map_or(source.len(), |index| offset + index);
    let source_line = source.get(line_start..line_end)?;
    let skip = (column - 1).saturating_sub(40);
    let mut excerpt = String::new();
    if skip > 0 {
        excerpt.push('…');
    }
    excerpt.extend(source_line.chars().skip(skip).take(100));
    if source_line.chars().count().saturating_sub(skip) > 100 {
        excerpt.push('…');
    }
    Some(LatexLocation {
        line,
        column,
        snippet: sanitize(&excerpt, MAX_SNIPPET_CHARS),
    })
}

#[cfg(test)]
mod tests;
