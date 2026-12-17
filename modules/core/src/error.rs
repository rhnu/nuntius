use crate::{DomainError, diagnostics};

/// Stable public failure categories exclude private Discord request URLs.
#[derive(Debug, thiserror::Error)]
pub enum BotError {
    #[error("user is not authorized for this operation")]
    NoPermission,
    #[error("command module is disabled")]
    ModuleDisabled,
    #[error(transparent)]
    Input(#[from] DomainError),
    #[error("database operation failed")]
    Storage,
    #[error("Discord operation failed (status {status:?}, code {code:?})")]
    Discord {
        status: Option<u16>,
        code: Option<u64>,
    },
    #[error("image download failed")]
    ImageDownload,
    #[error("image exceeds upload limit")]
    ImageSize,
    #[error("attachment is not an image")]
    ImageType,
    #[error("invalid or empty LaTeX formula")]
    InvalidLatex,
    #[error("LaTeX parsing failed")]
    LatexDiagnostic(diagnostics::LatexDiagnostic),
    #[error("LaTeX input or rendered dimensions exceed the limit")]
    LatexSize,
    #[error("formula renderer is busy")]
    LatexBusy,
    #[error("formula rendering failed or timed out")]
    LatexRender,
    #[error("unknown tarot deck or spread")]
    InvalidTarot,
    #[error("tarot renderer is busy")]
    TarotBusy,
    #[error("tarot rendering failed")]
    TarotRender,
    #[error("reply session expired")]
    ExpiredSession,
    #[error("quick reply does not exist")]
    ReplyMissing,
    #[error("quick reply name already exists")]
    DuplicateReply,
    #[error("invalid quick reply name")]
    ReplyName,
    #[error("no quick replies saved")]
    NoReplies,
    #[error("reply target is in another channel")]
    WrongChannel,
    #[error("unsupported interaction context")]
    UnsupportedContext,
    #[error("delivery rolled back because automatic deletion could not be scheduled")]
    DeliveryRevoked,
    #[error("message delivered without TTL tracking; rollback also failed")]
    DeliveryUntracked,
    #[error("channel does not permit public interaction messages")]
    PublicDeliveryDenied,
    #[error("token encryption failed")]
    Encryption,
    #[error("host is busy or shutting down")]
    Busy,
    #[error("delivery result is unknown; do not resend automatically")]
    DeliveryUnknown,
    #[error("delivery action has already been claimed")]
    DuplicateDelivery,
    #[error("invalid Discord response")]
    InvalidResponse,
    #[error("{action}: {kind}")]
    Context {
        action: String,
        kind: Box<Self>,
        #[source]
        source: anyhow::Error,
        span: Box<tracing_error::SpanTrace>,
    },
}

impl BotError {
    /// Add safe diagnostic information at the boundary that knows the operation.
    /// Request data, URLs and access tokens must be removed before wrapping SDK errors.
    #[must_use]
    pub fn context(self, action: impl Into<String>, source: impl Into<anyhow::Error>) -> Self {
        Self::Context {
            action: action.into(),
            kind: Box::new(self),
            source: source.into(),
            span: Box::new(tracing_error::SpanTrace::capture()),
        }
    }

    /// Preserve the classification even when diagnostics have been attached.
    pub fn kind(&self) -> &Self {
        if let Self::Context { kind, .. } = self {
            kind.kind()
        } else {
            self
        }
    }

    pub fn cause(&self) -> Option<&anyhow::Error> {
        if let Self::Context { source, .. } = self {
            Some(source)
        } else {
            None
        }
    }

    pub fn discord_status(&self) -> Option<u16> {
        if let Self::Discord { status, .. } = self.kind() {
            *status
        } else {
            None
        }
    }

    pub fn discord_code(&self) -> Option<u64> {
        if let Self::Discord { code, .. } = self.kind() {
            *code
        } else {
            None
        }
    }

    /// Render causes and the asynchronous span trace only at the logging boundary.
    pub fn report(&self) -> String {
        use std::fmt::Write as _;
        let mut result = self.to_string();
        let mut current = self;
        while let Self::Context {
            kind, source, span, ..
        } = current
        {
            write!(result, "\n{source:?}").expect("writing to String is infallible");
            if span.status() == tracing_error::SpanTraceStatus::CAPTURED {
                write!(result, "\n{span}").expect("writing to String is infallible");
            }
            current = kind;
        }
        result
    }
}
