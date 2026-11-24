use linex_application::workflow::outbox::SyncHealth;
use linex_application::workflow::queries::{
    DeveloperTask, DeveloperTaskEvent, ExecutionSummary, TicketPriority, ViewerTask,
    ViewerTaskEvent,
};
use linex_domain::{
    DomainEventId, ExecutionId, ProjectId, SettingsRevisionId, TaskId, UserId, UtcTimestamp,
    workflow::TaskScheduling,
};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Serialize, ToSchema)]
pub struct TaskSchedulingResponse {
    pub status: &'static str,
    pub pause_reason: Option<&'static str>,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub pause_until: Option<UtcTimestamp>,
}

impl From<TaskScheduling> for TaskSchedulingResponse {
    fn from(value: TaskScheduling) -> Self {
        Self {
            status: value.status.as_str(),
            pause_reason: value
                .reason
                .map(linex_domain::workflow::PauseReason::as_str),
            pause_until: value.until,
        }
    }
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskPriorityResponse {
    Urgent,
    High,
    Medium,
    Low,
    None,
}

#[derive(Serialize, ToSchema)]
pub struct TaskResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: TaskId,
    #[schema(value_type = String, format = "uuid")]
    pub project_id: ProjectId,
    pub work_item_id: String,
    pub title: Option<String>,
    pub priority: Option<TaskPriorityResponse>,
    pub lifecycle_state: &'static str,
    pub scheduling: TaskSchedulingResponse,
    pub revision: i64,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: UtcTimestamp,
    #[schema(value_type = String, format = "date-time")]
    pub updated_at: UtcTimestamp,
    pub plane_sync: Option<TaskSyncResponse>,
}

#[derive(Serialize, ToSchema)]
pub struct TaskSyncResponse {
    pub status: TaskSyncStatusResponse,
    pub disposition: &'static str,
    pub diagnostic_code: Option<String>,
}

#[derive(Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum TaskSyncStatusResponse {
    SyncPending,
    Synchronized,
    SyncFailed,
}

impl From<ViewerTask> for TaskResponse {
    fn from(task: ViewerTask) -> Self {
        Self {
            id: task.status.id,
            project_id: task.status.project_id,
            work_item_id: task.work_item_id,
            title: task.title,
            priority: task.priority.map(|priority| match priority {
                TicketPriority::Urgent => TaskPriorityResponse::Urgent,
                TicketPriority::High => TaskPriorityResponse::High,
                TicketPriority::Medium => TaskPriorityResponse::Medium,
                TicketPriority::Low => TaskPriorityResponse::Low,
                TicketPriority::None => TaskPriorityResponse::None,
            }),
            lifecycle_state: task.status.lifecycle.as_str(),
            scheduling: task.status.scheduling.into(),
            revision: task.status.revision.get(),
            created_at: task.status.created_at,
            updated_at: task.updated_at,
            plane_sync: task.sync.map(|value| TaskSyncResponse {
                status: match value.status {
                    SyncHealth::Pending => TaskSyncStatusResponse::SyncPending,
                    SyncHealth::Synchronized => TaskSyncStatusResponse::Synchronized,
                    SyncHealth::Failed => TaskSyncStatusResponse::SyncFailed,
                },
                disposition: value.disposition.as_str(),
                diagnostic_code: value.diagnostic_code,
            }),
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DeveloperTaskResponse {
    pub task: TaskResponse,
    pub author: Option<String>,
    #[schema(value_type = String, format = "uuid")]
    pub settings_revision_id: SettingsRevisionId,
    pub executions: Vec<TaskExecutionResponse>,
    pub has_older_executions: bool,
    pub allowed_actions: Vec<&'static str>,
    pub merge_head: Option<String>,
}

impl From<DeveloperTask> for DeveloperTaskResponse {
    fn from(value: DeveloperTask) -> Self {
        Self {
            task: value.operational.into(),
            author: value.author,
            settings_revision_id: value.settings_revision,
            executions: value.executions.into_iter().map(Into::into).collect(),
            has_older_executions: value.older_executions,
            allowed_actions: value
                .allowed_actions
                .into_iter()
                .map(linex_domain::workflow::TaskCommandKind::as_str)
                .collect(),
            merge_head: value.merge_head,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaskExecutionResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: ExecutionId,
    pub attempt_number: i64,
    pub attempt_type: &'static str,
    pub phase: &'static str,
    #[schema(value_type = String, format = "uuid")]
    pub settings_revision_id: SettingsRevisionId,
    #[schema(value_type = String, format = "date-time")]
    pub created_at: UtcTimestamp,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub started_at: Option<UtcTimestamp>,
    #[schema(value_type = Option<String>, format = "date-time")]
    pub ended_at: Option<UtcTimestamp>,
}

impl From<ExecutionSummary> for TaskExecutionResponse {
    fn from(value: ExecutionSummary) -> Self {
        Self {
            id: value.id,
            attempt_number: value.attempt_number,
            attempt_type: value.attempt_type.as_str(),
            phase: value.phase.as_str(),
            settings_revision_id: value.settings_revision,
            created_at: value.created_at,
            started_at: value.started_at,
            ended_at: value.ended_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaskEventResponse {
    #[schema(value_type = String, format = "uuid")]
    pub id: DomainEventId,
    pub revision: i64,
    pub prior_state: Option<&'static str>,
    pub lifecycle_state: &'static str,
    pub scheduling: TaskSchedulingResponse,
    pub origin: &'static str,
    pub reason_code: &'static str,
    #[schema(value_type = String, format = "date-time")]
    pub recorded_at: UtcTimestamp,
}

impl From<ViewerTaskEvent> for TaskEventResponse {
    fn from(value: ViewerTaskEvent) -> Self {
        Self {
            id: value.id,
            revision: value.revision.get(),
            prior_state: value
                .before
                .map(linex_domain::workflow::TaskLifecycle::as_str),
            lifecycle_state: value.lifecycle.as_str(),
            scheduling: value.scheduling.into(),
            origin: value.origin.as_str(),
            reason_code: value.reason,
            recorded_at: value.recorded_at,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct DeveloperTaskEventResponse {
    pub event: TaskEventResponse,
    #[schema(value_type = Option<String>, format = "uuid")]
    pub actor_user_id: Option<UserId>,
    #[schema(value_type = Option<String>, format = "uuid")]
    pub command_id: Option<DomainEventId>,
}

impl From<DeveloperTaskEvent> for DeveloperTaskEventResponse {
    fn from(value: DeveloperTaskEvent) -> Self {
        Self {
            event: value.operational.into(),
            actor_user_id: value.actor,
            command_id: value.command,
        }
    }
}

#[derive(Serialize, ToSchema)]
pub struct TaskPageResponse {
    pub items: Vec<TaskResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct TaskTimelineResponse {
    pub items: Vec<TaskEventResponse>,
    pub next_cursor: Option<String>,
}

#[derive(Serialize, ToSchema)]
pub struct DeveloperTaskTimelineResponse {
    pub items: Vec<DeveloperTaskEventResponse>,
    pub next_cursor: Option<String>,
}
