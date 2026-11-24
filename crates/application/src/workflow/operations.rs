//! Browser operations derive their status from committed command and job facts.

use linex_domain::{
    AdministrativeReason, DomainEventId, Revision, TaskId, UtcTimestamp,
    workflow::{TaskCommandKind, TaskLifecycle},
};

use crate::{AuthorizationGrant, BoxFuture, PlatformAdminContext, ViewProjectSourceContent};

use super::{
    CommandRecord, WorkflowFailure,
    transitions::{CommandFacts, CommandReceipt, TaskCommandCapability},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TaskOperationState {
    Accepted,
    Applied,
    Failed,
    Superseded,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandProgress {
    Pending,
    Applied,
    Failed,
    Superseded,
}

impl CommandProgress {
    #[must_use]
    pub const fn state(self) -> TaskOperationState {
        match self {
            Self::Pending => TaskOperationState::Accepted,
            Self::Applied => TaskOperationState::Applied,
            Self::Failed => TaskOperationState::Failed,
            Self::Superseded => TaskOperationState::Superseded,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskOperation {
    pub id: DomainEventId,
    pub task: TaskId,
    pub kind: TaskCommandKind,
    pub accepted_revision: Revision,
    pub progress: CommandProgress,
    pub accepted_at: UtcTimestamp,
    pub settled_at: Option<UtcTimestamp>,
}

pub trait BrowserTaskOperations: Send + Sync {
    fn execute_browser_command<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        command: CommandRecord,
        expected_state: TaskLifecycle,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>>;
}

pub trait TaskOperationQueries: Send + Sync {
    fn task_operation(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        id: DomainEventId,
    ) -> BoxFuture<'_, Result<TaskOperation, WorkflowFailure>>;
}

pub trait PlatformBrowserTaskOperations: Send + Sync {
    fn execute_browser_command_as_admin<C: TaskCommandCapability>(
        &self,
        grant: AuthorizationGrant<C>,
        reason: AdministrativeReason,
        command: CommandRecord,
        expected_state: TaskLifecycle,
    ) -> BoxFuture<'_, Result<CommandReceipt, WorkflowFailure>>;
}

pub trait PlatformTaskOperationQueries: Send + Sync {
    fn task_operation_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        task: TaskId,
        id: DomainEventId,
    ) -> BoxFuture<'_, Result<TaskOperation, WorkflowFailure>>;
}
