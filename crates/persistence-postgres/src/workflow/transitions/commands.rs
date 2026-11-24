use super::super::{
    PostgresPersistence, Scope, Tx, begin, db, internal,
    records::{command_fingerprint, command_replay, insert_command},
    status, task,
};
use super::{Attribution, LockedTask, commit_transition, locked_facts};
use linex_application::{
    AuthorizationGrant, BoxFuture, TenancyFailure,
    plane_ingestion::{Eligibility, PlaneSetupQualification},
    workflow::{
        CommandRecord, WorkflowFailure,
        transitions::{
            BrowserCommandEvidence, CommandFacts, CommandReceipt, PlatformTaskCommandRepository,
            TaskCommandCapability, TaskCommandRepository, TicketBinding, TicketEligibility,
            validate_command_capability,
        },
    },
};
use linex_domain::{
    DomainEventId, ProviderConnectionId, Revision,
    workflow::{
        HistoryError, TaskCommandKind, TaskLifecycle,
        task::{BranchRecovery, TaskFacts, TaskInput},
    },
};
use sqlx::{Row, postgres::PgRow};

pub(in crate::workflow) async fn available_actions(
    tx: &mut Tx<'_>,
    scope: Scope,
    current: super::super::TaskStatus,
) -> Result<(Vec<TaskCommandKind>, Option<String>), WorkflowFailure> {
    use linex_domain::workflow::task::TaskReason;

    let locked = locked_facts(tx, scope, current).await?;
    let evidence = browser_evidence(tx, scope, current.id).await?;
    let actions: Vec<_> = [
        TaskCommandKind::Continue,
        TaskCommandKind::Steer,
        TaskCommandKind::Cancel,
        TaskCommandKind::Retry,
        TaskCommandKind::Restart,
        TaskCommandKind::Merge,
    ]
    .into_iter()
    .filter(|kind| {
        locked
            .decide(
                evidence.apply(locked.facts(), *kind),
                TaskInput::Command(*kind),
            )
            .is_ok_and(|transition| transition.reason != TaskReason::InvariantViolation)
    })
    .collect();
    let merge_head = if actions.contains(&TaskCommandKind::Merge) {
        locked.pull_request.map(|pr| pr.head.as_str().to_owned())
    } else {
        None
    };
    Ok((actions, merge_head))
}

pub(super) async fn browser_evidence(
    tx: &mut Tx<'_>,
    scope: Scope,
    task: linex_domain::TaskId,
) -> Result<BrowserCommandEvidence, WorkflowFailure> {
    let row = sqlx::query(
        "SELECT p.lifecycle_state,p.revision,p.latest_setup_number,t.work_item_eligibility,
          t.work_item_eligibility_revision,t.work_item_eligibility_at,t.work_item_eligibility_setup_at,
          t.work_item_eligibility_setup_number,clock_timestamp() AS checked_at,
          EXISTS (SELECT 1 FROM linex.project_task_git_bindings g
                  WHERE (g.organization_id,g.project_id,g.setup_number)=(p.organization_id,p.id,p.latest_setup_number)
                    AND NOT g.invalidated) AS git_binding_current
         FROM linex.tasks t JOIN linex.projects p ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
         WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3",
    ).bind(scope.org.as_uuid()).bind(scope.project.as_uuid()).bind(task.as_uuid())
    .fetch_one(&mut **tx).await.map_err(db)?;
    let revision = Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?;
    let observed_revision = row
        .try_get::<Option<i64>, _>("work_item_eligibility_revision")
        .map_err(internal)?;
    let observed_at = super::super::optional_timestamp(&row, "work_item_eligibility_at")?;
    let setup_at = super::super::optional_timestamp(&row, "work_item_eligibility_setup_at")?;
    let setup_number = row
        .try_get::<Option<i64>, _>("work_item_eligibility_setup_number")
        .map_err(internal)?;
    let latest_setup = row
        .try_get::<Option<i64>, _>("latest_setup_number")
        .map_err(internal)?;
    let checked_at = super::super::timestamp(&row, "checked_at")?;
    let mut eligibility = None;
    if let (
        Some(observed),
        Some(setup_at),
        Some(observed_revision),
        Some(setup_number),
        Some(latest_setup),
    ) = (
        observed_at,
        setup_at,
        observed_revision,
        setup_number,
        latest_setup,
    ) {
        let observed_revision = Revision::new(observed_revision).map_err(internal)?;
        let setup = PlaneSetupQualification {
            operation_number: Revision::new(setup_number).map_err(internal)?,
            observed_at: setup_at,
        };
        let latest_setup = Revision::new(latest_setup).map_err(internal)?;
        if TicketEligibility::is_current(
            observed,
            setup,
            checked_at,
            observed_revision,
            revision,
            latest_setup,
        ) {
            eligibility =
                TicketEligibility::parse(row.try_get("work_item_eligibility").map_err(internal)?);
        }
    }
    Ok(BrowserCommandEvidence {
        project_prerequisites_current: row
            .try_get::<bool, _>("git_binding_current")
            .map_err(internal)?
            && row
                .try_get::<&str, _>("lifecycle_state")
                .map_err(internal)?
                == "enabled",
        eligibility,
    })
}

