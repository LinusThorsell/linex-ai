//! Framework-independent domain primitives for Linex.
//!
//! This crate deliberately has no application, transport, persistence, provider,
//! runtime, or framework dependencies.

pub mod actor;
pub mod error;
pub mod event;
pub mod id;
pub mod time;

pub use actor::{Actor, SystemActor};
pub use error::{ErrorCode, PublicError, UnknownErrorCode};
pub use event::{DomainEvent, DomainEventPayload, TenantEventEnvelope};
pub use id::{
    CorrelationId, DomainEventId, ExecutionId, InvalidUuidV7, OrganizationId, ProjectId, TaskId,
    UserId,
};
pub use time::{TimestampError, UtcTimestamp};
