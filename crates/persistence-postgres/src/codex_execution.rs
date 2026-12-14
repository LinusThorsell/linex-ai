use linex_application::{
    BoxFuture, ProtocolSecret,
    codex_credentials::{
        CodexCredentialKind, MAX_AUTH_BUNDLE_BYTES, binding,
        execution::{
            CheckedOutGeneration, CredentialUseFailure as Failure, ExecutionCredential,
            ExecutionCredentialRepository, ExecutionCredentialScope, MAX_REFRESH_CONFLICTS,
            RefreshDisposition, UsageObservation,
        },
    },
    connections::{
        ConnectionHealth, CredentialBinding, CredentialEncryption, CredentialType,
        EncryptedCredential,
    },
    ports::providers::CodexRefreshValidator,
};
use linex_domain::{CredentialVersionId, ProviderConnectionId};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use uuid::Uuid;

use crate::{PostgresPersistence, context::begin_codex_use, key_lifecycle::admit_credential_write};

type Tx<'a> = Transaction<'a, Postgres>;

fn unavailable<T>(_: T) -> Failure {
    Failure::Unavailable
}

struct UseTransaction<'a> {
    tx: Tx<'a>,
    scope: ExecutionCredentialScope,
    version: CredentialVersionId,
    kind: CodexCredentialKind,
}

async fn begin(
    repository: &PostgresPersistence,
    scope: ExecutionCredentialScope,
) -> Result<UseTransaction<'_>, Failure> {
    let mut tx = begin_codex_use(&repository.pool, scope)
        .await
        .map_err(unavailable)?;
    sqlx::query("SELECT pg_catalog.set_config('linex.workflow_project', $1, true)")
        .bind(scope.project.to_string())
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
    let org = scope.organization.as_uuid();
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state = 'active' FROM linex.organizations WHERE id = $1 FOR UPDATE",
    )
    .bind(org)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?;
    if active != Some(true) {
        return Err(Failure::AssignmentUnavailable);
    }
    let project = sqlx::query_scalar::<_, bool>(
        "SELECT ordinary_access AND lifecycle_state <> 'deleting'
         FROM linex.projects WHERE organization_id = $1 AND id = $2 FOR SHARE",
    )
    .bind(org)
    .bind(scope.project.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?;
    if project != Some(true) {
        return Err(Failure::AssignmentUnavailable);
    }
    let pinned = sqlx::query_scalar::<_, Option<Uuid>>(
        "SELECT definition.credential_version_id
         FROM linex.execution_runtime AS runtime
         JOIN linex.execution_events AS event
            ON (event.organization_id, event.project_id, event.task_id, event.execution_id, event.revision)
             = (runtime.organization_id, runtime.project_id, runtime.task_id, runtime.execution_id, runtime.revision)
           AND event.assignment_id = runtime.assignment_id AND event.fence = runtime.fence
           AND event.phase = runtime.phase AND event.deadline IS NOT DISTINCT FROM runtime.deadline
           AND event.ended_at IS NOT DISTINCT FROM runtime.ended_at
         JOIN linex.execution_assignments AS assignment
            ON (assignment.organization_id, assignment.project_id, assignment.task_id, assignment.execution_id, assignment.id)
             = (runtime.organization_id, runtime.project_id, runtime.task_id, runtime.execution_id, runtime.assignment_id)
         JOIN linex.executions AS definition
            ON (definition.organization_id, definition.project_id, definition.task_id, definition.id)
             = (runtime.organization_id, runtime.project_id, runtime.task_id, runtime.execution_id)
         JOIN linex.tasks AS task
            ON (task.organization_id, task.project_id, task.id)
             = (runtime.organization_id, runtime.project_id, runtime.task_id)
         WHERE runtime.organization_id = $1 AND runtime.project_id = $2 AND runtime.task_id = $3
           AND runtime.execution_id = $4 AND runtime.assignment_id = $5 AND runtime.fence = $6
           AND assignment.fence = runtime.fence AND assignment.disposition = 'reserved'
           AND runtime.phase IN ('assessing', 'implementing', 'validating')
           AND (runtime.deadline IS NULL OR runtime.deadline > clock_timestamp())
           AND task.lifecycle_state IN ('assessing', 'implementing', 'validating')
         FOR UPDATE OF runtime, task",
    )
    .bind(org)
    .bind(scope.project.as_uuid())
    .bind(scope.task.as_uuid())
    .bind(scope.execution.as_uuid())
    .bind(scope.assignment.as_uuid())
    .bind(scope.fence)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .ok_or(Failure::AssignmentUnavailable)?
    .ok_or(Failure::CredentialUnavailable)?;
    let version = CredentialVersionId::from_uuid(pinned).map_err(unavailable)?;
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.codex_use_version', $1, true),
                pg_catalog.set_config('linex.codex_use_execution', $2, true)",
    )
    .bind(version.to_string())
    .bind(scope.execution.to_string())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    let kind = sqlx::query_scalar::<_, String>(
        "SELECT version.kind FROM linex.codex_credential_versions AS version
         JOIN linex.codex_credential_heads AS head USING (organization_id)
         WHERE version.organization_id = $1 AND version.id = $2 AND head.active_version_id IS NOT NULL
           AND (head.revoked_before IS NULL OR version.created_at > head.revoked_before)",
    )
    .bind(org)
    .bind(pinned)
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .and_then(|kind| CodexCredentialKind::from_storage(&kind))
    .ok_or(Failure::CredentialUnavailable)?;
    Ok(UseTransaction {
        tx,
        scope,
        version,
        kind,
    })
}

