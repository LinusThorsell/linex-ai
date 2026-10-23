use linex_application::ports::providers::*;
use std::{
    error::Error,
    fmt::Write as _,
    io::{self, Write},
    sync::{Arc, Mutex},
};

#[derive(Clone)]
struct Capture(Arc<Mutex<Vec<u8>>>);
impl Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
    type Writer = Self;
    fn make_writer(&'a self) -> Self {
        self.clone()
    }
}
#[test]
fn provider_diagnostics_redact_credentials_payloads_source_and_error_chains() {
    let canaries = [
        "synthetic-credential-canary",
        "synthetic-private-source-canary",
        "synthetic-raw-provider-canary",
    ];
    let content = canaries.join(" ");
    let id = ExternalId::new(content.clone()).unwrap();
    let metadata = ProviderMetadata {
        provider: ProviderKind::Agent,
        operation: Operation::AgentInvoke,
        request_id: Some(id.clone()),
        delivery_id: Some(id.clone()),
        action_id: Some(id),
        requested_version: Some(VersionLabel::new(content.clone()).unwrap()),
        observed_version: None,
        rate: RateObservation::default(),
    };
    let error = ProviderFailure {
        kind: FailureKind::InvalidData,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata),
    };
    let text = UntrustedText::new(content.clone()).unwrap();
    let claims = AgentClaims {
        summary: text.clone(),
        tests: text.clone(),
        claimed_commit: Some(text),
        claimed_push: true,
        claimed_merge: true,
    };
    let bytes = ObjectBytes::new(content.as_bytes().to_vec()).unwrap();
    let raw = RestrictedDiagnostic::new(content.as_bytes().to_vec()).unwrap();
    let safe = error.safe_diagnostic();
    assert!(safe.requested_version_known && !safe.observed_version_known);
    assert_eq!(raw.byte_len(), content.len());
    let mut formatting = format!("{error:?} {error} {safe:?} {claims:?} {bytes:?} {raw:?}");
    let mut source = error.source();
    while let Some(cause) = source {
        write!(formatting, "{cause:?} {cause}").unwrap();
        source = cause.source();
    }
    let capture = Capture(Arc::new(Mutex::new(Vec::new())));
    let subscriber = linex_manager::telemetry::subscriber("info", capture.clone()).unwrap();
    tracing::subscriber::with_default(subscriber, || {
        tracing::info!(?error, ?safe, ?claims, ?bytes, ?raw, "provider diagnostic");
    });
    let logs = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
    assert!(logs.contains("provider diagnostic"));
    for canary in canaries {
        assert!(!formatting.contains(canary));
        assert!(!logs.contains(canary));
    }
}
