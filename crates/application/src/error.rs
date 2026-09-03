//! Application-owned internal diagnostics and public-safe projection.

use core::fmt;
use std::error::Error;

use linex_domain::{ErrorCode, PublicError};
use thiserror::Error;

struct RedactedSource {
    inner: Box<dyn Error + Send + Sync + 'static>,
}

impl RedactedSource {
    fn new(source: impl Error + Send + Sync + 'static) -> Self {
        Self {
            inner: Box::new(source),
        }
    }

    #[allow(
        dead_code,
        reason = "application diagnostics may inspect this only in a restricted sink"
    )]
    fn inner(&self) -> &(dyn Error + Send + Sync + 'static) {
        self.inner.as_ref()
    }
}

impl fmt::Debug for RedactedSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("<redacted internal source>")
    }
}

impl fmt::Display for RedactedSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("internal source redacted")
    }
}

impl Error for RedactedSource {}

/// An application-layer failure with a safe public projection and restricted detail.
///
/// Internal diagnostics are deliberately not serializable. A caller must first
/// project the error to [`PublicError`] before crossing a transport boundary.
///
/// ```compile_fail,E0277
/// use linex_application::DiagnosticError;
/// use linex_domain::{CorrelationId, ErrorCode, PublicError};
///
/// let diagnostic = DiagnosticError::new(
///     PublicError::new(ErrorCode::PolicyViolation, CorrelationId::generate()),
///     "verification",
///     "restricted detail",
/// );
/// let _serialized = serde_json::to_string(&diagnostic);
/// ```
#[derive(Error)]
#[error("{public}")]
pub struct DiagnosticError {
    public: PublicError,
    diagnostic_kind: &'static str,
    private_detail: String,
    #[source]
    source: Option<RedactedSource>,
}

impl DiagnosticError {
    /// Creates an internal diagnostic without a lower-layer source.
    #[must_use]
    pub fn new(
        public: PublicError,
        diagnostic_kind: &'static str,
        private_detail: impl Into<String>,
    ) -> Self {
        Self {
            public,
            diagnostic_kind,
            private_detail: private_detail.into(),
            source: None,
        }
    }

    /// Creates an internal diagnostic retaining a typed source for restricted use.
    #[must_use]
    pub fn with_source(
        public: PublicError,
        diagnostic_kind: &'static str,
        private_detail: impl Into<String>,
        source: impl Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            public,
            diagnostic_kind,
            private_detail: private_detail.into(),
            source: Some(RedactedSource::new(source)),
        }
    }

    /// Returns the only representation permitted to cross a public boundary.
    #[must_use]
    pub const fn public(&self) -> &PublicError {
        &self.public
    }

    /// Consumes the diagnostic and returns its public-safe projection.
    #[must_use]
    pub fn into_public(self) -> PublicError {
        self.public
    }

    /// Returns a stable low-cardinality category safe for internal routing.
    #[must_use]
    pub const fn diagnostic_kind(&self) -> &'static str {
        self.diagnostic_kind
    }

    /// Returns restricted detail for an explicitly authorized diagnostic sink.
    #[must_use]
    #[allow(
        dead_code,
        reason = "M1.3 will connect this only to a restricted diagnostic sink"
    )]
    pub(crate) fn private_detail(&self) -> &str {
        &self.private_detail
    }

    /// Returns the original typed source chain to application-owned diagnostic code.
    ///
    /// This deliberately differs from [`Error::source`], which returns a redacted,
    /// terminal wrapper so ordinary error reporters cannot print sensitive causes.
    #[must_use]
    #[allow(
        dead_code,
        reason = "M1.3 will connect this only to a restricted diagnostic sink"
    )]
    pub(crate) fn private_source(&self) -> Option<&(dyn Error + Send + Sync + 'static)> {
        self.source.as_ref().map(RedactedSource::inner)
    }

    /// Returns the stable public code without inspecting diagnostic content.
    #[must_use]
    pub const fn code(&self) -> ErrorCode {
        self.public.code()
    }
}

impl fmt::Debug for DiagnosticError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DiagnosticError")
            .field("public", &self.public)
            .field("diagnostic_kind", &self.diagnostic_kind)
            .field("private_detail", &"<redacted>")
            .field("source", &self.source.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;

    use linex_domain::{CorrelationId, ErrorCode, PublicError};
    use thiserror::Error;

    use super::DiagnosticError;

    #[derive(Debug, Error)]
    #[error("restricted inner cause")]
    struct InnerCause;

    #[derive(Debug, Error)]
    #[error("restricted outer cause")]
    struct OuterCause {
        #[source]
        source: InnerCause,
    }

    #[test]
    fn restricted_diagnostics_retain_the_typed_source_chain() {
        let diagnostic = DiagnosticError::with_source(
            PublicError::new(ErrorCode::PolicyViolation, CorrelationId::generate()),
            "verification",
            "restricted detail",
            OuterCause { source: InnerCause },
        );

        let outer = diagnostic
            .private_source()
            .and_then(|source| source.downcast_ref::<OuterCause>())
            .expect("the original typed source is retained for restricted diagnostics");
        assert!(
            outer
                .source()
                .and_then(|source| source.downcast_ref::<InnerCause>())
                .is_some(),
            "the original nested source chain remains traversable"
        );
    }
}