pub(crate) fn refresh_binding(
    organization: linex_domain::OrganizationId,
    version: CredentialVersionId,
    material: Uuid,
) -> Result<CredentialBinding, Failure> {
    Ok(CredentialBinding {
        organization_id: organization,
        connection_id: ProviderConnectionId::from_uuid(version.as_uuid()).map_err(unavailable)?,
        version_id: CredentialVersionId::from_uuid(material).map_err(unavailable)?,
        credential_type: CredentialType::CodexChatGptRefresh,
    })
}

fn open(
    encryption: &dyn CredentialEncryption,
    associated: CredentialBinding,
    row: &PgRow,
) -> Result<ProtocolSecret, Failure> {
    let envelope = EncryptedCredential {
        algorithm: row.try_get("algorithm").map_err(unavailable)?,
        key_version: row.try_get("key_version").map_err(unavailable)?,
        nonce: row.try_get("nonce").map_err(unavailable)?,
        ciphertext: row.try_get("ciphertext").map_err(unavailable)?,
    };
    encryption
        .decrypt(associated, &envelope)
        .map_err(unavailable)
}

impl UseTransaction<'_> {
    async fn generation(&mut self) -> Result<i64, Failure> {
        Ok(sqlx::query_scalar(
            "SELECT generation FROM linex.codex_refresh_current WHERE organization_id = $1 AND version_id = $2",
        )
        .bind(self.scope.organization.as_uuid())
        .bind(self.version.as_uuid())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(unavailable)?
        .unwrap_or(0))
    }

    async fn load_use(&mut self) -> Result<Option<PgRow>, Failure> {
        sqlx::query(
            "SELECT assignment_id, generation, serial, retry_used, reported, refresh_result
             FROM linex.codex_execution_uses WHERE organization_id = $1 AND project_id = $2
               AND task_id = $3 AND execution_id = $4",
        )
        .bind(self.scope.organization.as_uuid())
        .bind(self.scope.project.as_uuid())
        .bind(self.scope.task.as_uuid())
        .bind(self.scope.execution.as_uuid())
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(unavailable)
    }

    async fn require_use(&mut self, checked: CheckedOutGeneration) -> Result<PgRow, Failure> {
        let row = self
            .load_use()
            .await?
            .ok_or(Failure::AssignmentUnavailable)?;
        if self.version != checked.version
            || self.kind != checked.kind
            || row
                .try_get::<Uuid, _>("assignment_id")
                .map_err(unavailable)?
                != checked.scope.assignment.as_uuid()
            || row.try_get::<i64, _>("generation").map_err(unavailable)? != checked.generation
            || row.try_get::<i64, _>("serial").map_err(unavailable)? != checked.serial
        {
            return Err(Failure::AssignmentUnavailable);
        }
        Ok(row)
    }

    async fn current_material(
        &mut self,
        encryption: &dyn CredentialEncryption,
    ) -> Result<(i64, ProtocolSecret), Failure> {
        let org = self.scope.organization.as_uuid();
        let version = self.version.as_uuid();
        let refresh = sqlx::query(
            "SELECT generation, material_id, algorithm, key_version, nonce, ciphertext
             FROM linex.codex_refresh_current WHERE organization_id = $1 AND version_id = $2",
        )
        .bind(org)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        let (generation, associated, row) = if let Some(row) = refresh {
            let material = row.try_get("material_id").map_err(unavailable)?;
            let generation = row.try_get("generation").map_err(unavailable)?;
            (
                generation,
                refresh_binding(self.scope.organization, self.version, material)?,
                row,
            )
        } else {
            let row = sqlx::query(
                "SELECT algorithm, key_version, nonce, ciphertext
                 FROM linex.codex_credential_versions WHERE organization_id = $1 AND id = $2",
            )
            .bind(org)
            .bind(version)
            .fetch_one(&mut *self.tx)
            .await
            .map_err(unavailable)?;
            let associated = binding(
                self.scope.organization,
                self.version,
                self.kind.credential_type(),
            )
            .map_err(unavailable)?;
            (0, associated, row)
        };
        Ok((generation, open(encryption, associated, &row)?))
    }

    async fn issue(
        mut self,
        retry_used: bool,
        encryption: &dyn CredentialEncryption,
    ) -> Result<ExecutionCredential, Failure> {
        let org = self.scope.organization.as_uuid();
        let version = self.version.as_uuid();
        let failed = sqlx::query_scalar::<_, bool>(
            "SELECT failure IS NOT NULL FROM linex.codex_use_state WHERE organization_id = $1 AND version_id = $2",
        )
        .bind(org)
        .bind(version)
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        if failed == Some(true) {
            return Err(Failure::CredentialUnavailable);
        }
        let (generation, material) = self.current_material(encryption).await?;
        let serial = sqlx::query_scalar::<_, i64>(
            "INSERT INTO linex.codex_use_state AS state (organization_id, version_id, issued)
             VALUES ($1, $2, 1)
             ON CONFLICT (organization_id, version_id) DO UPDATE SET issued = state.issued + 1
             RETURNING issued",
        )
        .bind(org)
        .bind(version)
        .fetch_one(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        sqlx::query(
            "INSERT INTO linex.codex_execution_uses
                (organization_id, project_id, task_id, execution_id, assignment_id, generation, serial, retry_used)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (organization_id, project_id, task_id, execution_id) DO UPDATE
             SET assignment_id = EXCLUDED.assignment_id, generation = EXCLUDED.generation,
                 serial = EXCLUDED.serial, retry_used = EXCLUDED.retry_used, reported = false, refresh_result = NULL",
        )
        .bind(org)
        .bind(self.scope.project.as_uuid())
        .bind(self.scope.task.as_uuid())
        .bind(self.scope.execution.as_uuid())
        .bind(self.scope.assignment.as_uuid())
        .bind(generation)
        .bind(serial)
        .bind(retry_used)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        let checked_out = CheckedOutGeneration {
            scope: self.scope,
            version: self.version,
            kind: self.kind,
            generation,
            serial,
        };
        self.audit("codex_credential.checkout", None).await?;
        self.tx.commit().await.map_err(unavailable)?;
        Ok(ExecutionCredential {
            checked_out,
            material,
        })
    }

    async fn audit(
        &mut self,
        action: &'static str,
        reason: Option<&'static str>,
    ) -> Result<(), Failure> {
        sqlx::query(
            "INSERT INTO linex.audit_events
              (id, actor_type, actor_system, effective_scope, organization_id, action, target_type, target_id,
               after_state, correlation_id, occurred_at)
             VALUES ($1, 'system', 'manager', 'organization', $2, $3, 'organization', $2,
               jsonb_build_object('execution_id', $4::uuid, 'version_id', $5::uuid, 'code', $6::text), $7, clock_timestamp())",
        )
        .bind(linex_domain::AuditEventId::generate().as_uuid())
        .bind(self.scope.organization.as_uuid())
        .bind(action)
        .bind(self.scope.execution.as_uuid())
        .bind(self.version.as_uuid())
        .bind(reason)
        .bind(self.scope.correlation.as_uuid())
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        Ok(())
    }

    async fn mark_failure(&mut self, reason: &'static str) -> Result<(), Failure> {
        sqlx::query(
            "UPDATE linex.codex_use_state SET failure = COALESCE(failure, $3)
             WHERE organization_id = $1 AND version_id = $2",
        )
        .bind(self.scope.organization.as_uuid())
        .bind(self.version.as_uuid())
        .bind(reason)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        self.audit("codex_credential.failure", Some(reason)).await?;
        crate::workflow::codex_queue::enqueue(&mut self.tx, self.scope.organization)
            .await
            .map_err(unavailable)?;
        Ok(())
    }

    async fn report(&mut self, refresh: Option<&'static str>) -> Result<(), Failure> {
        sqlx::query(
            "UPDATE linex.codex_execution_uses
             SET reported = reported OR $5::text IS NULL, refresh_result = COALESCE($5, refresh_result)
             WHERE organization_id = $1 AND project_id = $2 AND task_id = $3 AND execution_id = $4",
        )
        .bind(self.scope.organization.as_uuid())
        .bind(self.scope.project.as_uuid())
        .bind(self.scope.task.as_uuid())
        .bind(self.scope.execution.as_uuid())
        .bind(refresh)
        .execute(&mut *self.tx)
        .await
        .map_err(unavailable)?;
        Ok(())
    }
}

