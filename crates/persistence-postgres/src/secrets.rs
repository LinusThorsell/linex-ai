//! Registry persistence under the same organization lock as project and actor changes.
mod execution;
mod oci;
use linex_application::{
    BoxFuture, Capability, IdempotencyInput, IdempotencyOperation, Page, TenancyFailure as Failure,
    ViewSecretMetadata, capability_policy,
    connections::ConnectionAuthority,
    role_satisfies,
    secrets::{
        CreateGrant, CreateSecret, EncryptedSecretValue, GrantMetadata, ProjectSecretReader,
        SecretChange, SecretMetadata, SecretRepository, VersionMetadata, normalize_name,
    },
};
use linex_domain::{
    DomainEventId, OrganizationId, ProjectId, Revision, SecretGrantId, SecretId, SecretVersionId,
    UtcTimestamp,
    project_settings::EnvironmentStage,
    secrets::{GrantScope, SecretKind},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    PostgresPersistence,
    authorization::{organization_role, project_role},
    connections::{begin_authorized, context_error},
    context::begin_active_tenant,
    key_lifecycle::admit_credential_write,
    tenancy::{append_audit, delete_expired_organization_idempotency, lock_idempotency},
};

type Tx<'a> = Transaction<'a, Postgres>;

fn db(_: sqlx::Error) -> Failure {
    Failure::Unavailable
}

fn invalid<T>(_: T) -> Failure {
    Failure::Internal
}

fn timestamp(row: &PgRow, field: &str) -> Result<UtcTimestamp, Failure> {
    UtcTimestamp::from_offset_datetime(row.try_get(field).map_err(invalid)?).map_err(invalid)
}

fn optional_timestamp(row: &PgRow, field: &str) -> Result<Option<UtcTimestamp>, Failure> {
    row.try_get::<Option<OffsetDateTime>, _>(field)
        .map_err(invalid)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(invalid)
}

fn metadata(row: &PgRow) -> Result<SecretMetadata, Failure> {
    Ok(SecretMetadata {
        id: SecretId::from_uuid(row.try_get("id").map_err(invalid)?).map_err(invalid)?,
        kind: kind(row)?,
        display_name: row.try_get("display_name").map_err(invalid)?,
        revision: row.try_get("revision").map_err(invalid)?,
        current_version_id: row
            .try_get::<Option<Uuid>, _>("current_version_id")
            .map_err(invalid)?
            .map(SecretVersionId::from_uuid)
            .transpose()
            .map_err(invalid)?,
        created_at: timestamp(row, "created_at")?,
        removed_at: optional_timestamp(row, "removed_at")?,
    })
}

fn kind(row: &PgRow) -> Result<SecretKind, Failure> {
    SecretKind::from_storage(row.try_get("kind").map_err(invalid)?).ok_or(Failure::Internal)
}

pub(crate) const fn stage_name(stage: EnvironmentStage) -> &'static str {
    match stage {
        EnvironmentStage::Bootstrap => "bootstrap",
        EnvironmentStage::Codex => "codex",
        EnvironmentStage::AppStart => "app_start",
        EnvironmentStage::Validation => "validation",
        EnvironmentStage::AppStop => "app_stop",
    }
}

fn stage_from_storage(s: &str) -> Result<EnvironmentStage, Failure> {
    match s {
        "bootstrap" => Ok(EnvironmentStage::Bootstrap),
        "codex" => Ok(EnvironmentStage::Codex),
        "app_start" => Ok(EnvironmentStage::AppStart),
        "validation" => Ok(EnvironmentStage::Validation),
        "app_stop" => Ok(EnvironmentStage::AppStop),
        _ => Err(Failure::Internal),
    }
}

pub(crate) fn scope(row: &PgRow) -> Result<GrantScope, Failure> {
    match kind(row)? {
        SecretKind::OciRegistry => Ok(GrantScope::OciRegistry {
            hostname: row.try_get("registry_hostname").map_err(invalid)?,
            namespace_prefix: row.try_get("namespace_prefix").map_err(invalid)?,
        }),
        SecretKind::AgentEnvironment => Ok(GrantScope::AgentEnvironment {
            stages: row
                .try_get::<Vec<String>, _>("environment_stages")
                .map_err(invalid)?
                .iter()
                .map(|stage| stage_from_storage(stage))
                .collect::<Result<_, _>>()?,
        }),
    }
}

