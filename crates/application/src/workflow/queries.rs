//! Bounded task read models and committed event identities.

use linex_domain::{
    AdministrativeReason, DomainEventId, ExecutionId, ProjectId, Revision, SessionId,
    SettingsRevisionId, TaskId, UserId, UtcTimestamp,
    workflow::{
        AttemptType, ExecutionPhase, TaskCommandKind, TaskLifecycle, TaskScheduling, WorkflowOrigin,
    },
};

use super::{
    TaskStatus, WorkflowFailure,
    outbox::{DeliveryDisposition, SyncHealth},
    transitions::TaskRoute,
};
use crate::{
    AuthorizationGrant, BoxFuture, OrganizationMemberContext, PlatformAdminContext,
    SessionVerifierHash, ViewProjectOperationalStatus, ViewProjectSourceContent,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketPriority {
    Urgent,
    High,
    Medium,
    Low,
    None,
}

impl TicketPriority {
    #[must_use]
    pub const fn rank(self) -> i16 {
        match self {
            Self::Urgent => 0,
            Self::High => 1,
            Self::Medium => 2,
            Self::Low => 3,
            Self::None => 4,
        }
    }

    #[must_use]
    pub const fn from_rank(rank: i16) -> Option<Self> {
        match rank {
            0 => Some(Self::Urgent),
            1 => Some(Self::High),
            2 => Some(Self::Medium),
            3 => Some(Self::Low),
            4 => Some(Self::None),
            _ => None,
        }
    }
}

/// Bounded work-item metadata from the provider's independently verified read.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TicketListMetadata {
    pub priority: Option<TicketPriority>,
    pub author: Option<crate::ports::providers::ExternalId>,
}