async fn save(
    repository: &PostgresPersistence,
    checked: CheckedOutGeneration,
    bundle: ProtocolSecret,
    validator: &dyn CodexRefreshValidator,
    encryption: &dyn CredentialEncryption,
) -> Result<RefreshDisposition, Failure> {
    let mut state = begin(repository, checked.scope).await?;
    let usage = state.require_use(checked).await?;
    if state.kind != CodexCredentialKind::ChatGpt {
        return Err(Failure::InvalidRefresh);
    }
    match usage
        .try_get::<Option<&str>, _>("refresh_result")
        .map_err(unavailable)?
    {
        Some("stored") => return Ok(RefreshDisposition::Stored),
        Some("superseded") => return Ok(RefreshDisposition::Superseded),
        Some("failed") => return Err(Failure::RefreshSaveFailed),
        Some(_) => return Err(Failure::Unavailable),
        None => {}
    }
    let org = checked.scope.organization.as_uuid();
    let version = checked.version.as_uuid();
    let generation = state.generation().await?;
    if generation != checked.generation {
        let conflicts = sqlx::query_scalar::<_, i16>(
            "UPDATE linex.codex_use_state SET refresh_conflicts = LEAST(refresh_conflicts + 1, $3)
             WHERE organization_id = $1 AND version_id = $2 RETURNING refresh_conflicts",
        )
        .bind(org)
        .bind(version)
        .bind(MAX_REFRESH_CONFLICTS)
        .fetch_one(&mut *state.tx)
        .await
        .map_err(unavailable)?;
        if conflicts == MAX_REFRESH_CONFLICTS {
            state.mark_failure("refresh_conflicts").await?;
        }
        state.report(Some("superseded")).await?;
        state.tx.commit().await.map_err(unavailable)?;
        return Ok(RefreshDisposition::Superseded);
    }
    let material = CredentialVersionId::generate().as_uuid();
    let associated = refresh_binding(checked.scope.organization, checked.version, material)?;
    if !(1..=MAX_AUTH_BUNDLE_BYTES).contains(&bundle.expose().len()) {
        return Err(Failure::InvalidRefresh);
    }
    let (_, current) = state.current_material(encryption).await?;
    if !validator.same_account(&current, &bundle) {
        return Err(Failure::InvalidRefresh);
    }
    drop(current);
    let envelope = encryption
        .encrypt(associated, &bundle)
        .map_err(|_| Failure::RefreshSaveFailed)?;
    drop(bundle);
    admit_credential_write(&mut state.tx, &envelope.key_version)
        .await
        .map_err(|_| Failure::RefreshSaveFailed)?;
    let updated = sqlx::query(
        "INSERT INTO linex.codex_refresh_current AS current
             (organization_id, version_id, generation, material_id, algorithm, key_version, nonce, ciphertext)
         VALUES ($1, $2, $3 + 1, $4, $5, $6, $7, $8)
         ON CONFLICT (organization_id, version_id) DO UPDATE SET
             generation = EXCLUDED.generation, material_id = EXCLUDED.material_id, key_version = EXCLUDED.key_version,
             nonce = EXCLUDED.nonce, ciphertext = EXCLUDED.ciphertext
         WHERE current.generation = $3",
    )
    .bind(org)
    .bind(version)
    .bind(generation)
    .bind(material)
    .bind(envelope.algorithm)
    .bind(envelope.key_version)
    .bind(envelope.nonce)
    .bind(envelope.ciphertext)
    .execute(&mut *state.tx)
    .await
    .map_err(|_| Failure::RefreshSaveFailed)?;
    if updated.rows_affected() != 1 {
        return Err(Failure::RefreshSaveFailed);
    }
    state
        .report(Some("stored"))
        .await
        .map_err(|_| Failure::RefreshSaveFailed)?;
    state
        .tx
        .commit()
        .await
        .map_err(|_| Failure::RefreshSaveFailed)?;
    Ok(RefreshDisposition::Stored)
}

