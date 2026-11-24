use super::{access, failure};
use crate::{
    PostgresPersistence,
    projects::{Access, Tx, audit, begin, load, mapping, settings, summary},
};
use linex_application::project_setup::policy::{self, SetupClaimDecision, SetupClaimFacts};
use linex_application::{
    AuthorizationGrant, BoxFuture, ConfigureProjectSettings, PlatformAdminContext, TenancyFailure,
    ports::providers::{ExternalId, ResourceScope},
    project_settings::SettingsRevision,
    project_setup::{
        SetupBinding,
        service::{
            PlatformProjectSetupRepository, ProjectSetupRepository, SetupAuthority,
            SetupFailureCode, SetupLease, SetupOperation, SetupOperationState, StartProjectSetup,
        },
    },
};
use linex_domain::{
    AdministrativeReason, ConnectionOperationId, CredentialVersionId, OrganizationId, ProjectId,
    Revision, UtcTimestamp,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use sqlx::{Row, postgres::PgRow};

fn db(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
fn revision(row: &PgRow, key: &str) -> Result<Revision, TenancyFailure> {
    Revision::new(row.try_get(key).map_err(invalid)?).map_err(invalid)
}
fn timestamp(row: &PgRow, key: &str) -> Result<UtcTimestamp, TenancyFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(key).map_err(invalid)?).map_err(invalid)
}
fn optional_timestamp(row: &PgRow, key: &str) -> Result<Option<UtcTimestamp>, TenancyFailure> {
    row.try_get::<Option<time::OffsetDateTime>, _>(key)
        .map_err(invalid)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(invalid)
}
pub(super) fn operation(row: &PgRow) -> Result<SetupOperation, TenancyFailure> {
    use SetupFailureCode as E;
    Ok(SetupOperation {
        number: revision(row, "number")?,
        id: ConnectionOperationId::from_uuid(row.try_get("id").map_err(invalid)?)
            .map_err(invalid)?,
        state: match row.try_get::<&str, _>("state").map_err(invalid)? {
            "pending" => SetupOperationState::Pending,
            "running" => SetupOperationState::Running,
            "succeeded" => SetupOperationState::Succeeded,
            "failed" => SetupOperationState::Failed,
            "canceled" => SetupOperationState::Canceled,
            _ => return Err(invalid(())),
        },
        error: match row
            .try_get::<Option<&str>, _>("error_code")
            .map_err(invalid)?
        {
            None => None,
            Some("permission_missing") => Some(E::PermissionMissing),
            Some("resource_missing") => Some(E::ResourceMissing),
            Some("rate_limited") => Some(E::RateLimited),
            Some("unavailable") => Some(E::Unavailable),
            Some("invalid_response") => Some(E::InvalidResponse),
            Some("stale_configuration") => Some(E::StaleConfiguration),
            Some("forbidden") => Some(E::Forbidden),
            _ => return Err(invalid(())),
        },
        created_at: timestamp(row, "created_at")?,
        finished_at: optional_timestamp(row, "finished_at")?,
        retry_at: optional_timestamp(row, "retry_at")?,
    })
}
pub(super) async fn read_operation(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    id: ConnectionOperationId,
) -> Result<PgRow, TenancyFailure> {
    sqlx::query("SELECT *,clock_timestamp() AS observed_now FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 AND id=$3 FOR UPDATE")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::NotFound)
}
pub(crate) async fn current(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
) -> Result<(SetupBinding, SettingsRevision), TenancyFailure> {
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state='active' FROM linex.organizations WHERE id=$1",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .unwrap_or(false);
    if !active {
        return Err(TenancyFailure::OrganizationSuspended);
    }
    let row = load(tx, org, project).await.map_err(failure)?;
    let project_summary = summary(&row).map_err(failure)?;
    let mappings = mapping(tx, org, project)
        .await
        .map_err(failure)?
        .ok_or(TenancyFailure::InvalidInput)?;
    let head = settings::head(tx, org, project)
        .await
        .map_err(|_| TenancyFailure::Internal)?
        .ok_or(TenancyFailure::InvalidInput)?;
    if head.mappings.as_ref() != Some(&mappings) || mappings.validate().is_err() {
        return Err(TenancyFailure::InvalidInput);
    }
    let row=sqlx::query("SELECT revision,current_version_id FROM linex.plane_connections WHERE organization_id=$1 AND id=$2 AND removed_at IS NULL")
        .bind(org.as_uuid()).bind(mappings.plane_connection_id.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::InvalidInput)?;
    let plane_connection_revision = revision(&row, "revision")?;
    let plane_credential_version =
        CredentialVersionId::from_uuid(row.try_get("current_version_id").map_err(invalid)?)
            .map_err(invalid)?;
    let github=sqlx::query("SELECT c.revision,c.app_id,c.installation_id,r.latest_operation_id FROM linex.github_connections c JOIN linex.github_repositories r ON r.organization_id=c.organization_id AND r.connection_id=c.id WHERE c.organization_id=$1 AND c.id=$2 AND r.external_id=$3 AND c.state='active' AND r.invalidated_at IS NULL")
        .bind(org.as_uuid()).bind(mappings.github_connection_id.as_uuid()).bind(mappings.github_repository_id).fetch_optional(&mut **tx).await.map_err(db)?.ok_or(TenancyFailure::InvalidInput)?;
    let github_connection_revision = github.try_get::<i64, _>("revision").map_err(invalid)?;
    let github_repository_observation = github
        .try_get::<Option<uuid::Uuid>, _>("latest_operation_id")
        .map_err(invalid)?
        .map(ConnectionOperationId::from_uuid)
        .transpose()
        .map_err(invalid)?;
    let webhook_secret_version=sqlx::query_scalar::<_,Option<uuid::Uuid>>("SELECT current_version_id FROM linex.project_webhooks WHERE organization_id=$1 AND project_id=$2")
        .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.flatten().map(CredentialVersionId::from_uuid).transpose().map_err(invalid)?;
    let binding = SetupBinding {
        organization_id: org,
        project_id: project,
        project_revision: project_summary.revision,
        settings_id: head.id,
        plane_connection_id: mappings.plane_connection_id,
        plane_connection_revision,
        plane_credential_version,
        plane_scope: ResourceScope {
            organization_id: org,
            connection_id: mappings.plane_connection_id,
            namespace: ExternalId::new(format!(
                "{}/{}",
                mappings.plane_workspace, mappings.plane_project_id
            ))
            .map_err(invalid)?,
        },
        github_connection_id: mappings.github_connection_id,
        github_app_id: github.try_get("app_id").map_err(invalid)?,
        github_scope: ResourceScope {
            organization_id: org,
            connection_id: mappings.github_connection_id,
            namespace: ExternalId::new(
                github
                    .try_get::<i64, _>("installation_id")
                    .map_err(invalid)?
                    .to_string(),
            )
            .map_err(invalid)?,
        },
        github_connection_revision: Revision::new(github_connection_revision).map_err(invalid)?,
        github_repository_observation,
        github_repository_id: mappings.github_repository_id,
        webhook_secret_version,
    };
    Ok((binding, head))
}
pub(super) fn matches_binding(row: &PgRow, binding: &SetupBinding) -> Result<bool, TenancyFailure> {
    Ok(row.try_get::<i64, _>("project_revision").map_err(invalid)?
        == binding.project_revision.get()
        && row
            .try_get::<uuid::Uuid, _>("settings_id")
            .map_err(invalid)?
            == binding.settings_id.as_uuid()
        && row
            .try_get::<uuid::Uuid, _>("plane_connection_id")
            .map_err(invalid)?
            == binding.plane_connection_id.as_uuid()
        && row
            .try_get::<i64, _>("plane_connection_revision")
            .map_err(invalid)?
            == binding.plane_connection_revision.get()
        && row
            .try_get::<uuid::Uuid, _>("plane_credential_version")
            .map_err(invalid)?
            == binding.plane_credential_version.as_uuid()
        && row
            .try_get::<uuid::Uuid, _>("github_connection_id")
            .map_err(invalid)?
            == binding.github_connection_id.as_uuid()
        && row
            .try_get::<i64, _>("github_connection_revision")
            .map_err(invalid)?
            == binding.github_connection_revision.get()
        && row
            .try_get::<Option<uuid::Uuid>, _>("github_repository_observation")
            .map_err(invalid)?
            == binding
                .github_repository_observation
                .map(ConnectionOperationId::as_uuid)
        && row
            .try_get::<Option<uuid::Uuid>, _>("webhook_secret_version")
            .map_err(invalid)?
            == binding
                .webhook_secret_version
                .map(CredentialVersionId::as_uuid))
}
async fn cancel_revoked(
    tx: &mut Tx<'_>,
    a: &Access,
    project: ProjectId,
) -> Result<(), TenancyFailure> {
    let org = a.org().map_err(failure)?;
    let can_review = if a.admin() {
        true
    } else {
        sqlx::query_scalar::<_,bool>("SELECT role='owner' FROM linex.organization_memberships WHERE organization_id=$1 AND user_id=$2")
        .bind(org.as_uuid()).bind(a.actor().as_uuid()).fetch_optional(&mut **tx).await.map_err(db)?.unwrap_or(false)
    };
    if !can_review {
        return Ok(());
    }
    let rows=sqlx::query("SELECT s.id,s.actor_user_id,s.administrative_reason,u.lifecycle_state,m.role AS organization_role,a.role AS project_role FROM linex.project_setup_operations s LEFT JOIN linex.users u ON u.id=s.actor_user_id LEFT JOIN linex.organization_memberships m ON m.organization_id=s.organization_id AND m.user_id=s.actor_user_id LEFT JOIN linex.project_role_assignments a ON a.organization_id=s.organization_id AND a.project_id=s.project_id AND a.organization_membership_id=m.id WHERE s.organization_id=$1 AND s.project_id=$2 AND s.state IN ('pending','running') LIMIT 1")
        .bind(org.as_uuid()).bind(project.as_uuid()).fetch_all(&mut **tx).await.map_err(db)?;
    for row in rows {
        let active = row
            .try_get::<Option<&str>, _>("lifecycle_state")
            .map_err(invalid)?
            == Some("active");
        let role = match row
            .try_get::<Option<&str>, _>("project_role")
            .map_err(invalid)?
        {
            Some("operator") => Some(linex_domain::ProjectRole::Operator),
            Some("developer") => Some(linex_domain::ProjectRole::Developer),
            Some("viewer") => Some(linex_domain::ProjectRole::Viewer),
            None => None,
            _ => return Err(invalid(())),
        };
        let administrative = row
            .try_get::<Option<&str>, _>("administrative_reason")
            .map_err(invalid)?
            .is_some();
        let owner = row
            .try_get::<Option<&str>, _>("organization_role")
            .map_err(invalid)?
            == Some("owner");
        if policy::actor_may_continue(active, owner, role, administrative) {
            continue;
        }
        let id = ConnectionOperationId::from_uuid(row.try_get("id").map_err(invalid)?)
            .map_err(invalid)?;
        terminal(
            tx,
            a,
            project,
            id,
            SetupOperationState::Canceled,
            SetupFailureCode::Forbidden,
        )
        .await?;
    }
    Ok(())
}
async fn terminal(
    tx: &mut Tx<'_>,
    a: &Access,
    project: ProjectId,
    id: ConnectionOperationId,
    state: SetupOperationState,
    code: SetupFailureCode,
) -> Result<(), TenancyFailure> {
    let org = a.org().map_err(failure)?;
    sqlx::query("UPDATE linex.project_setup_operations SET state=$4,fence=fence+1,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp(),error_code=$5 WHERE organization_id=$1 AND project_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(id.as_uuid()).bind(state.as_str()).bind(code.as_str()).execute(&mut **tx).await.map_err(db)?;
    sqlx::query("UPDATE linex.project_setup_provider_leases SET lease_until=clock_timestamp() WHERE organization_id=$1 AND operation_id=$2")
        .bind(org.as_uuid()).bind(id.as_uuid()).execute(&mut **tx).await.map_err(db)?;
    audit(
        tx,
        a,
        project,
        "project.setup.complete",
        None,
        Some(json!({"operation_id":id,"state":state.as_str(),"result":code.as_str()})),
    )
    .await
    .map_err(failure)
}
pub(super) async fn invalidate_configuration(
    tx: &mut Tx<'_>,
    a: &Access,
    project: ProjectId,
) -> Result<(), TenancyFailure> {
    let org = a.org().map_err(failure)?;
    let rows=sqlx::query("SELECT * FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 AND state IN ('pending','running') LIMIT 1").bind(org.as_uuid()).bind(project.as_uuid()).fetch_all(&mut **tx).await.map_err(db)?;
    for row in rows {
        let record = operation(&row)?;
        if policy::configuration_invalidates(record.state) {
            terminal(
                tx,
                a,
                project,
                record.id,
                SetupOperationState::Canceled,
                SetupFailureCode::StaleConfiguration,
            )
            .await?;
        }
    }
    Ok(())
}

impl PostgresPersistence {
    async fn setup_start(
        &self,
        a: Access,
        project: ProjectId,
        c: StartProjectSetup,
    ) -> Result<SetupOperation, TenancyFailure> {
        let org = a.org().map_err(failure)?;
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        // Keep the explicit per-key lock as well as aggregate serialization.
        // Exact expiry replacement never depends on bounded backlog cleanup.
        let project_row = load(&mut tx, org, project).await.map_err(failure)?;
        sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock(pg_catalog.hashtextextended($1,0))")
            .bind(format!(
                "project-setup:{org}:{project}:{}:{:?}",
                a.actor(),
                c.idempotency.key_hash
            ))
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let fingerprint=Sha256::digest(json!({"organization":org,"project":project,"actor":a.actor(),"administrative":a.admin(),"reason":a.reason().map(AdministrativeReason::as_str),"revision":c.expected.get()}).to_string().as_bytes());
        sqlx::query("DELETE FROM linex.project_setup_idempotency WHERE organization_id=$1 AND project_id=$2 AND actor_user_id=$3 AND key_digest=$4 AND expires_at<=clock_timestamp()")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(a.actor().as_uuid()).bind(c.idempotency.key_hash.as_slice()).execute(&mut *tx).await.map_err(db)?;
        let replay=sqlx::query("SELECT fingerprint,operation_id FROM linex.project_setup_idempotency WHERE organization_id=$1 AND project_id=$2 AND actor_user_id=$3 AND key_digest=$4")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(a.actor().as_uuid()).bind(c.idempotency.key_hash.as_slice()).fetch_optional(&mut *tx).await.map_err(db)?;
        if let Some(replay) = replay {
            if replay
                .try_get::<Vec<u8>, _>("fingerprint")
                .map_err(invalid)?
                .as_slice()
                != fingerprint.as_slice()
            {
                return Err(TenancyFailure::IdempotencyKeyReused);
            }
            let id =
                ConnectionOperationId::from_uuid(replay.try_get("operation_id").map_err(invalid)?)
                    .map_err(invalid)?;
            let result = operation(&read_operation(&mut tx, org, project, id).await?)?;
            tx.commit().await.map_err(db)?;
            return Ok(result);
        }
        if summary(&project_row).map_err(failure)?.revision != c.expected {
            return Err(TenancyFailure::RevisionConflict);
        }
        let (binding, _) = current(&mut tx, org, project).await?;
        cancel_revoked(&mut tx, &a, project).await?;
        // Preserve an existing locator across secret replacements and retries.
        let inserted=sqlx::query("INSERT INTO linex.project_webhooks(project_id,organization_id,callback_locator,current_version_id,secret_number,updated_at) VALUES ($1,$2,$3,NULL,0,clock_timestamp()) ON CONFLICT(project_id) DO NOTHING")
            .bind(project.as_uuid()).bind(org.as_uuid()).bind(c.initial_locator.bytes().as_slice()).execute(&mut *tx).await.map_err(db)?.rows_affected();
        let locator:Vec<u8>=sqlx::query_scalar("SELECT callback_locator FROM linex.project_webhooks WHERE organization_id=$1 AND project_id=$2").bind(org.as_uuid()).bind(project.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
        if inserted == 1 {
            sqlx::query("INSERT INTO linex.project_webhook_routes(locator_hash,organization_id,project_id) VALUES ($1,$2,$3)")
            .bind(Sha256::digest(&locator).as_slice()).bind(org.as_uuid()).bind(project.as_uuid()).execute(&mut *tx).await.map_err(db)?;
        }
        if let Some(row)=sqlx::query("SELECT *,clock_timestamp() AS observed_now FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 AND state IN ('pending','running') LIMIT 1")
            .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)? {
            let prior=operation(&row)?;
            if !matches_binding(&row,&binding)? || policy::abandoned(prior.state,prior.created_at,optional_timestamp(&row,"lease_until")?,prior.retry_at,timestamp(&row,"observed_now")?) {
                terminal(&mut tx,&a,project,prior.id,SetupOperationState::Canceled,SetupFailureCode::StaleConfiguration).await?;
            }
        }
        let active=sqlx::query_scalar::<_,uuid::Uuid>("SELECT id FROM linex.project_setup_operations WHERE organization_id=$1 AND project_id=$2 AND state IN ('pending','running')")
            .bind(org.as_uuid()).bind(project.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
        let id = if let Some(id) = active {
            ConnectionOperationId::from_uuid(id).map_err(invalid)?
        } else {
            let id = ConnectionOperationId::generate();
            let number: i64 = sqlx::query_scalar("INSERT INTO linex.project_setup_operations(id,organization_id,project_id,actor_user_id,administrative_reason,project_revision,settings_id,plane_connection_id,plane_connection_revision,plane_credential_version,github_connection_id,github_connection_revision,github_repository_observation,webhook_secret_version,state,fence,attempts,created_at,number) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,'pending',0,0,clock_timestamp(),(SELECT COALESCE(max(number),0)+1 FROM linex.project_setup_operations WHERE organization_id=$2 AND project_id=$3)) RETURNING number")
                .bind(id.as_uuid()).bind(org.as_uuid()).bind(project.as_uuid()).bind(a.actor().as_uuid()).bind(a.reason().map(AdministrativeReason::as_str)).bind(binding.project_revision.get()).bind(binding.settings_id.as_uuid()).bind(binding.plane_connection_id.as_uuid()).bind(binding.plane_connection_revision.get()).bind(binding.plane_credential_version.as_uuid()).bind(binding.github_connection_id.as_uuid()).bind(binding.github_connection_revision.get()).bind(binding.github_repository_observation.map(ConnectionOperationId::as_uuid)).bind(binding.webhook_secret_version.map(CredentialVersionId::as_uuid)).fetch_one(&mut *tx).await.map_err(db)?;
            let updated = sqlx::query("UPDATE linex.projects SET latest_setup_number=$3 WHERE organization_id=$1 AND id=$2")
                .bind(org.as_uuid()).bind(project.as_uuid()).bind(number).execute(&mut *tx).await.map_err(db)?.rows_affected();
            if updated != 1 {
                return Err(TenancyFailure::Forbidden);
            }
            record_task_git_binding(&mut tx, &binding, number).await?;
            audit(
                &mut tx,
                &a,
                project,
                "project.setup.start",
                None,
                Some(json!({"operation_id":id})),
            )
            .await
            .map_err(failure)?;
            id
        };
        sqlx::query("INSERT INTO linex.project_setup_idempotency(organization_id,project_id,actor_user_id,key_digest,fingerprint,operation_id,expires_at) VALUES ($1,$2,$3,$4,$5,$6,clock_timestamp()+interval '24 hours')")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(a.actor().as_uuid()).bind(c.idempotency.key_hash.as_slice()).bind(fingerprint.as_slice()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(db)?;
        let result = operation(&read_operation(&mut tx, org, project, id).await?)?;
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
    async fn setup_operation(
        &self,
        a: Access,
        project: ProjectId,
        id: ConnectionOperationId,
    ) -> Result<SetupOperation, TenancyFailure> {
        let org = a.org().map_err(failure)?;
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        load(&mut tx, org, project).await.map_err(failure)?;
        let result = operation(&read_operation(&mut tx, org, project, id).await?)?;
        tx.commit().await.map_err(db)?;
        Ok(result)
    }
    pub(super) async fn setup_claim(
        &self,
        authority: SetupAuthority,
        id: ConnectionOperationId,
    ) -> Result<Option<SetupLease>, TenancyFailure> {
        let org = authority.organization_id()?;
        let project = authority.project_id()?;
        let a = access(authority);
        let mut tx = begin(self, &a, Some(project), false)
            .await
            .map_err(failure)?;
        load(&mut tx, org, project).await.map_err(failure)?;
        let row = read_operation(&mut tx, org, project, id).await?;
        let record = operation(&row)?;
        let now = timestamp(&row, "observed_now")?;
        let attempts =
            u16::try_from(row.try_get::<i16, _>("attempts").map_err(invalid)?).map_err(invalid)?;
        let facts = SetupClaimFacts {
            state: record.state,
            attempts,
            lease_until: optional_timestamp(&row, "lease_until")?,
            retry_at: record.retry_at,
            actor_matches: row
                .try_get::<uuid::Uuid, _>("actor_user_id")
                .map_err(invalid)?
                == a.actor().as_uuid()
                && row
                    .try_get::<Option<&str>, _>("administrative_reason")
                    .map_err(invalid)?
                    == a.reason().map(AdministrativeReason::as_str),
            binding_current: true,
        };
        if policy::decide_claim(facts, now) == SetupClaimDecision::Wait {
            tx.commit().await.map_err(db)?;
            return Ok(None);
        }
        let current = current(&mut tx, org, project).await;
        let current_matches = match &current {
            Ok((binding, _)) => matches_binding(&row, binding)?,
            Err(
                TenancyFailure::InvalidInput
                | TenancyFailure::NotFound
                | TenancyFailure::OrganizationSuspended,
            ) => false,
            Err(error) => return Err(*error),
        };
        match policy::decide_claim(
            SetupClaimFacts {
                binding_current: current_matches,
                ..facts
            },
            now,
        ) {
            SetupClaimDecision::Claim => {}
            decision => {
                if decision != SetupClaimDecision::Wait {
                    let (state, code) = if decision == SetupClaimDecision::CancelStale {
                        (
                            SetupOperationState::Canceled,
                            SetupFailureCode::StaleConfiguration,
                        )
                    } else {
                        (SetupOperationState::Failed, SetupFailureCode::Unavailable)
                    };
                    terminal(&mut tx, &a, project, id, state, code).await?;
                }
                tx.commit().await.map_err(db)?;
                return Ok(None);
            }
        }
        let (binding, head) = current?;
        let provider_generation=sqlx::query_scalar::<_,i64>("INSERT INTO linex.project_setup_provider_leases(organization_id,plane_connection_id,plane_namespace,operation_id,generation,lease_until) VALUES ($1,$2,$3,$4,1,clock_timestamp()+interval '90 seconds') ON CONFLICT(organization_id,plane_connection_id,plane_namespace) DO UPDATE SET operation_id=EXCLUDED.operation_id,generation=project_setup_provider_leases.generation+1,lease_until=EXCLUDED.lease_until WHERE project_setup_provider_leases.lease_until<=clock_timestamp() RETURNING generation")
            .bind(org.as_uuid()).bind(binding.plane_connection_id.as_uuid()).bind(binding.plane_scope.namespace.as_str()).bind(id.as_uuid()).fetch_optional(&mut *tx).await.map_err(db)?;
        let Some(provider_generation) = provider_generation else {
            tx.commit().await.map_err(db)?;
            return Ok(None);
        };
        let fence:i64=sqlx::query_scalar("UPDATE linex.project_setup_operations SET state='running',fence=fence+1,provider_generation=$4,attempts=attempts+1,lease_until=clock_timestamp()+interval '90 seconds',retry_at=NULL,error_code=NULL WHERE organization_id=$1 AND project_id=$2 AND id=$3 RETURNING fence")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(id.as_uuid()).bind(provider_generation).fetch_one(&mut *tx).await.map_err(db)?;
        let lease = SetupLease {
            operation_id: id,
            fence,
            provider_generation,
            attempt: attempts + 1,
            binding,
            trigger_label: head.effective.trigger_label,
            in_progress_state: head.effective.in_progress_state,
            done_state: head.effective.done_state,
            target_branch: head.effective.target_branch,
            workflow_edits: head.effective.workflow_files == linex_domain::WorkflowPolicy::Allow,
        };
        tx.commit().await.map_err(db)?;
        Ok(Some(lease))
    }
}
async fn record_task_git_binding(
    tx: &mut Tx<'_>,
    binding: &SetupBinding,
    number: i64,
) -> Result<(), TenancyFailure> {
    let org = binding.organization_id.as_uuid();
    let project = binding.project_id.as_uuid();
    sqlx::query(
        "DELETE FROM linex.project_task_git_bindings WHERE organization_id=$1 AND project_id=$2",
    )
    .bind(org)
    .bind(project)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "INSERT INTO linex.project_task_git_bindings
         (organization_id,project_id,setup_number,github_connection_id,github_repository_id,
          github_connection_revision,github_repository_observation,invalidated)
         VALUES ($1,$2,$3,$4,$5,$6,$7,false)",
    )
    .bind(org)
    .bind(project)
    .bind(number)
    .bind(binding.github_connection_id.as_uuid())
    .bind(binding.github_repository_id)
    .bind(binding.github_connection_revision.get())
    .bind(
        binding
            .github_repository_observation
            .map(ConnectionOperationId::as_uuid),
    )
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

impl ProjectSetupRepository for PostgresPersistence {
    fn overview(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
    ) -> BoxFuture<
        '_,
        Result<linex_application::project_setup::service::SetupOverview, TenancyFailure>,
    > {
        Box::pin(async move {
            let project = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.setup_overview(Access::Configure(grant), project).await
        })
    }
    fn start(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        command: StartProjectSetup,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>> {
        Box::pin(async move {
            let project = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.setup_start(Access::Configure(grant), project, command)
                .await
        })
    }
    fn operation(
        &self,
        grant: AuthorizationGrant<ConfigureProjectSettings>,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>> {
        Box::pin(async move {
            let project = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            self.setup_operation(Access::Configure(grant), project, id)
                .await
        })
    }
}
impl PlatformProjectSetupRepository for PostgresPersistence {
    fn overview_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
    ) -> BoxFuture<
        '_,
        Result<linex_application::project_setup::service::SetupOverview, TenancyFailure>,
    > {
        Box::pin(self.setup_overview(Access::Admin(context, reason), project))
    }
    fn start_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        command: StartProjectSetup,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>> {
        Box::pin(self.setup_start(Access::Admin(context, reason), project, command))
    }
    fn operation_as_admin(
        &self,
        context: PlatformAdminContext,
        reason: AdministrativeReason,
        project: ProjectId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<SetupOperation, TenancyFailure>> {
        Box::pin(self.setup_operation(Access::Admin(context, reason), project, id))
    }
}
