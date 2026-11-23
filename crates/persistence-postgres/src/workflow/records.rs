use super::{
    AuthorizationGrant, CommandRecord, CorrectionTarget, DeliveryProvider, DeliveryRecord,
    DomainEventId, ExecutionCorrection, HistoryError, PostgresPersistence, Row, StartTask,
    TaskSeed, TaskStatus, WorkflowFailure, audit, begin, db, internal, now, status, task,
    task_event, valid_identifier,
};
use linex_application::workflow::{command_fingerprint_material, validate_command_record};
use sha2::{Digest, Sha256};
pub(crate) async fn append_delivery_reference(
    tx: &mut super::Tx<'_>,
    organization: linex_domain::OrganizationId,
    project: linex_domain::ProjectId,
    r: &DeliveryRecord,
) -> Result<DomainEventId, WorkflowFailure> {
    let plane = r.provider == DeliveryProvider::Plane;
    // The insert-only ledger is never read by runtime. The project reference's
    // composite FK independently rejects conflicting metadata under a shared key.
    // No conflict target: PostgreSQL otherwise requires SELECT on its columns.
    // Both unique constraints contain the same connection/delivery key.
    sqlx::query("INSERT INTO linex.provider_delivery_identities(organization_id,provider,plane_connection_id,github_connection_id,provider_delivery_id,event_kind,provider_api_version,source_version,body_sha256,received_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,clock_timestamp()) ON CONFLICT DO NOTHING")
        .bind(organization.as_uuid()).bind(if plane{"plane"}else{"github"}).bind(if plane{Some(r.connection_id.as_uuid())}else{None}).bind(if plane{None}else{Some(r.connection_id.as_uuid())}).bind(&r.external_id).bind(&r.event_kind).bind(r.api_version.as_deref().unwrap_or("")).bind(r.source_version.as_deref().unwrap_or("")).bind(r.body_sha256.as_slice()).execute(&mut **tx).await.map_err(db)?;
    sqlx::query("INSERT INTO linex.task_deliveries(id,organization_id,project_id,provider,plane_connection_id,github_connection_id,provider_delivery_id,event_kind,provider_api_version,source_version,body_sha256,received_at) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,clock_timestamp()) ON CONFLICT(organization_id,project_id,connection_id,provider_delivery_id) DO NOTHING")
        .bind(r.id.as_uuid()).bind(organization.as_uuid()).bind(project.as_uuid()).bind(if plane{"plane"}else{"github"}).bind(if plane{Some(r.connection_id.as_uuid())}else{None}).bind(if plane{None}else{Some(r.connection_id.as_uuid())}).bind(&r.external_id).bind(&r.event_kind).bind(&r.api_version).bind(&r.source_version).bind(r.body_sha256.as_slice()).execute(&mut **tx).await.map_err(db)?;
    let row=sqlx::query("SELECT id,provider,event_kind,provider_api_version,source_version,body_sha256 FROM linex.task_deliveries WHERE organization_id=$1 AND project_id=$2 AND connection_id=$3 AND provider_delivery_id=$4")
        .bind(organization.as_uuid()).bind(project.as_uuid()).bind(r.connection_id.as_uuid()).bind(&r.external_id).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(WorkflowFailure::Conflict)?;
    if row.try_get::<String, _>("provider").map_err(internal)?
        != (if plane { "plane" } else { "github" })
        || row.try_get::<String, _>("event_kind").map_err(internal)? != r.event_kind
        || row
            .try_get::<Option<String>, _>("provider_api_version")
            .map_err(internal)?
            != r.api_version
        || row
            .try_get::<Option<String>, _>("source_version")
            .map_err(internal)?
            != r.source_version
        || row.try_get::<Vec<u8>, _>("body_sha256").map_err(internal)? != r.body_sha256
    {
        return Err(WorkflowFailure::Conflict);
    }
    let id = DomainEventId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?;
    Ok(id)
}