impl ExecutionCredentialRepository for PostgresPersistence {
    fn checkout<'a>(
        &'a self,
        scope: ExecutionCredentialScope,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<ExecutionCredential, Failure>> {
        Box::pin(async move {
            let mut state = begin(self, scope).await?;
            let retry_used = if let Some(row) = state.load_use().await? {
                if row
                    .try_get::<Uuid, _>("assignment_id")
                    .map_err(unavailable)?
                    == scope.assignment.as_uuid()
                {
                    return Err(Failure::AlreadyCheckedOut);
                }
                row.try_get("retry_used").map_err(unavailable)?
            } else {
                false
            };
            state.issue(retry_used, encryption).await
        })
    }

    fn retry_after_stale_auth<'a>(
        &'a self,
        previous: CheckedOutGeneration,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<ExecutionCredential, Failure>> {
        Box::pin(async move {
            let mut state = begin(self, previous.scope).await?;
            let usage = state.require_use(previous).await?;
            let retry_used: bool = usage.try_get("retry_used").map_err(unavailable)?;
            if previous.may_restart(retry_used, state.generation().await?) {
                return state.issue(true, encryption).await;
            }
            state.mark_failure("authentication_failed").await?;
            state.tx.commit().await.map_err(unavailable)?;
            Err(Failure::AuthenticationFailed)
        })
    }

