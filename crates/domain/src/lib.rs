//! Framework-independent domain primitives for Linex.
//!
//! This crate deliberately has no application, transport, persistence, provider,
//! runtime, or framework dependencies.

pub mod actor;
pub mod audit;
pub mod authorization;
pub mod error;
pub mod event;
pub mod id;
pub mod identity;
pub mod tenancy;
pub mod time;

pub use actor::{Actor, SystemActor};
pub use audit::{AuditAction, AuditEvent, AuditScope, AuditState, AuditTargetType};
pub use authorization::CapabilityCode;
pub use error::{ErrorCode, PublicError, UnknownErrorCode};
pub use event::{DomainEvent, DomainEventPayload, TenantEventEnvelope};
pub use id::{
    AuditEventId, ConnectionOperationId, CorrelationId, CredentialKeyRotationId,
    CredentialVersionId, DomainEventId, ExecutionId, IdempotencyRecordId, InvalidUuidV7,
    MembershipId, OAuthAttemptId, OrganizationId, ProjectId, ProjectRoleAssignmentId,
    ProviderConnectionId, ProviderEffectId, SessionId, TaskId, UserId,
};
pub use identity::{
    DisplayName, GitHubLogin, GitHubUserId, IdentityValidationError, NormalizedEmail,
    VerifiedEmail, VerifiedEmailSnapshot, VerifiedEmailStatus,
};
pub use tenancy::{
    AdministrativeReason, Organization, OrganizationName, OrganizationRole, OrganizationState,
    ProjectRole, Revision, TenancyValidationError, UserState,
};
pub use time::{TimestampError, UtcTimestamp};
pub mod project;
pub use project::*;
pub mod project_settings;
pub use id::{SecretGrantId, SecretId, SecretVersionId, SettingsRevisionId};
pub use project_settings::*;
pub mod workflow;

pub mod secrets;