impl PostgresPersistence {
    pub(super) async fn workflow_create_task(
        &self,
        g: AuthorizationGrant<StartTask>,
        seed: TaskSeed,
    ) -> Result<TaskStatus, WorkflowFailure> {
        if !valid_identifier(&seed.plane_work_item, 256)
            || !valid_identifier(&seed.plane_workspace, 80)
            || !valid_identifier(&seed.plane_project, 256)
        {
            return Err(HistoryError::InvalidInput.into());
        }
        let (mut tx, s) = begin(self, g, true).await?;
        // Project lock serializes task introduction with remapping/deletion.
        let selected=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.project_provider_mappings m JOIN linex.project_settings_revisions r ON r.organization_id=m.organization_id AND r.project_id=m.project_id WHERE m.organization_id=$1 AND m.project_id=$2 AND m.plane_connection_id=$3 AND m.plane_discovery_id=$4 AND m.plane_workspace=$5 AND m.plane_project_id=$6 AND r.id=$7 AND EXISTS(SELECT 1 FROM linex.project_settings_heads h WHERE h.organization_id=r.organization_id AND h.project_id=r.project_id AND h.number=r.number) AND r.mappings->>'plane_connection_id'=$8 AND r.mappings->>'plane_project_id'=$6)")
            .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.plane_connection.as_uuid()).bind(seed.plane_discovery.as_uuid()).bind(&seed.plane_workspace).bind(&seed.plane_project).bind(seed.settings_revision.as_uuid()).bind(seed.plane_connection.to_string()).fetch_one(&mut *tx).await.map_err(db)?;
        if !selected {
            return Err(WorkflowFailure::Conflict);
        }
        let at = now(&mut tx).await?;
        let inserted=sqlx::query("INSERT INTO linex.tasks(id,organization_id,project_id,plane_connection_id,plane_discovery_id,plane_workspace,plane_project_id,plane_work_item_id,settings_revision_id,lifecycle_state,scheduling_status,pause_reason,revision,created_at,updated_at,settings_number) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,'queued','paused','prerequisites_unavailable',1,$10,$10,$11) ON CONFLICT(plane_connection_id,plane_work_item_id) DO NOTHING")
            .bind(seed.id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.plane_connection.as_uuid()).bind(seed.plane_discovery.as_uuid()).bind(&seed.plane_workspace).bind(&seed.plane_project).bind(&seed.plane_work_item).bind(seed.settings_revision.as_uuid()).bind(at.as_offset_datetime()).bind(seed.settings_number.get()).execute(&mut *tx).await.map_err(db)?.rows_affected();
        let row=sqlx::query("SELECT id,project_id,lifecycle_state,scheduling_status,pause_reason,pause_until,revision,created_at,settings_revision_id,plane_discovery_id,plane_workspace,plane_project_id FROM linex.tasks WHERE organization_id=$1 AND project_id=$2 AND plane_connection_id=$3 AND plane_work_item_id=$4")
            .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(seed.plane_connection.as_uuid()).bind(&seed.plane_work_item).fetch_optional(&mut *tx).await.map_err(db)?.ok_or(WorkflowFailure::Conflict)?;
        if row
            .try_get::<uuid::Uuid, _>("settings_revision_id")
            .map_err(internal)?
            != seed.settings_revision.as_uuid()
            || row
                .try_get::<uuid::Uuid, _>("plane_discovery_id")
                .map_err(internal)?
                != seed.plane_discovery.as_uuid()
            || row
                .try_get::<String, _>("plane_workspace")
                .map_err(internal)?
                != seed.plane_workspace
            || row
                .try_get::<String, _>("plane_project_id")
                .map_err(internal)?
                != seed.plane_project
        {
            return Err(WorkflowFailure::Conflict);
        }
        let result = status(&row)?;
        if inserted == 1 {
            sqlx::query("INSERT INTO linex.task_events(id,organization_id,project_id,task_id,revision,prior_state,lifecycle_state,origin,actor_user_id,reason_code,correlation_id,recorded_at,scheduling_status,pause_reason) VALUES($1,$2,$3,$4,1,NULL,'queued','plane',$5,'task_created',$6,$7,'paused','prerequisites_unavailable')")
                .bind(DomainEventId::generate().as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(result.id.as_uuid()).bind(s.actor.map(linex_domain::UserId::as_uuid)).bind(s.correlation.as_uuid()).bind(at.as_offset_datetime()).execute(&mut *tx).await.map_err(db)?;
            audit(&mut tx, s, "workflow.task_create", result.id.as_uuid()).await?;
        }
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
    pub(super) async fn workflow_delivery(
        &self,
        g: AuthorizationGrant<StartTask>,
        r: DeliveryRecord,
    ) -> Result<DomainEventId, WorkflowFailure> {
        if !valid_identifier(&r.external_id, 256)
            || !valid_identifier(&r.event_kind, 256)
            || r.api_version
                .as_ref()
                .is_some_and(|v| !valid_identifier(v, 128))
            || r.source_version
                .as_ref()
                .is_some_and(|v| !valid_identifier(v, 128))
        {
            return Err(HistoryError::InvalidInput.into());
        }
        let (mut tx, s) = begin(self, g, true).await?;
        let plane = r.provider == DeliveryProvider::Plane;
        // Routing is selected from persisted project mappings, never payload tenant IDs.
        let selected=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.project_provider_mappings WHERE organization_id=$1 AND project_id=$2 AND (($3 AND plane_connection_id=$4) OR (NOT $3 AND github_connection_id=$4)))").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(plane).bind(r.connection_id.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        if !selected {
            return Err(WorkflowFailure::Conflict);
        }
        let id = append_delivery_reference(&mut tx, s.org, s.project, &r).await?;
        tx.commit().await.map_err(db)?;
        Ok(id)
    }
    pub(super) async fn workflow_command(
        &self,
        g: AuthorizationGrant<StartTask>,
        r: CommandRecord,
    ) -> Result<DomainEventId, WorkflowFailure> {
        validate_command_record(&r)?;
        let (mut tx, s) = begin(self, g, true).await?;
        let fingerprint = command_fingerprint(s, &r)?;
        let t = status(&task(&mut tx, s, r.task_id).await?)?;
        if let Some(id) = command_replay(&mut tx, s, &r, &fingerprint).await? {
            tx.commit().await.map_err(db)?;
            return Ok(id);
        }
        if t.revision != r.expected_revision {
            return Err(HistoryError::Stale.into());
        }
        insert_command(&mut tx, s, &r, &fingerprint).await?;
        let at = now(&mut tx).await?;
        task_event(&mut tx, s, &t, "command_recorded", at, Some(r.id)).await?;
        audit(&mut tx, s, "workflow.command_record", r.id.as_uuid()).await?;
        tx.commit().await.map_err(db)?;
        Ok(r.id)
    }
    pub(super) async fn workflow_correct(
        &self,
        g: AuthorizationGrant<StartTask>,
        c: ExecutionCorrection,
    ) -> Result<(), WorkflowFailure> {
        if !valid_identifier(&c.reason, 1000)
            || c.replacement_summary.len() > 32768
            || c.replacement_summary.contains('\0')
        {
            return Err(HistoryError::InvalidInput.into());
        }
        let (mut tx, s) = begin(self, g, true).await?;
        task(&mut tx, s, c.task_id).await?;
        let (kind, definition, snapshot, event, assignment, stage, result) = match c.target {
            CorrectionTarget::Definition => (
                "definition",
                Some(c.execution_id.as_uuid()),
                None,
                None,
                None,
                None,
                None,
            ),
            CorrectionTarget::Snapshot(id) => {
                ("snapshot", None, Some(id.as_uuid()), None, None, None, None)
            }
            CorrectionTarget::Event(id) => {
                ("event", None, None, Some(id.as_uuid()), None, None, None)
            }
            CorrectionTarget::Assignment(id) => (
                "assignment",
                None,
                None,
                None,
                Some(id.as_uuid()),
                None,
                None,
            ),
            CorrectionTarget::Stage(id) => {
                ("stage", None, None, None, None, Some(id.as_uuid()), None)
            }
            CorrectionTarget::Result => (
                "result",
                None,
                None,
                None,
                None,
                None,
                Some(c.execution_id.as_uuid()),
            ),
        };
        let target_id = definition
            .or(snapshot)
            .or(event)
            .or(assignment)
            .or(stage)
            .or(result)
            .ok_or(HistoryError::InvalidInput)?;
        let previous=sqlx::query("SELECT id,number FROM linex.execution_corrections WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND execution_id=$4 AND target_kind=$5 AND target_id=$6 ORDER BY number DESC LIMIT 1").bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(c.task_id.as_uuid()).bind(c.execution_id.as_uuid()).bind(kind).bind(target_id).fetch_optional(&mut *tx).await.map_err(db)?;
        let (predecessor, number) = previous
            .as_ref()
            .map(|row| {
                Ok::<_, WorkflowFailure>((
                    DomainEventId::from_uuid(row.try_get("id").map_err(internal)?)
                        .map_err(internal)?,
                    row.try_get::<i64, _>("number").map_err(internal)?,
                ))
            })
            .transpose()?
            .map_or((None, 0), |(id, n)| (Some(id), n));
        if c.predecessor_id != predecessor {
            return Err(WorkflowFailure::Conflict);
        }
        sqlx::query("INSERT INTO linex.execution_corrections(id,organization_id,project_id,task_id,execution_id,target_kind,definition_id,snapshot_id,event_id,assignment_id,stage_result_id,result_execution_id,predecessor_id,actor_user_id,reason,replacement_summary,recorded_at,number,predecessor_number) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,clock_timestamp(),$17,$18)")
            .bind(c.id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(c.task_id.as_uuid()).bind(c.execution_id.as_uuid()).bind(kind).bind(definition).bind(snapshot).bind(event).bind(assignment).bind(stage).bind(result).bind(c.predecessor_id.map(DomainEventId::as_uuid)).bind(s.actor.map(linex_domain::UserId::as_uuid)).bind(c.reason).bind(c.replacement_summary).bind(number.checked_add(1).ok_or(HistoryError::Inconsistent)?).bind(predecessor.map(|_|number)).execute(&mut *tx).await.map_err(db)?;
        audit(&mut tx, s, "workflow.correction_append", c.id.as_uuid()).await?;
        tx.commit().await.map_err(db)?;
        Ok(())
    }
}

