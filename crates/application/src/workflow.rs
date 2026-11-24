//! Narrow workflow storage contracts. No ingestion, eligibility decision,
//! transition engine, lease loop, provider effect or worker authority is exposed.
use crate::{
    AuthorizationGrant, BoxFuture, PlatformAdminContext, StartTask, TenancyFailure,
    ViewProjectOperationalStatus, ViewProjectSourceContent,
};
use linex_domain::{
    AdministrativeReason, ConnectionOperationId, DomainEventId, ExecutionId, ProjectId,
    ProviderConnectionId, Revision, SettingsRevisionId, TaskId, UtcTimestamp,
    workflow::{
        AttemptType, ExecutionAppend, ExecutionExpectation, ExecutionPhase, ExecutionProjection,
        HistoryError, Stage, StageDisposition, TaskCommandKind, TaskLifecycle, TaskScheduling,
        WorkflowOrigin,
    },
};
use thiserror::Error;
pub mod jobs;
pub mod merge_delivery;
pub mod operations;
pub mod outbox;
pub mod plane_refresh;
pub mod publication;
pub mod queries;
pub mod reconciliation;
pub mod transitions;

#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum WorkflowFailure {
    #[error("workflow access rejected")]
    Access(TenancyFailure),
    #[error(transparent)]
    History(#[from] HistoryError),
    #[error("conflicting workflow identity")]
    Conflict,
    #[error("conflicting browser idempotency identity")]
    IdempotencyConflict,
    #[error("browser session is no longer current")]
    SessionInvalid,
    #[error("execution prerequisite unavailable")]
    PrerequisiteUnavailable,
    #[error("Plane eligibility verification was rate limited")]
    PlaneRateLimited {
        reset_at: Option<UtcTimestamp>,
        retry_after_seconds: Option<u32>,
    },
    #[error("stale workflow observation")]
    StaleObservation,
    #[error("retained branch is missing or divergent")]
    RestartRequired,
}

impl From<TenancyFailure> for WorkflowFailure {
    fn from(value: TenancyFailure) -> Self {
        Self::Access(value)
    }
}