impl TaskCommandRepository for PostgresPersistence {
    fn execute_task_command<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        command: CommandRecord,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>> {
        Box::pin(async move {
            validate_command_capability::<C>(&command)?;
            let (tx, scope) = begin(self, grant, true).await?;
            submit_command(tx, scope, command, facts, None, None).await
        })
    }
}

async fn replay_revision(
    tx: &mut Tx<'_>,
    s: Scope,
    record: &CommandRecord,
    command: DomainEventId,
) -> Result<Revision, WorkflowFailure> {
    let revision = sqlx::query_scalar::<_, i64>(
        "SELECT revision FROM linex.task_events WHERE organization_id=$1 AND project_id=$2
         AND task_id=$3 AND command_id=$4 AND reason_code<>'command_recorded' ORDER BY revision LIMIT 1",
    )
    .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(record.task_id.as_uuid()).bind(command.as_uuid())
    .fetch_optional(&mut **tx).await.map_err(db)?.ok_or(WorkflowFailure::Conflict)?;
    Revision::new(revision).map_err(internal)
}

pub(super) async fn command_facts(
    tx: &mut Tx<'_>,
    s: Scope,
    row: &PgRow,
    locked: &LockedTask,
    kind: TaskCommandKind,
    facts: CommandFacts<'_>,
) -> Result<TaskFacts, WorkflowFailure> {
    let mut loaded = locked.facts();
    if kind == TaskCommandKind::Cancel {
        return Ok(loaded);
    }
    let project = sqlx::query(
        "SELECT revision,lifecycle_state FROM linex.projects WHERE organization_id=$1 AND id=$2",
    )
    .bind(s.org.as_uuid())
    .bind(s.project.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    // Enabled is a persisted readiness decision. The project application keeps
    // Codex, machine and secret prerequisites blocked pending their own validators.
    loaded.prerequisites_current = project
        .try_get::<&str, _>("lifecycle_state")
        .map_err(internal)?
        == "enabled";
    if let Some(ticket) = facts.ticket {
        let namespace = format!(
            "{}/{}",
            row.try_get::<&str, _>("plane_workspace")
                .map_err(internal)?,
            row.try_get::<&str, _>("plane_project_id")
                .map_err(internal)?
        );
        let eligibility = ticket.evaluate(TicketBinding {
            organization: s.org,
            connection: ProviderConnectionId::from_uuid(
                row.try_get("plane_connection_id").map_err(internal)?,
            )
            .map_err(internal)?,
            namespace: &namespace,
            work_item: row.try_get("plane_work_item_id").map_err(internal)?,
            project_revision: Revision::new(project.try_get("revision").map_err(internal)?)
                .map_err(internal)?,
            task_revision: locked.status.revision,
        })?;
        loaded.start_eligibility_current = eligibility == Eligibility::Eligible
            || (eligibility == Eligibility::UnrecognizedAssignee
                && locked.attempt_started
                && matches!(kind, TaskCommandKind::Continue | TaskCommandKind::Steer));
    }
    loaded.recovery = branch_recovery(locked, facts.branch);
    Ok(loaded)
}

fn branch_recovery(locked: &LockedTask, branch: BranchRecovery) -> BranchRecovery {
    if branch == BranchRecovery::NoRetainedBranch && locked.pull_request.is_some() {
        BranchRecovery::Unknown
    } else {
        branch
    }
}

async fn browser_command_facts(
    tx: &mut Tx<'_>,
    scope: Scope,
    row: &PgRow,
    locked: &LockedTask,
    kind: TaskCommandKind,
    supplied: CommandFacts<'_>,
) -> Result<TaskFacts, WorkflowFailure> {
    let evidence = browser_evidence(tx, scope, locked.status.id).await?;
    let mut loaded = evidence.apply(locked.facts(), kind);
    if supplied.branch != BranchRecovery::Unknown {
        loaded.recovery = branch_recovery(locked, supplied.branch);
    }
    if supplied.ticket.is_some() {
        // An independent ticket observation can disqualify the command. The
        // persisted browser evidence still establishes current project setup.
        let verified = command_facts(tx, scope, row, locked, kind, supplied).await?;
        loaded.start_eligibility_current &= verified.start_eligibility_current;
    }
    Ok(loaded)
}

pub(super) fn submission_fingerprint(
    scope: Scope,
    command: &CommandRecord,
    admin_reason: Option<&str>,
    expected_state: Option<TaskLifecycle>,
) -> Result<[u8; 32], WorkflowFailure> {
    let mut fingerprint = command_fingerprint(scope, command)?;
    if let Some(state) = expected_state {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"linex-browser-task-state-v1");
        hash.update(fingerprint);
        hash.update(state.as_str().as_bytes());
        fingerprint = hash.finalize().into();
    }
    if let Some(reason) = admin_reason {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"linex-admin-task-command-v1");
        hash.update(fingerprint);
        hash.update(reason.as_bytes());
        fingerprint = hash.finalize().into();
    }
    Ok(fingerprint)
}

