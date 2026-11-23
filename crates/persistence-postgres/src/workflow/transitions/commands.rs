use super::super::{
    PostgresPersistence, Scope, Tx, begin, db, internal,
    records::{command_fingerprint, command_replay, insert_command},
    status, task,
};
use super::{Attribution, LockedTask, commit_transition, locked_facts};
use linex_application::{
    AuthorizationGrant, BoxFuture, TenancyFailure,
    plane_ingestion::Eligibility,
    workflow::{
        CommandRecord, WorkflowFailure,
        transitions::{
            CommandFacts, CommandReceipt, PlatformTaskCommandRepository, TaskCommandCapability,
            TaskCommandRepository, TicketBinding, validate_command_capability,
        },
    },
};
use linex_domain::{
    DomainEventId, ProviderConnectionId, Revision,
    workflow::{
        HistoryError, TaskCommandKind,
        task::{BranchRecovery, TaskFacts, TaskInput},
    },
};
use sqlx::{Row, postgres::PgRow};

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
            submit_command(tx, scope, command, facts, None).await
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
    loaded.recovery =
        if facts.branch == BranchRecovery::NoRetainedBranch && locked.pull_request.is_some() {
            BranchRecovery::Unknown
        } else {
            facts.branch
        };
    Ok(loaded)
}

async fn submit_command(
    mut tx: Tx<'_>,
    scope: Scope,
    command: CommandRecord,
    facts: CommandFacts<'_>,
    admin_reason: Option<&str>,
) -> Result<CommandReceipt, WorkflowFailure> {
    let row = task(&mut tx, scope, command.task_id).await?;
    let current = status(&row)?;
    let mut fingerprint = command_fingerprint(scope, &command)?;
    if let Some(reason) = admin_reason {
        use sha2::{Digest, Sha256};
        let mut hash = Sha256::new();
        hash.update(b"linex-admin-task-command-v1");
        hash.update(fingerprint);
        hash.update(reason.as_bytes());
        fingerprint = hash.finalize().into();
    }
    if let Some(command_id) = command_replay(&mut tx, scope, &command, &fingerprint).await? {
        let event_revision = replay_revision(&mut tx, scope, &command, command_id).await?;
        tx.commit().await.map_err(db)?;
        return Ok(CommandReceipt {
            command_id,
            event_revision,
            replayed: true,
        });
    }
    if current.revision != command.expected_revision {
        return Err(HistoryError::Stale.into());
    }
    let locked = locked_facts(&mut tx, scope, current).await?;
    let facts = command_facts(&mut tx, scope, &row, &locked, command.kind, facts).await?;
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
            submit_command(tx, scope, command, facts, Some(reason.as_str())).await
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