/// Storage input, never a public arbitrary-task-creation command. M4.2 must
/// supply normalized trigger eligibility before entering this repository.
#[derive(Clone)]
pub struct TaskSeed {
    pub id: TaskId,
    pub plane_connection: ProviderConnectionId,
    pub plane_discovery: ConnectionOperationId,
    pub plane_workspace: String,
    pub plane_project: String,
    pub plane_work_item: String,
    pub settings_revision: SettingsRevisionId,
    pub settings_number: Revision,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskStatus {
    pub id: TaskId,
    pub project_id: ProjectId,
    pub lifecycle: TaskLifecycle,
    pub scheduling: TaskScheduling,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
}
#[derive(Clone)]
pub struct DeliveryRecord {
    /// New project-reference ID; connection/external ID identifies the shared
    /// provider delivery. Allocate a fresh reference ID for each routed project.
    pub id: DomainEventId,
    pub provider: DeliveryProvider,
    pub connection_id: ProviderConnectionId,
    pub external_id: String,
    pub event_kind: String,
    pub api_version: Option<String>,
    pub source_version: Option<String>,
    pub body_sha256: [u8; 32],
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryProvider {
    Plane,
    GitHub,
}
#[derive(Clone)]
pub struct CommandRecord {
    pub id: DomainEventId,
    pub task_id: TaskId,
    pub expected_revision: Revision,
    pub origin: WorkflowOrigin,
    pub kind: TaskCommandKind,
    pub source_id: String,
    pub source_version: Option<String>,
    pub provider_actor_id: Option<String>,
    pub delivery_id: Option<DomainEventId>,
    /// Caller-normalized source digest, incorporated into the Manager's canonical
    /// fingerprint together with every effect and attribution input.
    pub fingerprint: [u8; 32],
    pub instruction: Option<String>,
    pub head_sha: Option<String>,
}
#[derive(Clone)]
pub struct SnapshotItem {
    pub kind: SnapshotItemKind,
    pub source_identity: String,
    pub source_version: Option<String>,
    pub content_sha256: [u8; 32],
    pub content: String,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SnapshotItemKind {
    PlaneTitle,
    PlaneDescription,
    PlaneComment,
    PlaneAttachment,
    GitHubPr,
    GitHubDiff,
    GitHubReview,
    GitHubComment,
    GitHubCheck,
    GitState,
    PriorExecution,
    DeterministicResult,
}
impl SnapshotItemKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlaneTitle => "plane_title",
            Self::PlaneDescription => "plane_description",
            Self::PlaneComment => "plane_comment",
            Self::PlaneAttachment => "plane_attachment",
            Self::GitHubPr => "github_pr",
            Self::GitHubDiff => "github_diff",
            Self::GitHubReview => "github_review",
            Self::GitHubComment => "github_comment",
            Self::GitHubCheck => "github_check",
            Self::GitState => "git_state",
            Self::PriorExecution => "prior_execution",
            Self::DeterministicResult => "deterministic_result",
        }
    }
}
#[derive(Clone)]
pub struct ExecutionSeed {
    pub id: ExecutionId,
    pub task_id: TaskId,
    pub expected_task_revision: Revision,
    pub attempt_type: AttemptType,
    pub command_id: Option<DomainEventId>,
    pub origin: WorkflowOrigin,
    pub snapshot_id: DomainEventId,
    pub settings_revision: SettingsRevisionId,
    pub settings_number: Revision,
    pub items: Vec<SnapshotItem>,
    pub retention_days: u16,
    pub requested_cli: String,
    pub requested_model: Option<String>,
    pub requested_reasoning: Option<String>,
}
/// Structured observational fields. None of these facts is a verifier grant.
#[derive(Clone)]
pub struct StageRecord {
    pub stage: Stage,
    pub disposition: StageDisposition,
    pub exit_code: Option<i32>,
    pub base_sha: Option<String>,
    pub initial_sha: Option<String>,
    pub local_sha: Option<String>,
    pub pushed_sha: Option<String>,
    pub remote_sha: Option<String>,
    pub resolved_cli: Option<String>,
    pub resolved_model: Option<String>,
    pub resolved_reasoning: Option<String>,
    pub summary: String,
}
#[derive(Clone)]
pub struct TerminalRecord {
    pub outcome: ExecutionPhase,
    pub sealed_summary: String,
}
#[derive(Clone)]
pub struct ExecutionWrite {
    pub task_id: TaskId,
    pub execution_id: ExecutionId,
    pub expected_task_revision: Revision,
    pub expected: ExecutionExpectation,
    pub change: ExecutionAppend,
    pub reason_code: String,
    pub stage: Option<StageRecord>,
    pub terminal: Option<TerminalRecord>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CorrectionTarget {
    Definition,
    Snapshot(DomainEventId),
    Event(DomainEventId),
    Assignment(DomainEventId),
    Stage(DomainEventId),
    Result,
}
#[derive(Clone)]
pub struct ExecutionCorrection {
    pub id: DomainEventId,
    pub task_id: TaskId,
    pub execution_id: ExecutionId,
    pub target: CorrectionTarget,
    pub predecessor_id: Option<DomainEventId>,
    pub reason: String,
    pub replacement_summary: String,
}

/// Application-owned structural validation, before opening the storage write.
/// Full independently verified transition guards remain M4.3/M7.
/// # Errors
/// Rejects inconsistent kind/payload pairs and unbounded source values.
pub fn validate_execution_write(write: &ExecutionWrite) -> Result<(), WorkflowFailure> {
    let valid_reason = !write.reason_code.is_empty()
        && write.reason_code.len() <= 64
        && write.reason_code.as_bytes()[0].is_ascii_lowercase()
        && write
            .reason_code
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    let valid_payload = match write.change {
        ExecutionAppend::Stage => write.stage.is_some() && write.terminal.is_none(),
        ExecutionAppend::Terminal { outcome } => {
            write.stage.is_none()
                && write.terminal.as_ref().is_some_and(|t| {
                    t.outcome == outcome
                        && outcome.is_terminal()
                        && t.sealed_summary.len() <= 65_536
                })
        }
        _ => write.stage.is_none() && write.terminal.is_none(),
    };
    if !valid_reason || !valid_payload {
        return Err(HistoryError::InvalidInput.into());
    }
    if let Some(s) = &write.stage
        && (s.summary.len() > 32_768 || s.summary.contains('\0'))
    {
        return Err(HistoryError::InvalidInput.into());
    }
    Ok(())
}
/// # Errors
/// Rejects empty, oversized or malformed snapshot items.
pub fn validate_snapshot(items: &[SnapshotItem]) -> Result<(), WorkflowFailure> {
    if items.is_empty() || items.len() > 1000 {
        return Err(HistoryError::InvalidInput.into());
    }
    let mut total = 0_usize;
    for item in items {
        total = total
            .checked_add(item.content.len())
            .ok_or(HistoryError::InvalidInput)?;
        if item.content.len() > 262_144
            || item.content.contains('\0')
            || !valid_identifier(&item.source_identity, 256)
            || item
                .source_version
                .as_ref()
                .is_some_and(|s| !valid_identifier(s, 128))
        {
            return Err(HistoryError::InvalidInput.into());
        }
    }
    if total > 4 * 1024 * 1024 {
        return Err(HistoryError::InvalidInput.into());
    }
    Ok(())
}
#[must_use]
pub fn valid_identifier(value: &str, max: usize) -> bool {
    !value.is_empty() && value.len() <= max && !value.chars().any(char::is_control)
}

/// Each method owns one short transaction. No transport mounts this port.
/// Later application services must apply their eligibility/transition policy
/// before these narrow persistence operations; a stored fact never starts work.
pub trait WorkflowRepository: Send + Sync {
    fn create_task(
        &self,
        grant: AuthorizationGrant<StartTask>,
        seed: TaskSeed,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>>;
    fn record_delivery(
        &self,
        grant: AuthorizationGrant<StartTask>,
        record: DeliveryRecord,
    ) -> BoxFuture<'_, Result<DomainEventId, WorkflowFailure>>;
    fn record_command(
        &self,
        grant: AuthorizationGrant<StartTask>,
        record: CommandRecord,
    ) -> BoxFuture<'_, Result<DomainEventId, WorkflowFailure>>;
    fn create_execution(
        &self,
        grant: AuthorizationGrant<StartTask>,
        seed: ExecutionSeed,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>>;
    fn append_execution(
        &self,
        grant: AuthorizationGrant<StartTask>,
        write: ExecutionWrite,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>>;
    fn reconstruct_execution(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
        task: TaskId,
        execution: ExecutionId,
    ) -> BoxFuture<'_, Result<ExecutionProjection, WorkflowFailure>>;
    fn correct_execution(
        &self,
        grant: AuthorizationGrant<StartTask>,
        correction: ExecutionCorrection,
    ) -> BoxFuture<'_, Result<(), WorkflowFailure>>;
    fn task_status(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>>;
}
/// Cross-tenant inspection is a separate scoped, reasoned, audited path.
pub trait PlatformWorkflowRepository: Send + Sync {
    fn task_status_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        task: TaskId,
    ) -> BoxFuture<'_, Result<TaskStatus, WorkflowFailure>>;
}

/// Scope-local immutable settings identities loaded under the project/task locks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ExecutionPinFacts {
    pub task_settings: SettingsRevisionId,
    pub previous: Option<SettingsRevisionId>,
    pub latest_number: Option<Revision>,
}
/// # Errors
/// Rejects changed ordinary pins and restart references to a stale head.
pub fn validate_execution_pin(
    seed: &ExecutionSeed,
    facts: ExecutionPinFacts,
) -> Result<(), WorkflowFailure> {
    let valid = if facts.previous.is_none() {
        seed.attempt_type == AttemptType::Readiness && seed.settings_revision == facts.task_settings
    } else if seed.attempt_type == AttemptType::Restart {
        facts.latest_number == Some(seed.settings_number)
    } else {
        seed.attempt_type != AttemptType::Readiness
            && facts.previous == Some(seed.settings_revision)
    };
    if !valid {
        return Err(WorkflowFailure::Conflict);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use linex_domain::{
        SettingsRevisionId,
        workflow::{ExecutionAppend, ExecutionPhase},
    };
    fn item(content: &str) -> SnapshotItem {
        SnapshotItem {
            kind: SnapshotItemKind::PlaneTitle,
            source_identity: "provider/work-item/title".into(),
            source_version: Some("v1".into()),
            content_sha256: [0; 32],
            content: content.into(),
        }
    }
    fn seed(settings: SettingsRevisionId) -> ExecutionSeed {
        ExecutionSeed {
            id: ExecutionId::generate(),
            task_id: TaskId::generate(),
            expected_task_revision: Revision::new(1).unwrap(),
            attempt_type: AttemptType::Readiness,
            command_id: None,
            origin: WorkflowOrigin::Plane,
            snapshot_id: DomainEventId::generate(),
            settings_revision: settings,
            settings_number: Revision::new(1).unwrap(),
            items: vec![item("Synthetic input")],
            retention_days: 30,
            requested_cli: "synthetic-cli".into(),
            requested_model: None,
            requested_reasoning: None,
        }
    }
    #[test]
    fn snapshot_bounds_are_bytes_and_total_copy_is_bounded() {
        assert!(validate_snapshot(&[]).is_err());
        assert!(validate_snapshot(&vec![item("a"); 1001]).is_err());
        assert!(validate_snapshot(&[item(&"x".repeat(262_144))]).is_ok());
        assert!(validate_snapshot(&[item(&"é".repeat(131_073))]).is_err());
        assert!(validate_snapshot(&[item("a\0b")]).is_err());
        let mut bad = item("a");
        bad.source_version = Some("v\n1".into());
        assert!(validate_snapshot(&[bad]).is_err());
        assert!(validate_snapshot(&vec![item(&"x".repeat(262_144)); 16]).is_ok());
        assert!(validate_snapshot(&vec![item(&"x".repeat(262_144)); 17]).is_err());
    }
    #[test]
    fn ordinary_attempts_preserve_pins_and_restart_requires_the_current_head() {
        let old = SettingsRevisionId::generate();
        let new = SettingsRevisionId::generate();
        let mut attempt = seed(old);
        let initial = ExecutionPinFacts {
            task_settings: old,
            previous: None,
            latest_number: Some(Revision::new(1).unwrap()),
        };
        assert!(validate_execution_pin(&attempt, initial).is_ok());
        attempt.settings_revision = new;
        assert!(validate_execution_pin(&attempt, initial).is_err());
        let prior = ExecutionPinFacts {
            previous: Some(old),
            latest_number: Some(Revision::new(2).unwrap()),
            ..initial
        };
        attempt.settings_revision = old;
        for kind in [
            AttemptType::Implementation,
            AttemptType::Revision,
            AttemptType::Retry,
            AttemptType::CheckRepair,
            AttemptType::ConflictRepair,
        ] {
            attempt.attempt_type = kind;
            assert!(validate_execution_pin(&attempt, prior).is_ok());
            attempt.settings_revision = new;
            assert!(validate_execution_pin(&attempt, prior).is_err());
            attempt.settings_revision = old;
        }
        attempt.attempt_type = AttemptType::Restart;
        assert!(validate_execution_pin(&attempt, prior).is_err());
        attempt.settings_revision = new;
        attempt.settings_number = Revision::new(2).unwrap();
        assert!(validate_execution_pin(&attempt, prior).is_ok());
    }
    #[test]
    fn append_payloads_cannot_substitute_observations_for_terminal_facts() {
        let attempt = seed(SettingsRevisionId::generate());
        let mut write = ExecutionWrite {
            task_id: attempt.task_id,
            execution_id: attempt.id,
            expected_task_revision: attempt.expected_task_revision,
            expected: ExecutionExpectation {
                revision: 1,
                fence: 0,
                assignment_id: None,
            },
            change: ExecutionAppend::Terminal {
                outcome: ExecutionPhase::Succeeded,
            },
            reason_code: "observed_result".into(),
            stage: None,
            terminal: Some(TerminalRecord {
                outcome: ExecutionPhase::Succeeded,
                sealed_summary: "Synthetic final summary".into(),
            }),
        };
        assert!(validate_execution_write(&write).is_ok());
        write.terminal.as_mut().unwrap().outcome = ExecutionPhase::Failed;
        assert!(validate_execution_write(&write).is_err());
        write.change = ExecutionAppend::Stage;
        assert!(validate_execution_write(&write).is_err());
        write.terminal = None;
        write.change = ExecutionAppend::Phase {
            phase: ExecutionPhase::Assessing,
            deadline: None,
        };
        assert!(validate_execution_write(&write).is_ok());
        for reason in ["", "Uppercase", "has whitespace", "one\nline"] {
            write.reason_code = reason.into();
            assert!(validate_execution_write(&write).is_err());
        }
    }
}

/// Canonical v1 command fingerprint input, including every normalized effect and
/// attribution input. The adapter hashes this source-bearing material; never log it.
/// A fresh internal record ID is deliberately excluded so replicas converge.
#[must_use]
pub fn command_fingerprint_material(
    record: &CommandRecord,
    actor: linex_domain::UserId,
    organization: linex_domain::OrganizationId,
    project: ProjectId,
) -> Vec<u8> {
    fn field(output: &mut Vec<u8>, value: Option<&[u8]>) {
        match value {
            None => output.push(0),
            Some(bytes) => {
                output.push(1);
                output.extend_from_slice(
                    &u64::try_from(bytes.len())
                        .expect("bounded command field fits u64")
                        .to_be_bytes(),
                );
                output.extend_from_slice(bytes);
            }
        }
    }
    let mut output = b"linex-command-fingerprint-v1".to_vec();
    for id in [
        actor.as_uuid(),
        organization.as_uuid(),
        project.as_uuid(),
        record.task_id.as_uuid(),
    ] {
        field(&mut output, Some(id.as_bytes()));
    }
    for text in [
        Some(record.origin.as_str()),
        Some(record.kind.as_str()),
        Some(record.source_id.as_str()),
        record.source_version.as_deref(),
        record.provider_actor_id.as_deref(),
        record.instruction.as_deref(),
        record.head_sha.as_deref(),
    ] {
        field(&mut output, text.map(str::as_bytes));
    }
    field(
        &mut output,
        Some(&record.expected_revision.get().to_be_bytes()),
    );
    field(
        &mut output,
        record
            .delivery_id
            .as_ref()
            .map(|id| id.as_uuid())
            .as_ref()
            .map(|id| id.as_bytes().as_slice()),
    );
    field(&mut output, Some(&record.fingerprint));
    output
}

/// Current hierarchy check after the repository reloads membership/assignment facts.
/// # Errors
/// Denies missing project access and Viewer access to source or storage mutations.
pub fn require_workflow_access(
    owner: bool,
    role: Option<linex_domain::ProjectRole>,
    source: bool,
) -> Result<&'static str, TenancyFailure> {
    use linex_domain::ProjectRole;
    if owner {
        return Ok("owner");
    }
    match role {
        Some(ProjectRole::Operator) => Ok("operator"),
        Some(ProjectRole::Developer) => Ok("developer"),
        Some(ProjectRole::Viewer) if !source => Ok("viewer"),
        _ => Err(TenancyFailure::Forbidden),
    }
}
/// # Errors
/// Rejects malformed source identities, inconsistent origins and unbounded command input.
pub fn validate_command_record(record: &CommandRecord) -> Result<(), WorkflowFailure> {
    let provider = matches!(
        record.origin,
        WorkflowOrigin::Plane | WorkflowOrigin::GitHub
    );
    let valid_head = record.head_sha.as_ref().is_none_or(|sha| {
        matches!(sha.len(), 40 | 64)
            && sha
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
    });
    if record.origin == WorkflowOrigin::Manager
        || !valid_identifier(&record.source_id, 256)
        || record
            .source_version
            .as_ref()
            .is_some_and(|v| !valid_identifier(v, 128))
        || (record.source_version.is_none() && record.delivery_id.is_none())
        || provider != record.delivery_id.is_some()
        || record
            .provider_actor_id
            .as_ref()
            .is_some_and(|v| !valid_identifier(v, 256))
        || (record.kind == TaskCommandKind::Steer) != record.instruction.is_some()
        || record
            .instruction
            .as_ref()
            .is_some_and(|s| s.is_empty() || s.len() > 32_768 || s.contains('\0'))
        || (record.kind == TaskCommandKind::Merge) != record.head_sha.is_some()
        || !valid_head
    {
        return Err(HistoryError::InvalidInput.into());
    }
    Ok(())
}

#[cfg(test)]
mod command_contract_tests {
    use super::*;
    use linex_domain::{OrganizationId, ProjectRole, UserId};
    fn record() -> CommandRecord {
        CommandRecord {
            id: DomainEventId::generate(),
            task_id: TaskId::generate(),
            expected_revision: Revision::new(1).unwrap(),
            origin: WorkflowOrigin::Plane,
            kind: TaskCommandKind::Steer,
            source_id: "comment-one".into(),
            source_version: Some("version-one".into()),
            provider_actor_id: Some("provider-actor".into()),
            delivery_id: Some(DomainEventId::generate()),
            fingerprint: [7; 32],
            instruction: Some("normalized instruction".into()),
            head_sha: None,
        }
    }
    #[test]
    fn current_workflow_access_uses_the_complete_role_matrix() {
        for owner in [false, true] {
            for role in [
                None,
                Some(ProjectRole::Viewer),
                Some(ProjectRole::Developer),
                Some(ProjectRole::Operator),
            ] {
                for source in [false, true] {
                    let expected = owner
                        || matches!(role, Some(ProjectRole::Operator | ProjectRole::Developer))
                        || (!source && role == Some(ProjectRole::Viewer));
                    assert_eq!(
                        require_workflow_access(owner, role, source).is_ok(),
                        expected
                    );
                }
            }
        }
    }
    #[test]
    fn command_shape_keeps_unknown_versions_and_bounds_source_content() {
        let mut value = record();
        assert!(validate_command_record(&value).is_ok());
        value.source_version = None;
        assert!(validate_command_record(&value).is_ok());
        value.delivery_id = None;
        assert!(validate_command_record(&value).is_err());
        value = record();
        value.instruction = Some("x".repeat(32_769));
        assert!(validate_command_record(&value).is_err());
        value.instruction = Some("x\0y".into());
        assert!(validate_command_record(&value).is_err());
        value = record();
        value.kind = TaskCommandKind::Merge;
        value.instruction = None;
        value.head_sha = Some("a".repeat(64));
        assert!(validate_command_record(&value).is_ok());
        value.head_sha = Some("A".repeat(64));
        assert!(validate_command_record(&value).is_err());
    }
    #[test]
    fn command_fingerprint_material_includes_all_effect_and_attribution_inputs() {
        let value = record();
        let actor = UserId::generate();
        let org = OrganizationId::generate();
        let project = ProjectId::generate();
        let expected = command_fingerprint_material(&value, actor, org, project);
        let edits: [fn(&mut CommandRecord); 11] = [
            |r| r.task_id = TaskId::generate(),
            |r| r.expected_revision = Revision::new(2).unwrap(),
            |r| r.origin = WorkflowOrigin::GitHub,
            |r| {
                r.kind = TaskCommandKind::Continue;
                r.instruction = None;
            },
            |r| r.source_id = "comment-two".into(),
            |r| r.source_version = Some("version-two".into()),
            |r| r.source_version = None,
            |r| r.provider_actor_id = Some("other-actor".into()),
            |r| r.delivery_id = Some(DomainEventId::generate()),
            |r| r.fingerprint = [8; 32],
            |r| r.instruction = Some("different instruction".into()),
        ];
        for edit in edits {
            let mut changed = value.clone();
            edit(&mut changed);
            assert_ne!(
                command_fingerprint_material(&changed, actor, org, project),
                expected
            );
        }
        for (other_actor, other_org, other_project) in [
            (UserId::generate(), org, project),
            (actor, OrganizationId::generate(), project),
            (actor, org, ProjectId::generate()),
        ] {
            assert_ne!(
                command_fingerprint_material(&value, other_actor, other_org, other_project),
                expected
            );
        }
        let mut replay = value.clone();
        replay.id = DomainEventId::generate();
        assert_eq!(
            command_fingerprint_material(&replay, actor, org, project),
            expected
        );
        let mut merge = value;
        merge.kind = TaskCommandKind::Merge;
        merge.instruction = None;
        merge.head_sha = Some("a".repeat(40));
        let original = command_fingerprint_material(&merge, actor, org, project);
        merge.head_sha = Some("b".repeat(40));
        assert_ne!(
            command_fingerprint_material(&merge, actor, org, project),
            original
        );
    }
}