/// Plain-text title for the operational projection, bounded in UTF-8 bytes.
#[must_use]
pub fn operational_title(input: &str) -> Option<String> {
    let safe: String = input
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let trimmed = safe.trim();
    let end = trimmed.floor_char_boundary(512.min(trimmed.len()));
    let value = trimmed[..end].trim_end();
    (!value.is_empty()).then(|| value.to_owned())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerTask {
    pub status: TaskStatus,
    pub work_item_id: String,
    pub title: Option<String>,
    pub priority: Option<TicketPriority>,
    pub updated_at: UtcTimestamp,
    pub sync: Option<TaskSyncHealth>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskSyncHealth {
    pub status: SyncHealth,
    pub disposition: DeliveryDisposition,
    pub diagnostic_code: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeveloperTask {
    pub operational: ViewerTask,
    pub author: Option<String>,
    pub settings_revision: SettingsRevisionId,
    pub executions: Vec<ExecutionSummary>,
    pub older_executions: bool,
    pub allowed_actions: Vec<TaskCommandKind>,
    pub merge_head: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionSummary {
    pub id: ExecutionId,
    pub attempt_number: i64,
    pub attempt_type: AttemptType,
    pub phase: ExecutionPhase,
    pub settings_revision: SettingsRevisionId,
    pub created_at: UtcTimestamp,
    pub started_at: Option<UtcTimestamp>,
    pub ended_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ViewerTaskEvent {
    pub id: DomainEventId,
    pub revision: Revision,
    pub before: Option<TaskLifecycle>,
    pub lifecycle: TaskLifecycle,
    pub scheduling: TaskScheduling,
    pub origin: WorkflowOrigin,
    pub reason: &'static str,
    pub recorded_at: UtcTimestamp,
}

/// Preserves the enumerated transition reasons and collapses historical
/// adapter-specific strings to the public update category.
#[must_use]
pub fn public_task_reason(stored: &str) -> &'static str {
    match stored {
        "task_created" => "task_created",
        "command_recorded" => "command_recorded",
        "execution_created" => "execution_created",
        _ => linex_domain::workflow::task::TaskReason::parse(stored).map_or(
            "task_updated",
            linex_domain::workflow::task::TaskReason::as_str,
        ),
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DeveloperTaskEvent {
    pub operational: ViewerTaskEvent,
    pub actor: Option<UserId>,
    pub command: Option<DomainEventId>,
}

/// A later notification consumer deduplicates on this committed identity and
/// authorizes each prospective recipient against the current task scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CommittedTaskEvent {
    pub target: TaskRoute,
    pub id: DomainEventId,
    pub revision: Revision,
}

impl CommittedTaskEvent {
    #[must_use]
    pub const fn from_event(target: TaskRoute, event: &ViewerTaskEvent) -> Self {
        Self {
            target,
            id: event.id,
            revision: event.revision,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskPosition {
    pub priority_band: i16,
    pub created_at: UtcTimestamp,
    pub id: TaskId,
}

impl ViewerTask {
    #[must_use]
    pub const fn position(&self) -> TaskPosition {
        let priority_band = match self.priority {
            Some(TicketPriority::Urgent) => 0,
            Some(TicketPriority::High) => 1,
            Some(TicketPriority::Medium) => 2,
            _ => 3,
        };
        TaskPosition {
            priority_band,
            created_at: self.status.created_at,
            id: self.status.id,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskPageSize(u16);

impl TaskPageSize {
    #[must_use]
    pub const fn new(size: u16) -> Option<Self> {
        if size >= 1 && size <= 100 {
            Some(Self(size))
        } else {
            None
        }
    }

    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

#[derive(Clone, Debug)]
pub struct TaskPageQuery {
    pub project: Option<ProjectId>,
    pub lifecycle: Option<TaskLifecycle>,
    pub author: Option<String>,
    pub search: Option<String>,
    pub after: Option<TaskPosition>,
    pub size: TaskPageSize,
}

#[derive(Clone, Debug)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_more: bool,
}

#[derive(Clone, Copy)]
pub struct TimelineQuery {
    pub after: Option<Revision>,
    pub size: TaskPageSize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskSnapshot<T> {
    pub task: T,
    pub authorization_generation: i64,
}

/// The original browser session binding retained across task I/O.
#[derive(Clone, Copy, Debug)]
pub struct TaskBrowserSession {
    pub id: SessionId,
    pub verifier: SessionVerifierHash,
}

pub trait TaskQueries: Send + Sync {
    fn resolve_task(
        &self,
        member: OrganizationMemberContext,
        task: TaskId,
    ) -> BoxFuture<'_, Result<ProjectId, WorkflowFailure>>;
    fn list_tasks(
        &self,
        member: OrganizationMemberContext,
        query: TaskPageQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTask>, WorkflowFailure>>;
    fn viewer_task(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>>;
    fn developer_task(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<DeveloperTask>, WorkflowFailure>>;
    fn developer_stream_snapshot(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>>;
    fn viewer_stream_snapshot(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>>;
    fn viewer_timeline(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTaskEvent>, WorkflowFailure>>;
    fn developer_timeline(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<DeveloperTaskEvent>, WorkflowFailure>>;
}

pub trait PlatformTaskQueries: Send + Sync {
    fn stream_snapshot_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        session: TaskBrowserSession,
    ) -> BoxFuture<'_, Result<TaskSnapshot<ViewerTask>, WorkflowFailure>>;
    fn list_tasks_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        query: TaskPageQuery,
    ) -> BoxFuture<'_, Result<Page<ViewerTask>, WorkflowFailure>>;
    fn task_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskSnapshot<DeveloperTask>, WorkflowFailure>>;
    fn timeline_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        query: TimelineQuery,
    ) -> BoxFuture<'_, Result<Page<DeveloperTaskEvent>, WorkflowFailure>>;
}

/// Reads committed notification candidates through a recipient's current
/// operational grant. The adapter rechecks permission for the exact task.
///
/// # Errors
///
/// Returns a scoped workflow failure if the current recipient cannot observe
/// the task or a durable page cannot be read.
pub async fn notification_candidates(
    repository: &(impl TaskQueries + ?Sized),
    recipient: AuthorizationGrant<ViewProjectOperationalStatus>,
    task: TaskId,
    query: TimelineQuery,
) -> Result<Page<CommittedTaskEvent>, WorkflowFailure> {
    let organization = recipient.scope().organization_id();
    let project = recipient
        .scope()
        .project_id()
        .ok_or(crate::TenancyFailure::Forbidden)?;
    let target = TaskRoute {
        organization,
        project,
        task,
    };
    let page = repository.viewer_timeline(recipient, task, query).await?;
    Ok(Page {
        items: page
            .items
            .iter()
            .map(|event| CommittedTaskEvent::from_event(target, event))
            .collect(),
        has_more: page.has_more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operational_text_bounds_preserve_utf8_and_collapse_unknown_reasons() {
        assert_eq!(
            operational_title(" \thello\u{0000}title\r ").as_deref(),
            Some("hello title")
        );
        assert_eq!(operational_title("\u{0000}\n"), None);
        let long = format!("{}界", "x".repeat(511));
        assert_eq!(operational_title(&long).unwrap().len(), 511);
        assert_eq!(
            public_task_reason("merge_head_changed"),
            "merge_head_changed"
        );
        assert_eq!(
            public_task_reason("synthetic_source_canary"),
            "task_updated"
        );
    }
}
