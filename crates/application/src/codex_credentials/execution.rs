//! Internal Manager-side credential use. The worker transport must first
//! authenticate the generation and authorize the execution capability.

use linex_domain::{
    CorrelationId, CredentialVersionId, DomainEventId, ExecutionId, OrganizationId, ProjectId,
    TaskId, UtcTimestamp,
    workflow::{PauseReason, TaskScheduling},
};

use crate::{
    BoxFuture, ProtocolSecret,
    connections::{ConnectionHealth, CredentialEncryption},
    ports::providers::CodexRefreshValidator,
};

use super::CodexCredentialKind;

pub const MAX_REFRESH_CONFLICTS: i16 = 2;

/// Identifies one assignment previously authorized by Manager orchestration.
/// The repository rechecks these bindings against the authoritative runtime.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionCredentialScope {
    pub organization: OrganizationId,
    pub project: ProjectId,
    pub task: TaskId,
    pub execution: ExecutionId,
    pub assignment: DomainEventId,
    pub fence: i64,
    pub correlation: CorrelationId,
}

impl ExecutionCredentialScope {
    #[must_use]
    pub const fn tenant_context(self) -> crate::TenantContext {
        crate::TenantContext::manager(self.organization, self.correlation)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CheckedOutGeneration {
    pub scope: ExecutionCredentialScope,
    pub version: CredentialVersionId,
    pub kind: CodexCredentialKind,
    pub generation: i64,
    pub serial: i64,
}

impl CheckedOutGeneration {
    #[must_use]
    pub fn may_restart(self, retry_used: bool, current: i64) -> bool {
        !retry_used && self.kind == CodexCredentialKind::ChatGpt && current > self.generation
    }

    #[must_use]
    pub fn can_report(self, refresh_stored: bool, current: i64) -> bool {
        self.generation == current
            || (refresh_stored && self.generation.checked_add(1) == Some(current))
    }
}

#[derive(Debug)]
pub struct ExecutionCredential {
    pub checked_out: CheckedOutGeneration,
    pub material: ProtocolSecret,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CredentialUseFailure {
    AssignmentUnavailable,
    CredentialUnavailable,
    AlreadyCheckedOut,
    AuthenticationFailed,
    InvalidRefresh,
    RefreshSaveFailed,
    Unavailable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RefreshDisposition {
    Stored,
    Superseded,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RateObservation {
    pub used_percent: Option<u8>,
    pub resets_at: Option<UtcTimestamp>,
    pub limited: Option<bool>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UsageObservation {
    pub health: ConnectionHealth,
    pub successful_use: bool,
    pub rate: RateObservation,
}

/// Independent scheduling overlay. The caller retains any other gate and
/// uses its normal queued transition when this overlay changes.
#[must_use]
pub fn credential_pause(
    health: ConnectionHealth,
    rate: RateObservation,
    now: UtcTimestamp,
) -> Option<TaskScheduling> {
    let limited = rate.limited == Some(true) || health == ConnectionHealth::RateLimited;
    if !matches!(
        health,
        ConnectionHealth::Healthy | ConnectionHealth::RateLimited
    ) {
        return Some(TaskScheduling::paused(
            PauseReason::CredentialUnhealthy,
            None,
        ));
    }
    if limited && rate.resets_at.is_none_or(|reset| reset > now) {
        return Some(TaskScheduling::paused(
            PauseReason::CredentialRateLimited,
            rate.resets_at,
        ));
    }
    None
}

#[must_use]
pub fn queued_scheduling(
    current: TaskScheduling,
    project_enabled: bool,
    pause: Option<TaskScheduling>,
) -> TaskScheduling {
    match current.reason {
        Some(PauseReason::CredentialRateLimited | PauseReason::CredentialUnhealthy) | None => {
            if project_enabled {
                pause.unwrap_or(TaskScheduling::ELIGIBLE)
            } else {
                TaskScheduling::paused(PauseReason::PrerequisitesUnavailable, None)
            }
        }
        Some(_) => current,
    }
}

pub trait ExecutionCredentialRepository: Send + Sync {
    fn checkout<'a>(
        &'a self,
        scope: ExecutionCredentialScope,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<ExecutionCredential, CredentialUseFailure>>;

    fn retry_after_stale_auth<'a>(
        &'a self,
        previous: CheckedOutGeneration,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<ExecutionCredential, CredentialUseFailure>>;

    /// A separately committed execution result is independent of this
    /// write and its failure record.
    fn save_refresh<'a>(
        &'a self,
        previous: CheckedOutGeneration,
        bundle: ProtocolSecret,
        validator: &'a dyn CodexRefreshValidator,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<RefreshDisposition, CredentialUseFailure>>;

    fn observe_use(
        &self,
        checked_out: CheckedOutGeneration,
        observation: UsageObservation,
    ) -> BoxFuture<'_, Result<bool, CredentialUseFailure>>;
}
