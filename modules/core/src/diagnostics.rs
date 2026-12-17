//! Bounded source diagnostics shared by rendering and private presentation.

use serde::{Deserialize, Serialize};

pub const MAX_DIAGNOSTIC_BYTES: usize = 8_192;
pub const MAX_MESSAGE_CHARS: usize = 512;
pub const MAX_SNIPPET_CHARS: usize = 120;
const MAX_LOCATION: usize = 2_001;

/// Stable categories survive parser wording changes and can be localized independently.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LatexIssue {
    EmptyInput,
    NoVisibleContent,
    UnknownCommand,
    IncompleteArgument,
    UnexpectedToken,
    DoubleSuperscript,
    DoubleSubscript,
    MismatchedEnvironment,
    UnknownEnvironment,
    InvalidSize,
    RecursionLimit,
    Other,
}

/// One-based original-source coordinates; the excerpt has escaped control characters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatexLocation {
    pub line: usize,
    pub column: usize,
    pub snippet: String,
}

/// Source-bearing data travels only through the worker's bounded private feedback channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatexDiagnostic {
    pub issue: LatexIssue,
    pub message: String,
    pub location: Option<LatexLocation>,
}

impl LatexDiagnostic {
    pub fn empty() -> Self {
        Self {
            issue: LatexIssue::EmptyInput,
            message: String::new(),
            location: None,
        }
    }

    pub fn invisible() -> Self {
        Self {
            issue: LatexIssue::NoVisibleContent,
            message: String::new(),
            location: None,
        }
    }

    /// Validate the worker protocol's text and original-source coordinate limits.
    pub fn valid(&self) -> bool {
        valid_fragment(&self.message, MAX_MESSAGE_CHARS)
            && self.location.as_ref().is_none_or(|location| {
                (1..=MAX_LOCATION).contains(&location.line)
                    && (1..=MAX_LOCATION).contains(&location.column)
                    && valid_fragment(&location.snippet, MAX_SNIPPET_CHARS)
            })
    }
}

fn unsafe_control(character: char) -> bool {
    character.is_control()
        || matches!(character, '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

fn valid_fragment(text: &str, limit: usize) -> bool {
    text.chars().count() <= limit && !text.chars().any(unsafe_control)
}

/// Replace control characters and bound literal fragments before serialization or display.
pub fn sanitize(text: &str, limit: usize) -> String {
    let mut escaped = text.chars().flat_map(|character| {
        let (first, extra) = match character {
            '\n' => ('\\', Some('n')),
            '\r' => ('\\', Some('r')),
            '\t' => ('\\', Some('t')),
            c if unsafe_control(c) => ('�', None),
            c => (c, None),
        };
        std::iter::once(first).chain(extra)
    });
    let mut output: String = escaped.by_ref().take(limit).collect();
    if escaped.next().is_some() && output.pop().is_some() {
        output.push('…');
    }
    output
}

#[cfg(test)]
mod tests;