    fn save_refresh<'a>(
        &'a self,
        previous: CheckedOutGeneration,
        bundle: ProtocolSecret,
        validator: &'a dyn CodexRefreshValidator,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<RefreshDisposition, Failure>> {
        Box::pin(async move {
            let result = save(self, previous, bundle, validator, encryption).await;
            if result == Err(Failure::RefreshSaveFailed) {
                let mut state = begin(self, previous.scope).await?;
                let usage = state.require_use(previous).await?;
                if usage
                    .try_get::<Option<&str>, _>("refresh_result")
                    .map_err(unavailable)?
                    .is_none()
                    && state.generation().await? == previous.generation
                {
                    state.mark_failure("refresh_save_failed").await?;
                    state.report(Some("failed")).await?;
                }
                state.tx.commit().await.map_err(unavailable)?;
            }
            result
        })
    }

    fn observe_use(
        &self,
        checked: CheckedOutGeneration,
        observation: UsageObservation,
    ) -> BoxFuture<'_, Result<bool, Failure>> {
        Box::pin(async move {
            let mut state = begin(self, checked.scope).await?;
            let usage = state.require_use(checked).await?;
            let current = state.generation().await?;
            let saved = usage
                .try_get::<Option<&str>, _>("refresh_result")
                .map_err(unavailable)?
                == Some("stored");
            if usage.try_get::<bool, _>("reported").map_err(unavailable)?
                || !checked.can_report(saved, current)
            {
                return Ok(false);
            }
            let health = match observation.health {
                ConnectionHealth::Missing => Some(ConnectionHealth::Denied),
                ConnectionHealth::Unchecked => None,
                known => Some(known),
            };
            let updated = sqlx::query(
                "UPDATE linex.codex_use_state SET observed = $3, observed_at = clock_timestamp(), health = $4,
                   last_success_at = CASE WHEN $5 THEN clock_timestamp() ELSE last_success_at END,
                   used_percent = $6, resets_at = $7, rate_limited = $8
                 WHERE organization_id = $1 AND version_id = $2 AND observed < $3
                   AND NOT EXISTS (
                     SELECT 1 FROM linex.codex_credential_heads AS head
                     WHERE head.organization_id = $1 AND head.active_version_id = $2 AND head.tested_after_use >= $3
                   )",
            )
            .bind(checked.scope.organization.as_uuid())
            .bind(checked.version.as_uuid())
            .bind(checked.serial)
            .bind(health.map(ConnectionHealth::as_str))
            .bind(observation.successful_use)
            .bind(observation.rate.used_percent.filter(|percent| *percent <= 100).map(i16::from))
            .bind(observation.rate.resets_at.map(linex_domain::UtcTimestamp::as_offset_datetime))
            .bind(observation.rate.limited)
            .execute(&mut *state.tx)
            .await
            .map_err(unavailable)?;
            state.report(None).await?;
            if updated.rows_affected() == 1 {
                crate::workflow::codex_queue::enqueue(&mut state.tx, checked.scope.organization)
                    .await
                    .map_err(unavailable)?;
            }
            state.tx.commit().await.map_err(unavailable)?;
            Ok(updated.rows_affected() == 1)
        })
    }
}