pub(super) async fn submission_replay(
    tx: &mut Tx<'_>,
    scope: Scope,
    command: &CommandRecord,
    fingerprint: &[u8; 32],
    browser: bool,
) -> Result<Option<DomainEventId>, WorkflowFailure> {
    command_replay(tx, scope, command, fingerprint)
        .await
        .map_err(|failure| {
            if browser && failure == WorkflowFailure::Conflict {
                WorkflowFailure::IdempotencyConflict
            } else {
                failure
            }
        })
}

pub(super) fn require_expectations(
    current: super::super::TaskStatus,
    command: &CommandRecord,
    expected_state: Option<TaskLifecycle>,
) -> Result<(), WorkflowFailure> {
    if current.revision != command.expected_revision {
        return Err(HistoryError::Stale.into());
    }
    if expected_state.is_some_and(|state| state != current.lifecycle) {
        return Err(WorkflowFailure::Conflict);
    }
    Ok(())
}

pub(super) async fn submit_command(
    mut tx: Tx<'_>,
    scope: Scope,
    command: CommandRecord,
    facts: CommandFacts<'_>,
    admin_reason: Option<&str>,
    expected_state: Option<TaskLifecycle>,
) -> Result<CommandReceipt, WorkflowFailure> {
    let row = task(&mut tx, scope, command.task_id).await?;
    let fingerprint = submission_fingerprint(scope, &command, admin_reason, expected_state)?;
    if let Some(command_id) = submission_replay(
        &mut tx,
        scope,
        &command,
        &fingerprint,
        expected_state.is_some(),
    )
    .await?
    {
        let event_revision = replay_revision(&mut tx, scope, &command, command_id).await?;
        tx.commit().await.map_err(db)?;
        return Ok(CommandReceipt {
            command_id,
            event_revision,
            replayed: true,
        });
    }
    let current = status(&row)?;
    require_expectations(current, &command, expected_state)?;
    let locked = locked_facts(&mut tx, scope, current).await?;
    let facts = if expected_state.is_some() {
        browser_command_facts(&mut tx, scope, &row, &locked, command.kind, facts).await?
    } else {
        command_facts(&mut tx, scope, &row, &locked, command.kind, facts).await?
    };
    if command.kind == TaskCommandKind::Merge
        && locked
            .pull_request
            .as_ref()
            .is_none_or(|pr| Some(pr.head.as_str()) != command.head_sha.as_deref())
    {
        return Err(WorkflowFailure::Conflict);
    }
    let transition = locked.decide(facts, TaskInput::Command(command.kind))?;
    insert_command(&mut tx, scope, &command, &fingerprint).await?;
    let next = commit_transition(
        &mut tx,
        scope,
        &row,
        &locked,
        transition,
        Attribution {
            origin: command.origin,
            command: Some(command.id),
            delivery: command.delivery_id,
            admin_reason,
            terminal_summary: None,
        },
        None,
    )
    .await?;
    tx.commit().await.map_err(db)?;
    Ok(CommandReceipt {
        command_id: command.id,
        event_revision: next.revision,
        replayed: false,
    })
}