pub(super) fn command_fingerprint(
    s: super::Scope,
    r: &CommandRecord,
) -> Result<[u8; 32], WorkflowFailure> {
    let actor = s.actor.ok_or(HistoryError::InvalidInput)?;
    Ok(Sha256::digest(command_fingerprint_material(r, actor, s.org, s.project)).into())
}

pub(super) async fn command_replay(
    tx: &mut super::Tx<'_>,
    s: super::Scope,
    r: &CommandRecord,
    fingerprint: &[u8; 32],
) -> Result<Option<DomainEventId>, WorkflowFailure> {
    let existing=sqlx::query("SELECT id,request_fingerprint,kind,expected_task_revision,actor_user_id,delivery_id,provider_actor_id,head_sha,instruction FROM linex.task_commands WHERE organization_id=$1 AND project_id=$2 AND task_id=$3 AND origin=$4 AND source_id=$5 AND source_version IS NOT DISTINCT FROM $6 AND (source_version IS NOT NULL OR delivery_id=$7)")
            .bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(r.task_id.as_uuid()).bind(r.origin.as_str()).bind(&r.source_id).bind(&r.source_version).bind(r.delivery_id.map(DomainEventId::as_uuid)).fetch_optional(&mut **tx).await.map_err(db)?;
    if let Some(row) = existing {
        if row
            .try_get::<Vec<u8>, _>("request_fingerprint")
            .map_err(internal)?
            != *fingerprint
            || row.try_get::<String, _>("kind").map_err(internal)? != r.kind.as_str()
            || row
                .try_get::<i64, _>("expected_task_revision")
                .map_err(internal)?
                != r.expected_revision.get()
            || row
                .try_get::<uuid::Uuid, _>("actor_user_id")
                .map_err(internal)?
                != s.actor.ok_or(HistoryError::InvalidInput)?.as_uuid()
            || row
                .try_get::<Option<uuid::Uuid>, _>("delivery_id")
                .map_err(internal)?
                != r.delivery_id.map(DomainEventId::as_uuid)
            || row
                .try_get::<Option<String>, _>("provider_actor_id")
                .map_err(internal)?
                != r.provider_actor_id
            || row
                .try_get::<Option<String>, _>("head_sha")
                .map_err(internal)?
                != r.head_sha
            || row
                .try_get::<Option<String>, _>("instruction")
                .map_err(internal)?
                != r.instruction
        {
            return Err(WorkflowFailure::Conflict);
        }
        let id =
            DomainEventId::from_uuid(row.try_get("id").map_err(internal)?).map_err(internal)?;
        return Ok(Some(id));
    }
    Ok(None)
}

