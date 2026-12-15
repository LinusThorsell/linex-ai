//! Secret use linearizes against revocation inside the assignment transaction.
use linex_application::{
    BoxFuture,
    codex_credentials::execution::ExecutionCredentialScope,
    connections::{CredentialEncryption, EncryptedCredential},
    secrets::{
        AdmittedSecret, ExecutionSecretRepository, SecretUse, SecretUseFailure as Failure, binding,
        environment::validate_environment_bindings,
    },
};
use linex_domain::{AuditEventId, SecretId, SecretVersionId, project_settings::EnvironmentStage};
use serde_json::json;
use sqlx::{Row, postgres::PgRow};
use uuid::Uuid;

use super::{Tx, kind, scope, stage_name};
use crate::{PostgresPersistence, context::begin_tenant};

fn unavailable<T>(_: T) -> Failure {
    Failure::Unavailable
}

fn purpose(requested: &SecretUse<'_>) -> &'static str {
    match requested {
        SecretUse::Environment(stage) => stage_name(*stage),
        SecretUse::Registry { .. } => "registry_pull",
    }
}

async fn lock_assignment(
    tx: &mut Tx<'_>,
    assignment: ExecutionCredentialScope,
    requested: &SecretUse<'_>,
) -> Result<Option<Uuid>, Failure> {
    let org = assignment.organization.as_uuid();
    let project = assignment.project.as_uuid();
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state='active' FROM linex.organizations WHERE id=$1 FOR SHARE",
    )
    .bind(org)
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    if active != Some(true) {
        return Ok(None);
    }
    #[cfg(test)]
    crate::context::pause_after_organization_lock(assignment.organization).await;
    let project_generation = sqlx::query_scalar::<_, i64>(
        "SELECT grant_generation FROM linex.projects
        WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR SHARE",
    )
    .bind(org)
    .bind(project)
    .fetch_optional(&mut **tx)
    .await
    .map_err(unavailable)?;
    if project_generation.is_none() {
        return Ok(None);
    }
    let current = sqlx::query_as::<_, (Uuid, String)>("SELECT e.settings_revision_id, r.phase
        FROM linex.tasks t JOIN linex.execution_runtime r
            ON (r.organization_id,r.project_id,r.task_id)=(t.organization_id,t.project_id,t.id)
        JOIN linex.executions e ON (e.organization_id,e.project_id,e.task_id,e.id)=(r.organization_id,r.project_id,r.task_id,r.execution_id)
        JOIN linex.execution_assignments a
            ON (a.organization_id,a.project_id,a.task_id,a.execution_id,a.id)=(r.organization_id,r.project_id,r.task_id,r.execution_id,r.assignment_id)
        JOIN linex.execution_events event
            ON (event.organization_id,event.project_id,event.task_id,event.execution_id,event.revision)
              =(r.organization_id,r.project_id,r.task_id,r.execution_id,r.revision)
            AND event.assignment_id=r.assignment_id AND event.fence=r.fence AND event.phase=r.phase
            AND event.deadline IS NOT DISTINCT FROM r.deadline AND event.ended_at IS NOT DISTINCT FROM r.ended_at
        WHERE r.organization_id=$1 AND r.project_id=$2 AND r.task_id=$3 AND r.execution_id=$4
            AND r.assignment_id=$5 AND r.fence=$6 AND a.fence=r.fence AND a.disposition='reserved'
            AND (r.deadline IS NULL OR r.deadline>clock_timestamp()) AND r.ended_at IS NULL
            AND t.lifecycle_state IN ('assessing','implementing','validating')
        FOR UPDATE OF t,r")
        .bind(org).bind(project).bind(assignment.task.as_uuid()).bind(assignment.execution.as_uuid())
        .bind(assignment.assignment.as_uuid()).bind(assignment.fence)
        .fetch_optional(&mut **tx).await.map_err(unavailable)?;
    Ok(current.and_then(|(settings, phase)| {
        let phase_allowed = match requested {
            SecretUse::Environment(EnvironmentStage::Bootstrap) => {
                matches!(phase.as_str(), "assessing" | "implementing")
            }
            SecretUse::Environment(EnvironmentStage::Codex) => {
                matches!(phase.as_str(), "assessing" | "implementing")
            }
            SecretUse::Environment(EnvironmentStage::Validation) => phase == "validating",
            SecretUse::Environment(EnvironmentStage::AppStart | EnvironmentStage::AppStop)
            | SecretUse::Registry { .. } => {
                matches!(phase.as_str(), "assessing" | "implementing" | "validating")
            }
        };
        phase_allowed.then_some(settings)
    }))
}

async fn candidates(
    tx: &mut Tx<'_>,
    assignment: ExecutionCredentialScope,
    settings: Uuid,
    requested: &SecretUse<'_>,
) -> Result<Vec<PgRow>, Failure> {
    let (stage, grant) = match requested {
        SecretUse::Environment(stage) => (Some(stage_name(*stage)), None),
        SecretUse::Registry { grant, .. } => (None, Some(grant.as_uuid())),
    };
    sqlx::query("SELECT r.secret_id,r.version_id,r.environment_name,
               g.kind,g.registry_hostname,g.namespace_prefix,g.environment_stages,
               g.grant_generation=p.grant_generation AND c.grant_generation=p.grant_generation
                AND g.revoked_at IS NULL AND s.removed_at IS NULL AND v.revoked_at IS NULL AS allowed
        FROM linex.execution_secret_pins pin
        JOIN linex.settings_secret_references r USING (organization_id,project_id,settings_id,binding_number)
        JOIN linex.settings_secret_context c USING (organization_id,project_id,settings_id)
        JOIN linex.projects p ON (p.organization_id,p.id)=(r.organization_id,r.project_id)
        JOIN linex.project_secret_grants g ON (g.organization_id,g.project_id,g.id,g.secret_id)=(r.organization_id,r.project_id,r.grant_id,r.secret_id)
        JOIN linex.organization_secrets s ON (s.organization_id,s.id)=(r.organization_id,r.secret_id)
        JOIN linex.secret_value_versions v ON (v.organization_id,v.secret_id,v.id)=(r.organization_id,r.secret_id,r.version_id)
        WHERE pin.organization_id=$1 AND pin.project_id=$2 AND pin.execution_id=$3 AND pin.settings_id=$4
            AND (($5::text IS NOT NULL AND $5=ANY(r.stages) AND r.environment_name IS NOT NULL)
                OR ($6::uuid IS NOT NULL AND r.grant_id=$6 AND r.environment_name IS NULL))
        ORDER BY r.binding_number")
        .bind(assignment.organization.as_uuid()).bind(assignment.project.as_uuid()).bind(assignment.execution.as_uuid())
        .bind(settings).bind(stage).bind(grant).fetch_all(&mut **tx).await.map_err(unavailable)
}

async fn decrypt(
    tx: &mut Tx<'_>,
    assignment: ExecutionCredentialScope,
    rows: Vec<PgRow>,
    requested: &SecretUse<'_>,
    encryption: &dyn CredentialEncryption,
) -> Result<Vec<AdmittedSecret>, Failure> {
    if matches!(requested, SecretUse::Registry { .. }) && rows.len() != 1 {
        return Err(Failure::SecretUnavailable);
    }
    let mut admitted = Vec::with_capacity(rows.len());
    for row in rows {
        let scope = scope(&row).map_err(unavailable)?;
        let allowed: bool = row.try_get("allowed").map_err(unavailable)?;
        let scoped = match requested {
            SecretUse::Environment(stage) => {
                matches!(&scope, linex_domain::secrets::GrantScope::AgentEnvironment { stages } if stages.contains(stage))
            }
            SecretUse::Registry {
                hostname,
                repository,
                ..
            } => scope.permits_repository(hostname, repository),
        };
        if !allowed || !scoped {
            return Err(Failure::SecretUnavailable);
        }
        let org = assignment.organization;
        let secret = SecretId::from_uuid(row.try_get("secret_id").map_err(unavailable)?)
            .map_err(unavailable)?;
        let version = SecretVersionId::from_uuid(row.try_get("version_id").map_err(unavailable)?)
            .map_err(unavailable)?;
        let kind = kind(&row).map_err(unavailable)?;
        let envelope = sqlx::query(
            "SELECT algorithm,key_version,nonce,ciphertext FROM linex.secret_value_envelopes
            WHERE organization_id=$1 AND secret_id=$2 AND version_id=$3",
        )
        .bind(org.as_uuid())
        .bind(secret.as_uuid())
        .bind(version.as_uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(unavailable)?
        .ok_or(Failure::SecretUnavailable)?;
        let material = encryption
            .decrypt(
                binding(org, secret, version, kind).map_err(unavailable)?,
                &EncryptedCredential {
                    algorithm: envelope.try_get("algorithm").map_err(unavailable)?,
                    key_version: envelope.try_get("key_version").map_err(unavailable)?,
                    nonce: envelope.try_get("nonce").map_err(unavailable)?,
                    ciphertext: envelope.try_get("ciphertext").map_err(unavailable)?,
                },
            )
            .map_err(unavailable)?;
        admitted.push(AdmittedSecret {
            version,
            environment_name: row.try_get("environment_name").map_err(unavailable)?,
            material,
        });
    }
    if matches!(requested, SecretUse::Environment(_)) {
        validate_environment_bindings(&admitted)?;
    }
    Ok(admitted)
}

async fn audit(
    tx: &mut Tx<'_>,
    assignment: ExecutionCredentialScope,
    requested: &SecretUse<'_>,
    result: &Result<Vec<AdmittedSecret>, Failure>,
) -> Result<(), Failure> {
    let (action, outcome, versions) = match result {
        Ok(admitted) => (
            "secret.use_admitted",
            "admitted",
            admitted
                .iter()
                .map(|value| value.version)
                .collect::<Vec<_>>(),
        ),
        Err(Failure::AssignmentUnavailable) => {
            ("secret.use_denied", "assignment_unavailable", Vec::new())
        }
        Err(Failure::SecretUnavailable) => ("secret.use_denied", "secret_unavailable", Vec::new()),
        Err(Failure::Unavailable) => ("secret.use_denied", "unavailable", Vec::new()),
    };
    let grant = match requested {
        SecretUse::Environment(_) => None,
        SecretUse::Registry { grant, .. } => Some(*grant),
    };
    let metadata = json!({"project_id":assignment.project,"execution_id":assignment.execution,
        "assignment_id":assignment.assignment,"fence":assignment.fence,"purpose":purpose(requested),
        "version_ids":versions,"grant_id":grant,"outcome":outcome});
    sqlx::query("INSERT INTO linex.audit_events
        (id,actor_type,actor_system,effective_scope,organization_id,action,target_type,target_id,after_state,correlation_id,occurred_at)
        VALUES ($1,'system','manager','organization',$2,$3,'organization',$2,$4::jsonb,$5,clock_timestamp())")
        .bind(AuditEventId::generate().as_uuid()).bind(assignment.organization.as_uuid()).bind(action)
        .bind(metadata.to_string()).bind(assignment.correlation.as_uuid())
        .execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}

impl ExecutionSecretRepository for PostgresPersistence {
    fn admit_secret_use<'a>(
        &'a self,
        assignment: ExecutionCredentialScope,
        requested: SecretUse<'a>,
        encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<Vec<AdmittedSecret>, Failure>> {
        Box::pin(async move {
            let mut tx = begin_tenant(&self.pool, assignment.tenant_context())
                .await
                .map_err(unavailable)?;
            sqlx::query(
                "SELECT pg_catalog.set_config('linex.workflow_project',$1,true),
                                pg_catalog.set_config('linex.secret_use_execution',$2,true)",
            )
            .bind(assignment.project.to_string())
            .bind(assignment.execution.to_string())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            let result =
                if let Some(settings) = lock_assignment(&mut tx, assignment, &requested).await? {
                    if pins_complete(&mut tx, assignment, settings).await? {
                        let rows = candidates(&mut tx, assignment, settings, &requested).await?;
                        decrypt(&mut tx, assignment, rows, &requested, encryption).await
                    } else {
                        Err(Failure::SecretUnavailable)
                    }
                } else {
                    Err(Failure::AssignmentUnavailable)
                };
            audit(&mut tx, assignment, &requested, &result).await?;
            tx.commit().await.map_err(unavailable)?;
            result
        })
    }
}

async fn pins_complete(
    tx: &mut Tx<'_>,
    assignment: ExecutionCredentialScope,
    settings: Uuid,
) -> Result<bool, Failure> {
    let count_matches = sqlx::query_scalar("SELECT c.reference_count = (
        SELECT count(*) FROM linex.execution_secret_pins p
        WHERE (p.organization_id,p.project_id,p.settings_id)=(c.organization_id,c.project_id,c.settings_id)
          AND p.execution_id=$4)
        FROM linex.settings_secret_context c WHERE c.organization_id=$1 AND c.project_id=$2 AND c.settings_id=$3")
        .bind(assignment.organization.as_uuid()).bind(assignment.project.as_uuid()).bind(settings)
        .bind(assignment.execution.as_uuid()).fetch_optional(&mut **tx).await.map_err(unavailable)?;
    Ok(count_matches == Some(true))
}
