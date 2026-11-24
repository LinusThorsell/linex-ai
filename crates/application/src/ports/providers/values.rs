//! Bounded, non-serializable provider boundary values and safe observations.

use core::fmt;
use linex_domain::{OrganizationId, ProviderConnectionId, ProviderEffectId, UtcTimestamp};
use thiserror::Error;

/// No input or payload is reflected by validation failures.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("invalid bounded provider value")]
pub struct InvalidProviderValue;

macro_rules! bounded_text {
    ($name:ident, $max:expr) => {
        #[derive(Clone, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);
        impl $name {
            /// # Errors
            /// Rejects empty, oversized, or NUL-containing UTF-8.
            pub fn new(value: impl Into<String>) -> Result<Self, InvalidProviderValue> {
                let value = value.into();
                if value.is_empty() || value.len() > $max || value.contains('\0') {
                    return Err(InvalidProviderValue);
                }
                Ok(Self(value))
            }
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(<redacted>)"))
            }
        }
    };
}

bounded_text!(ExternalId, 256);
bounded_text!(UntrustedText, 32_768);
bounded_text!(Continuation, 1024);
bounded_text!(VersionLabel, 128);
bounded_text!(RefName, 256);

/// Provider resource namespace; all fields are routing facts, not authority.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ResourceScope {
    pub organization_id: OrganizationId,
    pub connection_id: ProviderConnectionId,
    pub namespace: ExternalId,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Resource {
    pub scope: ResourceScope,
    pub id: ExternalId,
}

/// Explicit bounds; no silent clamping. Default is 25, maximum is 100.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PageLimit(u8);
impl PageLimit {
    /// # Errors
    /// Rejects zero and values over 100.
    pub fn new(value: u8) -> Result<Self, InvalidProviderValue> {
        if (1..=100).contains(&value) {
            Ok(Self(value))
        } else {
            Err(InvalidProviderValue)
        }
    }
    #[must_use]
    pub const fn get(self) -> usize {
        self.0 as usize
    }
}
impl Default for PageLimit {
    fn default() -> Self {
        Self(25)
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PageRequest {
    pub limit: PageLimit,
    pub continuation: Option<Continuation>,
}

/// Stable snapshot traversal under fixture semantics; continuations must be
/// adapter-validated for operation, full scope, snapshot/expiry and page bound.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderPage<T> {
    pub items: Vec<T>,
    pub next: Option<Continuation>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderKind {
    Ticket,
    Git,
    Compute,
    Agent,
    Object,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Operation {
    TicketProjects,
    TicketLabels,
    TicketStates,
    TicketLabelCreate,
    TicketWebhookVerify,
    TicketList,
    TicketRead,
    TicketComment,
    TicketCommentRead,
    GitList,
    GitRead,
    GitHead,
    GitPublish,
    GitPullRequestRead,
    GitMergeRequirements,
    GitMerge,
    GitMergeRead,
    GitComment,
    GitCommentRead,
    GitCollaboration,
    GitInstallationAuthorization,
    GitInstallationRead,
    GitSetupRead,
    ComputeAvailability,
    ComputeCreate,
    ComputeObserve,
    ComputeActionObserve,
    ComputeDelete,
    AgentInvoke,
    AgentObserve,
    AgentCancel,
    ObjectPut,
    ObjectMetadata,
    ObjectRead,
    ObjectDelete,
}

/// Safe observations only. None means unknown, not zero or a verified default.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RateObservation {
    pub remaining: Option<u32>,
    pub reset_at: Option<UtcTimestamp>,
    pub retry_after_seconds: Option<u32>,
}

/// Kept separate from normalized values and never automatically a public DTO.
/// Even bounded provider identifiers are redacted: providers can echo content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderMetadata {
    pub provider: ProviderKind,
    pub operation: Operation,
    pub request_id: Option<ExternalId>,
    pub delivery_id: Option<ExternalId>,
    pub action_id: Option<ExternalId>,
    pub requested_version: Option<VersionLabel>,
    pub observed_version: Option<VersionLabel>,
    pub rate: RateObservation,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Observation<T> {
    pub value: T,
    pub metadata: ProviderMetadata,
}
pub type ProviderResult<T> = Result<Observation<T>, ProviderFailure>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FailureKind {
    Denied,
    Missing,
    InvalidData,
    Throttled,
    Transient,
    Permanent,
    InvalidContinuation,
    ExpiredContinuation,
    Unsupported,
    InvalidInput,
    Conflict,
}

/// Unknown means the effect MAY have happened. Never retry it as a rejection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectCertainty {
    Rejected,
    Unknown,
}

/// Layer-owned error: no response body, credential, dynamic message or source
/// chain can cross this boundary. Adapters retain restricted diagnostics locally.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
#[error("provider operation failed: {kind:?} ({certainty:?})")]
pub struct ProviderFailure {
    pub kind: FailureKind,
    pub certainty: EffectCertainty,
    pub metadata: Box<ProviderMetadata>,
}

/// Low-cardinality projection suitable for ordinary logs. No arbitrary strings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SafeProviderDiagnostic {
    pub provider: ProviderKind,
    pub operation: Operation,
    pub kind: FailureKind,
    pub certainty: EffectCertainty,
    pub requested_version_known: bool,
    pub observed_version_known: bool,
    pub rate: RateObservation,
}
impl ProviderFailure {
    #[must_use]
    pub fn safe_diagnostic(&self) -> SafeProviderDiagnostic {
        SafeProviderDiagnostic {
            provider: self.metadata.provider,
            operation: self.metadata.operation,
            kind: self.kind,
            certainty: self.certainty,
            requested_version_known: self.metadata.requested_version.is_some(),
            observed_version_known: self.metadata.observed_version.is_some(),
            rate: self.metadata.rate.clone(),
        }
    }
}

/// Native idempotency and marker reconciliation are different observations.
/// Neither implies a global exactly-once guarantee.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectDeduplication {
    Native,
    Reconciled,
    NotGuaranteed,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectReceipt {
    pub effect_id: ProviderEffectId,
    pub provider_id: ExternalId,
    pub deduplication: EffectDeduplication,
}

/// Facts available on a collaboration observation. No total ordering is assumed.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservationIdentity {
    pub delivery_id: Option<ExternalId>,
    pub resource_version: Option<VersionLabel>,
    pub provider_updated_at: Option<UtcTimestamp>,
}

/// Adapter-local diagnostic buffer. Only adapter-owned, explicitly authorized
/// restricted sinks may inspect it. No public accessor or serialization API.
/// M3.1 stores nothing; ingestion owns raw webhook storage and seven-day expiry.
pub struct RestrictedDiagnostic(zeroize::Zeroizing<Vec<u8>>);
impl RestrictedDiagnostic {
    /// # Errors
    /// Rejects diagnostic material larger than 64 KiB.
    pub fn new(bytes: Vec<u8>) -> Result<Self, InvalidProviderValue> {
        if bytes.len() > 65_536 {
            return Err(InvalidProviderValue);
        }
        Ok(Self(zeroize::Zeroizing::new(bytes)))
    }
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.len()
    }
}
impl fmt::Debug for RestrictedDiagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RestrictedDiagnostic(<redacted>)")
    }
}
