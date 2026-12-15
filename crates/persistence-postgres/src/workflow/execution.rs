use super::{
    AssignmentFact, AuthorizationGrant, DomainEventId, ExecutionAppend, ExecutionFact,
    ExecutionFactKind, ExecutionId, ExecutionPhase, ExecutionPinFacts, ExecutionProjection,
    ExecutionSeed, ExecutionWrite, HistoryError, PgRow, PostgresPersistence, Revision, Row, Scope,
    StartTask, TaskId, TenancyFailure, Tx, UtcTimestamp, WorkflowFailure, WorkflowOrigin,
    append_projection, audit, begin, check_task, db, internal, now, optional_timestamp,
    reconstruct_execution, status, task, task_event, timestamp, valid_identifier,
    validate_execution_pin, validate_execution_write, validate_snapshot,
};
use linex_application::ViewProjectSourceContent;
use sha2::{Digest, Sha256};
use sqlx::Acquire;
fn projection(row: &PgRow) -> Result<ExecutionProjection, WorkflowFailure> {
    Ok(ExecutionProjection {
        revision: row.try_get("revision").map_err(internal)?,
        phase: ExecutionPhase::parse(row.try_get("phase").map_err(internal)?)?,
        fence: row.try_get("fence").map_err(internal)?,
        assignment_id: row
            .try_get::<Option<uuid::Uuid>, _>("assignment_id")
            .map_err(internal)?
            .map(DomainEventId::from_uuid)
            .transpose()
            .map_err(internal)?,
        deadline: optional_timestamp(row, "deadline")?,
        started_at: optional_timestamp(row, "started_at")?,
        ended_at: optional_timestamp(row, "ended_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}
pub(super) async fn runtime(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskId,
    id: ExecutionId,
) -> Result<ExecutionProjection, WorkflowFailure> {
    let (projection, history_matches) = runtime_integrity(tx, s, task, id).await?;
    if !history_matches {
        return Err(HistoryError::Inconsistent.into());
    }
    Ok(projection)
}

pub(super) async fn runtime_integrity(
    tx: &mut Tx<'_>,
    s: Scope,
    task: TaskId,
    id: ExecutionId,
) -> Result<(ExecutionProjection, bool), WorkflowFailure> {
    let row=sqlx::query("SELECT revision,phase,fence,assignment_id,deadline,started_at,ended_at,updated_at FROM linex.execution_runtime WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 FOR UPDATE").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)?;
    let actual = projection(&row)?;
    let history_matches=sqlx::query_scalar::<_,bool>("SELECT p.phase=e.phase AND p.fence=e.fence AND p.assignment_id IS NOT DISTINCT FROM e.assignment_id AND p.deadline IS NOT DISTINCT FROM e.deadline AND p.started_at IS NOT DISTINCT FROM e.started_at AND p.ended_at IS NOT DISTINCT FROM e.ended_at AND p.updated_at=e.recorded_at FROM linex.execution_runtime p JOIN linex.execution_events e USING(organization_id,project_id,task_id,execution_id,revision) WHERE p.organization_id=$1 AND p.project_id=$2 AND p.task_id=$3 AND p.execution_id=$4").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.unwrap_or(false);
    Ok((actual, history_matches))
}
struct AppendFact {
    task: TaskId,
    execution: ExecutionId,
    task_revision: i64,
    event: DomainEventId,
    kind: ExecutionFactKind,
    origin: WorkflowOrigin,
    projection: ExecutionProjection,
}
async fn event(
    tx: &mut Tx<'_>,
    s: Scope,
    f: AppendFact,
    reason: &str,
) -> Result<(), WorkflowFailure> {
    let p = f.projection;
    sqlx::query("INSERT INTO linex.execution_events(id,organization_id,project_id,task_id,execution_id,revision,prior_revision,task_revision,kind,phase,fence,assignment_id,deadline,started_at,ended_at,actor_user_id,reason_code,correlation_id,recorded_at,origin) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20)")
        .bind(f.event.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(f.task.as_uuid()).bind(f.execution.as_uuid()).bind(p.revision).bind(p.revision-1).bind(f.task_revision).bind(f.kind.as_str()).bind(p.phase.as_str()).bind(p.fence).bind(p.assignment_id.map(DomainEventId::as_uuid)).bind(p.deadline.map(UtcTimestamp::as_offset_datetime)).bind(p.started_at.map(UtcTimestamp::as_offset_datetime)).bind(p.ended_at.map(UtcTimestamp::as_offset_datetime)).bind(s.actor.map(linex_domain::UserId::as_uuid)).bind(reason).bind(s.correlation.as_uuid()).bind(p.updated_at.as_offset_datetime()).bind(f.origin.as_str()).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}
impl PostgresPersistence {
    pub(super) async fn workflow_create_execution(
        &self,
        g: AuthorizationGrant<StartTask>,
        seed: ExecutionSeed,
    ) -> Result<ExecutionProjection, WorkflowFailure> {
        validate_seed(&seed)?;
        let (mut tx, s) = begin(self, g, true).await?;
        let task =
            status(&check_task(&mut tx, s, seed.task_id, seed.expected_task_revision).await?)?;
        let task_settings=sqlx::query_scalar::<_,uuid::Uuid>("SELECT settings_revision_id FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND id=$3").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        let previous=sqlx::query_scalar::<_,uuid::Uuid>("SELECT settings_revision_id FROM linex.executions WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 ORDER BY attempt_number DESC LIMIT 1").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
        let latest=sqlx::query_scalar::<_,i64>("SELECT number FROM linex.project_settings_heads WHERE organization_id=$1 AND project_id=$2").bind(s.org.as_uuid()).bind(s.project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
        validate_execution_pin(
            &seed,
            ExecutionPinFacts {
                task_settings: linex_domain::SettingsRevisionId::from_uuid(task_settings)
                    .map_err(internal)?,
                previous: previous
                    .map(linex_domain::SettingsRevisionId::from_uuid)
                    .transpose()
                    .map_err(internal)?,
                latest_number: latest.map(Revision::new).transpose().map_err(internal)?,
            },
        )?;
        let at = now(&mut tx).await?;
        let command_id = seed.command_id;
        let execution_id = seed.id;
        let initial = insert_execution(&mut tx, s, seed, at).await?;
        task_event(&mut tx, s, &task, "execution_created", at, command_id).await?;
        audit(
            &mut tx,
            s,
            "workflow.execution_create",
            execution_id.as_uuid(),
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(initial)
    }
    pub(super) async fn workflow_append(
        &self,
        g: AuthorizationGrant<StartTask>,
        w: ExecutionWrite,
    ) -> Result<ExecutionProjection, WorkflowFailure> {
        validate_execution_write(&w)?;
        let (mut tx, s) = begin(self, g, true).await?;
        let task = status(&check_task(&mut tx, s, w.task_id, w.expected_task_revision).await?)?;
        let at = now(&mut tx).await?;
        let next =
            append_execution_fact(&mut tx, s, w.clone(), WorkflowOrigin::Manager, at).await?;
        task_event(&mut tx, s, &task, &w.reason_code, at, None).await?;
        audit(
            &mut tx,
            s,
            "workflow.execution_append",
            w.execution_id.as_uuid(),
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(next)
    }
    pub(super) async fn workflow_reconstruct(
        &self,
        g: AuthorizationGrant<ViewProjectSourceContent>,
        task_id: TaskId,
        id: ExecutionId,
    ) -> Result<ExecutionProjection, WorkflowFailure> {
        let (mut tx, s) = begin(self, g, true).await?;
        task(&mut tx, s, task_id).await?;
        let actual = runtime(&mut tx, s, task_id, id).await?;
        let created=sqlx::query("SELECT created_at FROM linex.executions WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND id=$4").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task_id.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        let rows=sqlx::query("SELECT id,kind,prior_revision,revision,phase,fence,assignment_id,deadline,started_at,ended_at,recorded_at AS updated_at FROM linex.execution_events WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 ORDER BY revision").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task_id.as_uuid()).bind(id.as_uuid()).fetch_all(&mut *tx).await.map_err(db)?;
        let facts = rows
            .iter()
            .map(|r| {
                Ok(ExecutionFact {
                    id: DomainEventId::from_uuid(r.try_get("id").map_err(internal)?)
                        .map_err(internal)?,
                    kind: ExecutionFactKind::parse(r.try_get("kind").map_err(internal)?)?,
                    prior_revision: r.try_get("prior_revision").map_err(internal)?,
                    projection: projection(r)?,
                })
            })
            .collect::<Result<Vec<_>, WorkflowFailure>>()?;
        let rows=sqlx::query("SELECT id,epoch,fence,disposition,recorded_at FROM linex.execution_assignments WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 ORDER BY epoch").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task_id.as_uuid()).bind(id.as_uuid()).fetch_all(&mut *tx).await.map_err(db)?;
        let assignments = rows
            .iter()
            .map(|r| {
                Ok(AssignmentFact {
                    id: DomainEventId::from_uuid(r.try_get("id").map_err(internal)?)
                        .map_err(internal)?,
                    epoch: r.try_get("epoch").map_err(internal)?,
                    fence: r.try_get("fence").map_err(internal)?,
                    revoked: r.try_get::<String, _>("disposition").map_err(internal)? == "revoked",
                    recorded_at: timestamp(r, "recorded_at")?,
                })
            })
            .collect::<Result<Vec<_>, WorkflowFailure>>()?;
        let terminal=sqlx::query_scalar::<_,String>("SELECT outcome FROM linex.execution_results WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task_id.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?.as_deref().map(ExecutionPhase::parse).transpose()?;
        let valid_facts=sqlx::query_scalar::<_,bool>("SELECT NOT EXISTS(SELECT 1 FROM linex.execution_events e LEFT JOIN linex.execution_stage_results r ON r.organization_id=e.organization_id AND r.project_id=e.project_id AND r.task_id=e.task_id AND r.execution_id=e.execution_id AND r.event_id=e.id WHERE e.organization_id=$1 AND e.project_id=$2 AND e.task_id=$3 AND e.execution_id=$4 AND ((e.kind='stage')<>(r.id IS NOT NULL) OR (r.id IS NOT NULL AND r.recorded_at<>e.recorded_at))) AND NOT EXISTS(SELECT 1 FROM linex.execution_results r JOIN linex.execution_events e ON e.organization_id=r.organization_id AND e.project_id=r.project_id AND e.task_id=r.task_id AND e.execution_id=r.execution_id AND e.id=r.event_id WHERE r.organization_id=$1 AND r.project_id=$2 AND r.task_id=$3 AND r.execution_id=$4 AND (e.kind<>'terminal' OR e.phase<>r.outcome OR e.started_at IS DISTINCT FROM r.started_at OR e.ended_at IS DISTINCT FROM r.ended_at OR e.reason_code<>r.reason_code))").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(task_id.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        if !valid_facts {
            return Err(HistoryError::Inconsistent.into());
        }
        let reconstructed = reconstruct_execution(
            timestamp(&created, "created_at")?,
            &facts,
            &assignments,
            terminal,
        )?;
        if reconstructed != actual {
            return Err(HistoryError::Inconsistent.into());
        }
        tx.commit().await.map_err(db)?;
        Ok(reconstructed)
    }
}

pub(super) async fn append_execution_fact(
    tx: &mut Tx<'_>,
    s: Scope,
    w: ExecutionWrite,
    origin: WorkflowOrigin,
    at: UtcTimestamp,
) -> Result<ExecutionProjection, WorkflowFailure> {
    let current = runtime(tx, s, w.task_id, w.execution_id).await?;
    let (kind, next) = append_projection(current, w.expected, w.change, at)?;
    if let ExecutionAppend::Epoch { id, revoked } = w.change {
        let epoch=sqlx::query_scalar::<_,i64>("SELECT COALESCE(max(epoch),0)+1 FROM linex.execution_assignments WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(w.execution_id.as_uuid()).fetch_one(&mut **tx).await.map_err(db)?;
        sqlx::query("INSERT INTO linex.execution_assignments(id,organization_id,project_id,task_id,execution_id,epoch,fence,disposition,recorded_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(w.execution_id.as_uuid()).bind(epoch).bind(next.fence).bind(if revoked{"revoked"}else{"reserved"}).bind(at.as_offset_datetime()).execute(&mut **tx).await.map_err(db)?;
    }
    let event_id = DomainEventId::generate();
    event(
        tx,
        s,
        AppendFact {
            task: w.task_id,
            execution: w.execution_id,
            task_revision: w.expected_task_revision.get() + 1,
            event: event_id,
            kind,
            origin,
            projection: next,
        },
        &w.reason_code,
    )
    .await?;
    if let Some(stage) = w.stage {
        sqlx::query("INSERT INTO linex.execution_stage_results(id,organization_id,project_id,task_id,execution_id,event_id,stage,disposition,exit_code,base_sha,initial_sha,local_sha,pushed_sha,remote_sha,resolved_cli,resolved_model,resolved_reasoning,summary,recorded_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19)")
                .bind(DomainEventId::generate().as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(w.execution_id.as_uuid()).bind(event_id.as_uuid()).bind(stage.stage.as_str()).bind(stage.disposition.as_str()).bind(stage.exit_code).bind(stage.base_sha).bind(stage.initial_sha).bind(stage.local_sha).bind(stage.pushed_sha).bind(stage.remote_sha).bind(stage.resolved_cli).bind(stage.resolved_model).bind(stage.resolved_reasoning).bind(stage.summary).bind(at.as_offset_datetime()).execute(&mut **tx).await.map_err(db)?;
    }
    if let Some(result) = w.terminal {
        // Retention is read from the exact immutable execution settings, not
        // today's head. PostgreSQL time is sampled only after the locks.
        let days=sqlx::query_scalar::<_,i32>("SELECT retention_days FROM linex.executions WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND id=$4")
                .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(w.execution_id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(WorkflowFailure::PrerequisiteUnavailable)?;
        if !(1..=90).contains(&days) {
            return Err(HistoryError::Inconsistent.into());
        }
        sqlx::query("INSERT INTO linex.execution_results(execution_id,organization_id,project_id,task_id,event_id,outcome,reason_code,started_at,ended_at,sealed_summary,retention_deadline) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$9+($11::integer * interval '1 day'))")
                .bind(w.execution_id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(event_id.as_uuid()).bind(result.outcome.as_str()).bind(&w.reason_code).bind(next.started_at.map(UtcTimestamp::as_offset_datetime)).bind(at.as_offset_datetime()).bind(result.sealed_summary).bind(days).execute(&mut **tx).await.map_err(db)?;
    }
    let count=sqlx::query("UPDATE linex.execution_runtime SET revision=$5,phase=$6,fence=$7,assignment_id=$8,deadline=$9,started_at=$10,ended_at=$11,updated_at=$12 WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 AND revision=$13 AND fence=$14 AND assignment_id IS NOT DISTINCT FROM $15 AND ended_at IS NULL")
            .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(w.task_id.as_uuid()).bind(w.execution_id.as_uuid()).bind(next.revision).bind(next.phase.as_str()).bind(next.fence).bind(next.assignment_id.map(DomainEventId::as_uuid)).bind(next.deadline.map(UtcTimestamp::as_offset_datetime)).bind(next.started_at.map(UtcTimestamp::as_offset_datetime)).bind(next.ended_at.map(UtcTimestamp::as_offset_datetime)).bind(at.as_offset_datetime()).bind(w.expected.revision).bind(w.expected.fence).bind(w.expected.assignment_id.map(DomainEventId::as_uuid)).execute(&mut **tx).await.map_err(db)?.rows_affected();
    if count != 1 {
        return Err(HistoryError::Stale.into());
    }
    Ok(next)
}

pub(super) fn validate_seed(seed: &ExecutionSeed) -> Result<(), WorkflowFailure> {
    validate_snapshot(&seed.items)?;
    if !valid_identifier(&seed.requested_cli, 128)
        || seed
            .requested_model
            .as_ref()
            .is_some_and(|v| !valid_identifier(v, 128))
        || seed
            .requested_reasoning
            .as_ref()
            .is_some_and(|v| !valid_identifier(v, 64))
    {
        return Err(HistoryError::InvalidInput.into());
    }
    for item in &seed.items {
        if Sha256::digest(item.content.as_bytes()).as_slice() != item.content_sha256 {
            return Err(HistoryError::InvalidInput.into());
        }
    }

    Ok(())
}
/// Reads only the pin from a Manager tenant scope, then rolls back the
/// savepoint to restore the command actor's RLS context before any writes.
pub(super) async fn credential_pin(
    tx: &mut Tx<'_>,
    s: Scope,
) -> Result<Option<uuid::Uuid>, WorkflowFailure> {
    #[cfg(test)]
    if sqlx::query_scalar("SELECT pg_catalog.to_regclass('linex.codex_credential_heads') IS NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?
    {
        return Ok(None);
    }
    let mut system = tx.begin().await.map_err(db)?;
    crate::context::enter_merge_settings_read(&mut system, s.org, s.correlation)
        .await
        .map_err(crate::connections::context_error)?;
    let pin = sqlx::query_scalar::<_, Option<uuid::Uuid>>(
        "SELECT active_version_id FROM linex.codex_credential_heads WHERE organization_id = $1",
    )
    .bind(s.org.as_uuid())
    .fetch_optional(&mut *system)
    .await
    .map_err(db)?
    .flatten();
    system.rollback().await.map_err(db)?;
    Ok(pin)
}

pub(super) async fn insert_execution(
    tx: &mut Tx<'_>,
    s: Scope,
    seed: ExecutionSeed,
    at: UtcTimestamp,
) -> Result<ExecutionProjection, WorkflowFailure> {
    let bindings = super::secrets::resolve_pins(tx, s, seed.settings_revision).await?;
    let credential_version = credential_pin(tx, s).await?;
    let number=sqlx::query_scalar::<_,i64>("SELECT COALESCE(max(attempt_number),0)+1 FROM linex.executions WHERE organization_id=$1 AND project_id=$2 AND task_id=$3").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).fetch_one(&mut **tx).await.map_err(db)?;
    sqlx::query("INSERT INTO linex.execution_snapshots(id,organization_id,project_id,task_id,settings_revision_id,created_at) VALUES($1,$2,$3,$4,$5,$6)").bind(seed.snapshot_id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).bind(seed.settings_revision.as_uuid()).bind(at.as_offset_datetime()).execute(&mut **tx).await.map_err(db)?;
    for (index, item) in seed.items.into_iter().enumerate() {
        sqlx::query("INSERT INTO linex.execution_snapshot_items(id,organization_id,project_id,task_id,snapshot_id,ordinal,kind,source_identity,source_version,content_sha256,content) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11)")
                .bind(DomainEventId::generate().as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).bind(seed.snapshot_id.as_uuid()).bind(i32::try_from(index+1).map_err(internal)?).bind(item.kind.as_str()).bind(item.source_identity).bind(item.source_version).bind(item.content_sha256.as_slice()).bind(item.content).execute(&mut **tx).await.map_err(db)?;
    }
    sqlx::query("INSERT INTO linex.executions(id,organization_id,project_id,task_id,attempt_number,attempt_type,origin,command_id,snapshot_id,settings_revision_id,requested_cli,requested_model,requested_reasoning,created_at,retention_days,settings_number,credential_version_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
            .bind(seed.id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).bind(number).bind(seed.attempt_type.as_str()).bind(seed.origin.as_str()).bind(seed.command_id.map(DomainEventId::as_uuid)).bind(seed.snapshot_id.as_uuid()).bind(seed.settings_revision.as_uuid()).bind(seed.requested_cli).bind(seed.requested_model).bind(seed.requested_reasoning).bind(at.as_offset_datetime()).bind(i32::from(seed.retention_days)).bind(seed.settings_number.get()).bind(credential_version).execute(&mut **tx).await.map_err(db)?;
    super::secrets::insert_pins(tx, s, seed.id, seed.settings_revision, &bindings).await?;
    let initial = ExecutionProjection::initial(at);
    event(
        tx,
        s,
        AppendFact {
            task: seed.task_id,
            execution: seed.id,
            task_revision: seed.expected_task_revision.get() + 1,
            event: DomainEventId::generate(),
            kind: ExecutionFactKind::Created,
            origin: seed.origin,
            projection: initial,
        },
        "execution_created",
    )
    .await?;
    sqlx::query("INSERT INTO linex.execution_runtime(execution_id,organization_id,project_id,task_id,revision,phase,fence,updated_at) VALUES($1,$2,$3,$4,1,'pending',0,$5)").bind(seed.id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.task_id.as_uuid()).bind(at.as_offset_datetime()).execute(&mut **tx).await.map_err(db)?;
    Ok(initial)
}