impl PlatformTaskCommandRepository for PostgresPersistence {
    fn execute_task_command_as_admin<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        reason: linex_domain::AdministrativeReason,
        command: CommandRecord,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>> {
        Box::pin(async move {
            validate_command_capability::<C>(&command)?;
            let (tx, scope) = begin_admin(self, grant).await?;
            submit_command(tx, scope, command, facts, Some(reason.as_str()), None).await
        })
    }
}

impl linex_application::workflow::operations::BrowserTaskOperations for PostgresPersistence {
    fn execute_browser_command<'a, C: TaskCommandCapability>(
        &'a self,
        grant: AuthorizationGrant<C>,
        command: CommandRecord,
        expected_state: TaskLifecycle,
        facts: CommandFacts<'a>,
    ) -> BoxFuture<'a, Result<CommandReceipt, WorkflowFailure>> {
        Box::pin(async move {
            validate_command_capability::<C>(&command)?;
            if command.origin != linex_domain::workflow::WorkflowOrigin::Ui {
                return Err(HistoryError::InvalidInput.into());
            }
            let (tx, scope) = begin(self, grant, true).await?;
            submit_command(tx, scope, command, facts, None, Some(expected_state)).await
        })
    }
}

impl linex_application::workflow::operations::PlatformBrowserTaskOperations
    for PostgresPersistence
{
    fn execute_browser_command_as_admin<C: TaskCommandCapability>(
        &self,
        grant: AuthorizationGrant<C>,
        reason: linex_domain::AdministrativeReason,
        command: CommandRecord,
        expected_state: TaskLifecycle,
    ) -> BoxFuture<'_, Result<CommandReceipt, WorkflowFailure>> {
        Box::pin(async move {
            validate_command_capability::<C>(&command)?;
            if command.origin != linex_domain::workflow::WorkflowOrigin::Ui {
                return Err(HistoryError::InvalidInput.into());
            }
            let (tx, scope) = begin_admin(self, grant).await?;
            submit_command(
                tx,
                scope,
                command,
                CommandFacts {
                    ticket: None,
                    branch: BranchRecovery::Unknown,
                },
                Some(reason.as_str()),
                Some(expected_state),
            )
            .await
        })
    }
}

pub(super) async fn begin_admin<C: linex_application::Capability>(
    repository: &PostgresPersistence,
    grant: AuthorizationGrant<C>,
) -> Result<(Tx<'_>, Scope), WorkflowFailure> {
    let admin = grant.platform_context().ok_or(TenancyFailure::Forbidden)?;
    let org = grant.scope().organization_id();
    let project = grant
        .scope()
        .project_id()
        .ok_or(TenancyFailure::Forbidden)?;
    let mut tx = crate::context::begin_platform(&repository.pool, admin)
        .await
        .map_err(crate::connections::context_error)?;
    let (lifecycle, generation): (String, i64) = sqlx::query_as(
        "SELECT lifecycle_state,authorization_generation FROM linex.organizations WHERE id=$1 FOR UPDATE",
    ).bind(org.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)?;
    if lifecycle != "active" {
        return Err(TenancyFailure::OrganizationSuspended.into());
    }
    let exists = sqlx::query_scalar::<_, bool>(
        "SELECT ordinary_access FROM linex.projects WHERE organization_id=$1 AND id=$2 FOR UPDATE",
    )
    .bind(org.as_uuid())
    .bind(project.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .unwrap_or(false);
    if !exists {
        return Err(TenancyFailure::NotFound.into());
    }
    Ok((
        tx,
        Scope {
            org,
            project,
            actor: Some(grant.actor_user_id()),
            correlation: grant.correlation_id(),
            generation,
            basis: "platform_admin",
        },
    ))
}
