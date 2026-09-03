use std::{error::Error, fmt};

use linex_application::{Clock, DiagnosticError};
use linex_domain::{CorrelationId, ErrorCode, PublicError, UtcTimestamp};

#[derive(Clone, Copy)]
struct FixedClock(UtcTimestamp);

impl Clock for FixedClock {
    fn now(&self) -> UtcTimestamp {
        self.0
    }
}

#[derive(Debug)]
struct PrivateSource;

impl fmt::Display for PrivateSource {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("INTERNAL_CANARY_MATERIAL")
    }
}

impl Error for PrivateSource {}

#[test]
fn clock_is_injectable_and_deterministic() {
    let expected = "2026-09-03T12:34:56.123456Z"
        .parse::<UtcTimestamp>()
        .expect("fixture timestamp is valid");
    let clock: &dyn Clock = &FixedClock(expected);

    assert_eq!(clock.now(), expected);
    assert_eq!(clock.now(), expected);
}

#[test]
fn diagnostic_formatting_and_public_projection_exclude_private_detail_and_source() {
    let correlation_id = CorrelationId::generate();
    let public = PublicError::new(ErrorCode::PolicyViolation, correlation_id);
    let diagnostic = DiagnosticError::with_source(
        public,
        "verification",
        "PRIVATE_DETAIL_CANARY",
        PrivateSource,
    );

    for representation in [diagnostic.to_string(), format!("{diagnostic:?}")] {
        assert!(!representation.contains("PRIVATE_DETAIL_CANARY"));
        assert!(!representation.contains("INTERNAL_CANARY_MATERIAL"));
        assert!(representation.contains("policy_violation"));
        assert!(representation.contains(&correlation_id.to_string()));
    }
    let source = diagnostic
        .source()
        .expect("diagnostic retains a safe source wrapper");
    for representation in [source.to_string(), format!("{source:?}")] {
        assert!(!representation.contains("PRIVATE_DETAIL_CANARY"));
        assert!(!representation.contains("INTERNAL_CANARY_MATERIAL"));
        assert!(representation.contains("redacted"));
    }
    assert!(source.source().is_none());

    let projected = diagnostic.into_public();
    let serialized = serde_json::to_string(&projected).expect("public error serializes");
    assert!(!serialized.contains("PRIVATE_DETAIL_CANARY"));
    assert!(!serialized.contains("INTERNAL_CANARY_MATERIAL"));
    assert_eq!(projected.code(), ErrorCode::PolicyViolation);
}