pub(super) async fn insert_command(
    tx: &mut super::Tx<'_>,
    s: super::Scope,
    r: &CommandRecord,
    fingerprint: &[u8; 32],
) -> Result<(), WorkflowFailure> {
    sqlx::query("INSERT INTO linex.task_commands(id,organization_id,project_id,task_id,origin,kind,source_id,source_version,delivery_id,actor_user_id,provider_actor_id,authorization_generation,authorization_basis,expected_task_revision,request_fingerprint,head_sha,accepted_at,instruction,source_connection_id) VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,clock_timestamp(),$17,(SELECT connection_id FROM linex.task_deliveries WHERE organization_id=$2 AND project_id=$3 AND id=$9))")
            .bind(r.id.as_uuid()).bind(s.org.as_uuid()).bind(s.project.as_uuid()).bind(r.task_id.as_uuid()).bind(r.origin.as_str()).bind(r.kind.as_str()).bind(&r.source_id).bind(&r.source_version).bind(r.delivery_id.map(DomainEventId::as_uuid)).bind(s.actor.map(linex_domain::UserId::as_uuid)).bind(&r.provider_actor_id).bind(s.generation).bind(s.basis).bind(r.expected_revision.get()).bind(fingerprint.as_slice()).bind(&r.head_sha).bind(&r.instruction).execute(&mut **tx).await.map_err(db)?;
    Ok(())
}