fn grant_metadata(row: &PgRow) -> Result<GrantMetadata, Failure> {
    Ok(GrantMetadata {
        id: SecretGrantId::from_uuid(row.try_get("grant_id").map_err(invalid)?).map_err(invalid)?,
        secret: metadata(row)?,
        scope: scope(row)?,
        created_at: timestamp(row, "grant_created_at")?,
        revoked_at: optional_timestamp(row, "revoked_at")?,
    })
}

fn page<T>(
    rows: Vec<PgRow>,
    limit: u16,
    decode: fn(&PgRow) -> Result<T, Failure>,
) -> Result<Page<T>, Failure> {
    let count = usize::from(limit);
    Ok(Page {
        has_more: rows.len() > count,
        items: rows
            .into_iter()
            .take(count)
            .map(|row| decode(&row))
            .collect::<Result<_, _>>()?,
    })
}

fn query_limit(limit: u16) -> Result<i32, Failure> {
    if (1..=100).contains(&limit) {
        Ok(i32::from(limit) + 1)
    } else {
        Err(Failure::InvalidInput)
    }
}

async fn get(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    id: SecretId,
) -> Result<SecretMetadata, Failure> {
    let row = sqlx::query(
        "SELECT id,kind,display_name,revision,current_version_id,created_at,removed_at
        FROM linex.organization_secrets WHERE organization_id=$1 AND id=$2",
    )
    .bind(org.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(Failure::NotFound)?;
    metadata(&row)
}

async fn lock_project(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    id: ProjectId,
) -> Result<(i64, i64), Failure> {
    sqlx::query_as(
        "SELECT revision,grant_generation FROM linex.projects
        WHERE organization_id=$1 AND id=$2 AND ordinary_access FOR UPDATE",
    )
    .bind(org.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?
    .ok_or(Failure::NotFound)
}

async fn audit(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    action: &'static str,
    after: Value,
) -> Result<(), Failure> {
    let (scope, reason) = match authority {
        ConnectionAuthority::Owner(_) => ("organization", None),
        ConnectionAuthority::Administrator { reason, .. } => {
            ("platform_organization", Some(reason))
        }
    };
    let org = authority.organization_id()?;
    append_audit(
        tx,
        authority.actor(),
        scope,
        Some(org),
        action,
        "organization",
        Some(org.as_uuid()),
        None,
        Some(after),
        reason,
        authority.correlation_id(),
    )
    .await
}

async fn replay<T: DeserializeOwned>(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    op: IdempotencyOperation,
    input: IdempotencyInput,
) -> Result<Option<T>, Failure> {
    let org = authority.organization_id()?;
    lock_idempotency(tx, &input.key_hash).await?;
    delete_expired_organization_idempotency(tx, org, authority.actor(), op, &input.key_hash)
        .await?;
    let result: Option<(bool, String)> = sqlx::query_as(
        "SELECT request_fingerprint=$5,response_body::text FROM linex.organization_idempotency_records
         WHERE organization_id=$1 AND actor_user_id=$2 AND operation=$3 AND key_hash=$4")
        .bind(org.as_uuid()).bind(authority.actor().as_uuid()).bind(op.as_str())
        .bind(input.key_hash.as_slice()).bind(input.request_fingerprint.as_slice())
        .fetch_optional(&mut **tx).await.map_err(db)?;
    match result {
        Some((true, body)) => Ok(Some(serde_json::from_str(&body).map_err(invalid)?)),
        Some((false, _)) => Err(Failure::IdempotencyKeyReused),
        None => Ok(None),
    }
}

async fn remember(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    op: IdempotencyOperation,
    input: IdempotencyInput,
    response: &impl serde::Serialize,
) -> Result<(), Failure> {
    sqlx::query("INSERT INTO linex.organization_idempotency_records
        (id,organization_id,actor_user_id,operation,key_hash,request_fingerprint,
         response_status,response_body,created_at,expires_at)
        VALUES ($1,$2,$3,$4,$5,$6,201,$7::jsonb,transaction_timestamp(),transaction_timestamp()+interval '24 hours')")
        .bind(DomainEventId::generate().as_uuid()).bind(authority.organization_id()?.as_uuid())
        .bind(authority.actor().as_uuid()).bind(op.as_str()).bind(input.key_hash.as_slice())
        .bind(input.request_fingerprint.as_slice()).bind(serde_json::to_string(response).map_err(invalid)?)
        .execute(&mut **tx).await.map_err(db)?;
    Ok(())
}

async fn append_version(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    value: &EncryptedSecretValue,
) -> Result<(), Failure> {
    let (org, secret, version, kind) = value.identity();
    if org != authority.organization_id()? {
        return Err(Failure::NotFound);
    }
    let envelope = value.envelope();
    admit_credential_write(tx, &envelope.key_version).await?;
    sqlx::query(
        "INSERT INTO linex.secret_value_versions
        (organization_id,secret_id,id,kind,number,author_user_id,created_at)
        VALUES ($1,$2,$3,$4,(SELECT COALESCE(max(number),0)+1 FROM linex.secret_value_versions
            WHERE organization_id=$1 AND secret_id=$2),$5,clock_timestamp())",
    )
    .bind(org.as_uuid())
    .bind(secret.as_uuid())
    .bind(version.as_uuid())
    .bind(kind.as_str())
    .bind(authority.actor().as_uuid())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query(
        "INSERT INTO linex.secret_value_envelopes
        (organization_id,secret_id,version_id,kind,algorithm,key_version,nonce,ciphertext)
        VALUES ($1,$2,$3,$4,$5,$6,$7,$8)",
    )
    .bind(org.as_uuid())
    .bind(secret.as_uuid())
    .bind(version.as_uuid())
    .bind(kind.as_str())
    .bind(&envelope.algorithm)
    .bind(&envelope.key_version)
    .bind(&envelope.nonce)
    .bind(&envelope.ciphertext)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

impl SecretRepository for PostgresPersistence {
    fn list_secrets(
        &self,
        authority: ConnectionAuthority,
        after: Option<SecretId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<SecretMetadata>, Failure>> {
        Box::pin(async move {
            let bound = query_limit(limit)?;
            let mut tx = begin_authorized(self, &authority).await?;
            let rows = sqlx::query("SELECT id,kind,display_name,revision,current_version_id,created_at,removed_at
                FROM linex.organization_secrets WHERE organization_id=$1 AND ($2::uuid IS NULL OR id>$2)
                ORDER BY id LIMIT $3")
                .bind(authority.organization_id()?.as_uuid()).bind(after.map(SecretId::as_uuid))
                .bind(bound).fetch_all(&mut *tx).await.map_err(db)?;
            if authority.audit_reason().is_some() {
                audit(&mut tx, &authority, "secret.admin_read", json!({})).await?;
            }
            tx.commit().await.map_err(db)?;
            page(rows, limit, metadata)
        })
    }

    fn list_secret_versions(
        &self,
        authority: ConnectionAuthority,
        secret: SecretId,
        after: Option<Revision>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<VersionMetadata>, Failure>> {
        Box::pin(async move {
            let bound = query_limit(limit)?;
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            get(&mut tx, org, secret).await?;
            let rows = sqlx::query(
                "SELECT id,number,created_at,revoked_at FROM linex.secret_value_versions
                WHERE organization_id=$1 AND secret_id=$2 AND ($3::bigint IS NULL OR number<$3)
                ORDER BY number DESC LIMIT $4",
            )
            .bind(org.as_uuid())
            .bind(secret.as_uuid())
            .bind(after.map(Revision::get))
            .bind(bound)
            .fetch_all(&mut *tx)
            .await
            .map_err(db)?;
            if authority.audit_reason().is_some() {
                audit(
                    &mut tx,
                    &authority,
                    "secret.versions_admin_read",
                    json!({"secret_id":secret}),
                )
                .await?;
            }
            tx.commit().await.map_err(db)?;
            page(rows, limit, |row| {
                Ok(VersionMetadata {
                    id: SecretVersionId::from_uuid(row.try_get("id").map_err(invalid)?)
                        .map_err(invalid)?,
                    number: row.try_get("number").map_err(invalid)?,
                    created_at: timestamp(row, "created_at")?,
                    revoked_at: optional_timestamp(row, "revoked_at")?,
                })
            })
        })
    }

    fn create_secret(
        &self,
        authority: ConnectionAuthority,
        command: CreateSecret,
    ) -> BoxFuture<'_, Result<SecretMetadata, Failure>> {
        Box::pin(async move {
            let name = normalize_name(&command.display_name)?;
            let (org, secret, version, kind) = command.value.identity();
            if authority.organization_id()? != org {
                return Err(Failure::NotFound);
            }
            let mut tx = begin_authorized(self, &authority).await?;
            let op = IdempotencyOperation::SecretCreate;
            if let Some(result) = replay(&mut tx, &authority, op, command.idempotency).await? {
                if authority.audit_reason().is_some() {
                    audit(&mut tx, &authority, "secret.create_replay", json!({})).await?;
                }
                tx.commit().await.map_err(db)?;
                return Ok(result);
            }
            sqlx::query(
                "INSERT INTO linex.organization_secrets
                (organization_id,id,kind,display_name,revision,created_at)
                VALUES ($1,$2,$3,$4,1,clock_timestamp())",
            )
            .bind(org.as_uuid())
            .bind(secret.as_uuid())
            .bind(kind.as_str())
            .bind(name)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            append_version(&mut tx, &authority, &command.value).await?;
            sqlx::query("UPDATE linex.organization_secrets SET current_version_id=$3 WHERE organization_id=$1 AND id=$2")
                .bind(org.as_uuid()).bind(secret.as_uuid()).bind(version.as_uuid()).execute(&mut *tx).await.map_err(db)?;
            let result = get(&mut tx, org, secret).await?;
            audit(
                &mut tx,
                &authority,
                "secret.create",
                json!({"secret_id":secret,"version_id":version,"kind":kind}),
            )
            .await?;
            remember(&mut tx, &authority, op, command.idempotency, &result).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn change_secret(
        &self,
        authority: ConnectionAuthority,
        secret: SecretId,
        expected: Revision,
        change: SecretChange,
    ) -> BoxFuture<'_, Result<SecretMetadata, Failure>> {
        Box::pin(async move {
            let org = authority.organization_id()?;
            let mut tx = begin_authorized(self, &authority).await?;
            let current = get(&mut tx, org, secret).await?;
            if current.removed_at.is_some() {
                return Err(Failure::NotFound);
            }
            if current.revision != expected.get() {
                return Err(Failure::RevisionConflict);
            }
            let (action, current_version, affected_version, remove) = match change {
                SecretChange::Replace(value) => {
                    let (value_org, value_id, version, kind) = value.identity();
                    if (value_org, value_id, kind) != (org, secret, current.kind) {
                        return Err(Failure::InvalidInput);
                    }
                    append_version(&mut tx, &authority, &value).await?;
                    ("secret.value_replace", Some(version), Some(version), false)
                }
                SecretChange::RevokeVersion(version) => {
                    let changed = sqlx::query(
                        "UPDATE linex.secret_value_versions SET revoked_at=clock_timestamp()
                        WHERE organization_id=$1 AND secret_id=$2 AND id=$3 AND revoked_at IS NULL",
                    )
                    .bind(org.as_uuid())
                    .bind(secret.as_uuid())
                    .bind(version.as_uuid())
                    .execute(&mut *tx)
                    .await
                    .map_err(db)?
                    .rows_affected();
                    if changed != 1 {
                        return Err(Failure::NotFound);
                    }
                    (
                        "secret.version_revoke",
                        current.current_version_id.filter(|id| *id != version),
                        Some(version),
                        false,
                    )
                }
                SecretChange::Remove => ("secret.remove", None, None, true),
            };
            let changed = sqlx::query("UPDATE linex.organization_secrets SET revision=revision+1,current_version_id=$4,
                removed_at=CASE WHEN $5 THEN clock_timestamp() ELSE NULL END WHERE organization_id=$1 AND id=$2 AND revision=$3")
                .bind(org.as_uuid()).bind(secret.as_uuid()).bind(expected.get())
                .bind(current_version.map(SecretVersionId::as_uuid)).bind(remove)
                .execute(&mut *tx).await.map_err(db)?.rows_affected();
            if changed != 1 {
                return Err(Failure::RevisionConflict);
            }
            let result = get(&mut tx, org, secret).await?;
            audit(&mut tx, &authority, action, json!({"secret_id":secret,"version_id":affected_version,"revision":result.revision})).await?;
            if action != "secret.value_replace" {
                crate::workflow::codex_queue::enqueue(&mut tx, org)
                    .await
                    .map_err(db)?;
            }
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn list_project_grants(
        &self,
        reader: ProjectSecretReader,
        after: Option<SecretGrantId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<GrantMetadata>, Failure>> {
        Box::pin(async move {
            let bound = query_limit(limit)?;
            let (mut tx, org, project, admin) = match reader {
                ProjectSecretReader::Project(grant) => {
                    if grant.platform_context().is_some() {
                        return Err(Failure::Forbidden);
                    }
                    let project = grant.scope().project_id().ok_or(Failure::NotFound)?;
                    let org = grant.scope().organization_id();
                    let mut tx = begin_active_tenant(&self.pool, grant.tenant_context())
                        .await
                        .map_err(context_error)?;
                    require_project_metadata(&mut tx, org, project, grant.actor_user_id()).await?;
                    (tx, org, project, None)
                }
                ProjectSecretReader::Administrator(authority, project) => {
                    if authority.audit_reason().is_none() {
                        return Err(Failure::Forbidden);
                    }
                    let org = authority.organization_id()?;
                    let mut tx = begin_authorized(self, &authority).await?;
                    lock_project(&mut tx, org, project).await?;
                    (tx, org, project, Some(authority))
                }
            };
            sqlx::query("SELECT pg_catalog.set_config('linex.project_configuration_id',$1,true)")
                .bind(project.to_string())
                .execute(&mut *tx)
                .await
                .map_err(db)?;
            let rows = sqlx::query("SELECT s.id,s.kind,s.display_name,s.revision,s.current_version_id,s.created_at,s.removed_at,
                g.id AS grant_id,g.created_at AS grant_created_at,g.revoked_at,g.registry_hostname,g.namespace_prefix,g.environment_stages
                FROM linex.project_secret_grants g JOIN linex.projects p
                    ON (p.organization_id,p.id,p.grant_generation)=(g.organization_id,g.project_id,g.grant_generation)
                JOIN linex.organization_secrets s ON (s.organization_id,s.id)=(g.organization_id,g.secret_id)
                WHERE g.organization_id=$1 AND g.project_id=$2 AND ($3::uuid IS NULL OR g.id>$3)
                    AND g.revoked_at IS NULL AND s.removed_at IS NULL ORDER BY g.id LIMIT $4")
                .bind(org.as_uuid()).bind(project.as_uuid()).bind(after.map(SecretGrantId::as_uuid))
                .bind(bound).fetch_all(&mut *tx).await.map_err(db)?;
            if let Some(authority) = admin {
                audit(
                    &mut tx,
                    &authority,
                    "secret.grants_admin_read",
                    json!({"project_id":project}),
                )
                .await?;
            }
            tx.commit().await.map_err(db)?;
            page(rows, limit, grant_metadata)
        })
    }

    fn create_grant(
        &self,
        authority: ConnectionAuthority,
        command: CreateGrant,
    ) -> BoxFuture<'_, Result<GrantMetadata, Failure>> {
        Box::pin(async move {
            let scope = command
                .scope
                .normalize()
                .map_err(|_| Failure::InvalidInput)?;
            let org = authority.organization_id()?;
            let mut tx = begin_authorized(self, &authority).await?;
            let (_, generation) = lock_project(&mut tx, org, command.project).await?;
            let op = IdempotencyOperation::SecretGrantCreate;
            if let Some(result) = replay(&mut tx, &authority, op, command.idempotency).await? {
                if authority.audit_reason().is_some() {
                    audit(
                        &mut tx,
                        &authority,
                        "secret.grant_create_replay",
                        json!({"project_id":command.project}),
                    )
                    .await?;
                }
                tx.commit().await.map_err(db)?;
                return Ok(result);
            }
            let secret = get(&mut tx, org, command.secret).await?;
            if secret.removed_at.is_some() || secret.current_version_id.is_none() {
                return Err(Failure::NotFound);
            }
            if secret.kind != scope.kind() {
                return Err(Failure::InvalidInput);
            }
            let (hostname, prefix, stages) = match &scope {
                GrantScope::OciRegistry {
                    hostname,
                    namespace_prefix,
                } => (Some(hostname), Some(namespace_prefix), vec![]),
                GrantScope::AgentEnvironment { stages } => {
                    (None, None, stages.iter().copied().map(stage_name).collect())
                }
            };
            let id = SecretGrantId::generate();
            let at = sqlx::query_scalar("INSERT INTO linex.project_secret_grants
                (organization_id,project_id,id,secret_id,kind,grant_generation,registry_hostname,namespace_prefix,environment_stages,author_user_id,created_at)
                VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,clock_timestamp()) RETURNING created_at")
                .bind(org.as_uuid()).bind(command.project.as_uuid()).bind(id.as_uuid()).bind(command.secret.as_uuid())
                .bind(secret.kind.as_str()).bind(generation).bind(hostname).bind(prefix).bind(stages).bind(authority.actor().as_uuid())
                .fetch_one(&mut *tx).await.map_err(db)?;
            let result = GrantMetadata {
                id,
                secret,
                scope,
                created_at: UtcTimestamp::from_offset_datetime(at).map_err(invalid)?,
                revoked_at: None,
            };
            audit(&mut tx, &authority, "secret.grant_create", json!({"project_id":command.project,"grant_id":id,"secret_id":command.secret,"scope":result.scope})).await?;
            remember(&mut tx, &authority, op, command.idempotency, &result).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn revoke_grant(
        &self,
        authority: ConnectionAuthority,
        project: ProjectId,
        grant: SecretGrantId,
        expected_project_revision: Revision,
    ) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let org = authority.organization_id()?;
            let mut tx = begin_authorized(self, &authority).await?;
            let (revision, generation) = lock_project(&mut tx, org, project).await?;
            if revision != expected_project_revision.get() {
                return Err(Failure::RevisionConflict);
            }
            let changed = sqlx::query("UPDATE linex.project_secret_grants SET revoked_at=clock_timestamp()
                WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND grant_generation=$4 AND revoked_at IS NULL")
                .bind(org.as_uuid()).bind(project.as_uuid()).bind(grant.as_uuid()).bind(generation)
                .execute(&mut *tx).await.map_err(db)?.rows_affected();
            if changed != 1 {
                return Err(Failure::NotFound);
            }
            sqlx::query(
                "UPDATE linex.projects SET revision=revision+1,updated_at=clock_timestamp()
                WHERE organization_id=$1 AND id=$2 AND revision=$3",
            )
            .bind(org.as_uuid())
            .bind(project.as_uuid())
            .bind(revision)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            audit(
                &mut tx,
                &authority,
                "secret.grant_revoke",
                json!({"project_id":project,"grant_id":grant}),
            )
            .await?;
            crate::workflow::codex_queue::enqueue(&mut tx, org)
                .await
                .map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }
}

async fn require_project_metadata(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    actor: linex_domain::UserId,
) -> Result<(), Failure> {
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state='active' FROM linex.organizations WHERE id=$1 FOR SHARE",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if active != Some(true) {
        return Err(Failure::NotFound);
    }
    let (membership, assignment) = sqlx::query_as::<_, (String, Option<String>)>("SELECT m.role, a.role
        FROM linex.projects p JOIN linex.organization_memberships m ON m.organization_id=p.organization_id
        LEFT JOIN linex.project_role_assignments a
            ON (a.organization_id,a.project_id,a.organization_membership_id)=(p.organization_id,p.id,m.id)
        WHERE p.organization_id=$1 AND p.id=$2 AND p.ordinary_access AND m.user_id=$3")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(actor.as_uuid())
        .fetch_optional(&mut **tx).await.map_err(db)?.ok_or(Failure::NotFound)?;
    let tier = capability_policy(ViewSecretMetadata::CODE).minimum_tier;
    let assignment = assignment.as_deref().map(project_role).transpose()?;
    if organization_role(&membership)?.is_owner()
        || assignment.is_some_and(|role| role_satisfies(role, tier))
    {
        Ok(())
    } else {
        Err(Failure::NotFound)
    }
}

/// Resolve exact settings references while the caller owns the organization and project locks.
pub(crate) async fn save_settings_references(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    settings: linex_domain::SettingsRevisionId,
    generation: i64,
    number: i64,
    references: &[linex_domain::project_settings::SecretReference],
) -> Result<(), Failure> {
    #[cfg(test)]
    if !schema_present(tx).await? {
        return Ok(());
    }
    let count = i16::try_from(references.len()).map_err(invalid)?;
    sqlx::query(
        "INSERT INTO linex.settings_secret_context
        (organization_id,project_id,settings_id,grant_generation,settings_number,reference_count)
        VALUES ($1,$2,$3,$4,$5,$6)",
    )
    .bind(org.as_uuid())
    .bind(project.as_uuid())
    .bind(settings.as_uuid())
    .bind(generation)
    .bind(number)
    .bind(count)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    for (index, reference) in references.iter().enumerate() {
        let row = sqlx::query("SELECT g.secret_id,g.kind,g.registry_hostname,g.namespace_prefix,g.environment_stages
            FROM linex.project_secret_grants g
            JOIN linex.organization_secrets s ON (s.organization_id,s.id,s.kind)=(g.organization_id,g.secret_id,g.kind)
            JOIN linex.secret_value_versions v ON (v.organization_id,v.secret_id,v.kind)=(g.organization_id,g.secret_id,g.kind)
            WHERE g.organization_id=$1 AND g.project_id=$2 AND g.grant_generation=$3 AND g.id=$4 AND v.id=$5
                AND g.revoked_at IS NULL AND s.removed_at IS NULL AND v.revoked_at IS NULL")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(generation)
            .bind(reference.grant_id.as_uuid()).bind(reference.version_id.as_uuid())
            .fetch_optional(&mut **tx).await.map_err(db)?.ok_or(Failure::InvalidInput)?;
        if !scope(&row)?.permits_reference(reference) {
            return Err(Failure::InvalidInput);
        }
        let secret: Uuid = row.try_get("secret_id").map_err(invalid)?;
        let stages: Vec<_> = reference.stages.iter().copied().map(stage_name).collect();
        sqlx::query("INSERT INTO linex.settings_secret_references
            (organization_id,project_id,settings_id,binding_number,grant_id,secret_id,version_id,environment_name,stages)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)")
            .bind(org.as_uuid()).bind(project.as_uuid()).bind(settings.as_uuid())
            .bind(i16::try_from(index+1).map_err(invalid)?).bind(reference.grant_id.as_uuid()).bind(secret)
            .bind(reference.version_id.as_uuid()).bind(&reference.environment_name).bind(stages)
            .execute(&mut **tx).await.map_err(db)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) async fn schema_present(tx: &mut Tx<'_>) -> Result<bool, Failure> {
    sqlx::query_scalar("SELECT pg_catalog.to_regclass('linex.settings_secret_context') IS NOT NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}

pub(crate) async fn settings_ready(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    project: ProjectId,
    settings: linex_domain::SettingsRevisionId,
) -> Result<bool, Failure> {
    #[cfg(test)]
    if !schema_present(tx).await? {
        return Ok(false);
    }
    // Count only fully resolved, currently authorized immutable bindings.
    // The safe count retained during upgrade also detects unresolved legacy references.
    sqlx::query_scalar("SELECT c.reference_count=0 OR (
            c.grant_generation=p.grant_generation AND c.reference_count = (
                SELECT count(*) FROM linex.settings_secret_references r
                JOIN linex.project_secret_grants g
                     ON (g.organization_id,g.project_id,g.id,g.secret_id)=(r.organization_id,r.project_id,r.grant_id,r.secret_id)
                JOIN linex.organization_secrets s ON (s.organization_id,s.id)=(g.organization_id,g.secret_id)
                JOIN linex.secret_value_versions v ON (v.organization_id,v.secret_id,v.id)=(r.organization_id,r.secret_id,r.version_id)
                WHERE (r.organization_id,r.project_id,r.settings_id)=(c.organization_id,c.project_id,c.settings_id)
                    AND g.grant_generation=p.grant_generation AND g.revoked_at IS NULL
                    AND s.removed_at IS NULL AND v.revoked_at IS NULL
            ))
        FROM linex.settings_secret_context c JOIN linex.projects p ON (p.organization_id,p.id)=(c.organization_id,c.project_id)
        WHERE c.organization_id=$1 AND c.project_id=$2 AND c.settings_id=$3 AND p.ordinary_access")
        .bind(org.as_uuid()).bind(project.as_uuid()).bind(settings.as_uuid())
        .fetch_optional(&mut **tx).await.map_err(db).map(|result| result == Some(true))
}
