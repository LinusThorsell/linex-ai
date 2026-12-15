//! PostgreSQL write admission and short, transaction-fenced key rotation.

use linex_application::{
    PlatformScope, TenancyFailure,
    connections::{CredentialBinding, CredentialType, EncryptedCredential},
    key_lifecycle::{
        BackupEvidence, CredentialRekey, CutoverFacts, KeyLifecycleAuthority,
        KeyLifecycleFailure as Failure, RotationReason, RotationStatus, valid_key_version,
    },
};
use linex_domain::{
    AdministrativeReason, CorrelationId, CredentialKeyRotationId, CredentialVersionId,
    OrganizationId, ProviderConnectionId, UserId, UtcTimestamp,
};
use serde_json::{Value, json};
use sqlx::{Acquire as _, FromRow, Postgres, Row, Transaction, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    PersistenceErrorKind, PostgresPersistence,
    context::{begin_key_dispatch, begin_platform, enter_key_lifecycle},
    tenancy::append_audit,
};

const CREDENTIAL_WRITE_LOCK: i64 = 0x4c49_4e45_584b_4559;
const ENVELOPE_BATCH_SIZE: i64 = 16;

fn db(_: sqlx::Error) -> Failure {
    Failure::Unavailable
}

fn bad_record(_: linex_domain::InvalidUuidV7) -> Failure {
    Failure::Unavailable
}

async fn admitted_version(tx: &mut Transaction<'_, Postgres>) -> Result<Option<String>, Failure> {
    sqlx::query_scalar("SELECT key_version FROM linex.credential_key_write_gate WHERE singleton")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)
}

async fn lock_writers(tx: &mut Transaction<'_, Postgres>) -> Result<(), Failure> {
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
        .bind(CREDENTIAL_WRITE_LOCK)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

async fn register_key(tx: &mut Transaction<'_, Postgres>, version: &str) -> Result<(), Failure> {
    sqlx::query("INSERT INTO linex.credential_key_references (key_version) VALUES ($1) ON CONFLICT DO NOTHING")
        .bind(version)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    Ok(())
}

/// Must share the credential row's transaction, including any FK checks.
pub(crate) async fn admit_credential_write(
    tx: &mut Transaction<'_, Postgres>,
    key_version: &str,
) -> Result<(), TenancyFailure> {
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock_shared($1)")
        .bind(CREDENTIAL_WRITE_LOCK)
        .execute(&mut **tx)
        .await
        .map_err(|_| TenancyFailure::Unavailable)?;
    match admitted_version(tx).await {
        Ok(Some(writer)) if writer != key_version => return Err(TenancyFailure::Unavailable),
        Ok(_) => {}
        Err(_) => return Err(TenancyFailure::Unavailable),
    }
    register_key(tx, key_version)
        .await
        .map_err(|_| TenancyFailure::Unavailable)
}

struct RotationRow {
    id: Uuid,
    actor_user_id: Uuid,
    github_user_id: i64,
    correlation_id: Uuid,
    source_version: String,
    destination_version: String,
    reason: String,
    state: String,
    after_organization_id: Option<Uuid>,
    envelopes_rotated: i64,
    error_code: Option<String>,
    live_verified_at: Option<OffsetDateTime>,
    retired_at: Option<OffsetDateTime>,
}

impl FromRow<'_, PgRow> for RotationRow {
    fn from_row(row: &PgRow) -> Result<Self, sqlx::Error> {
        Ok(Self {
            id: row.try_get("id")?,
            actor_user_id: row.try_get("actor_user_id")?,
            github_user_id: row.try_get("github_user_id")?,
            correlation_id: row.try_get("correlation_id")?,
            source_version: row.try_get("source_version")?,
            destination_version: row.try_get("destination_version")?,
            reason: row.try_get("reason")?,
            state: row.try_get("state")?,
            after_organization_id: row.try_get("after_organization_id")?,
            envelopes_rotated: row.try_get("envelopes_rotated")?,
            error_code: row.try_get("error_code")?,
            live_verified_at: row.try_get("live_verified_at")?,
            retired_at: row.try_get("retired_at")?,
        })
    }
}

impl RotationRow {
    fn status(self) -> Result<RotationStatus, Failure> {
        Ok(RotationStatus {
            id: CredentialKeyRotationId::from_uuid(self.id).map_err(bad_record)?,
            actor: UserId::from_uuid(self.actor_user_id).map_err(bad_record)?,
            correlation: CorrelationId::from_uuid(self.correlation_id).map_err(bad_record)?,
            source: self.source_version,
            destination: self.destination_version,
            state: self.state,
            envelopes_rotated: self.envelopes_rotated,
            error_code: self.error_code,
            live_verified_at: self.live_verified_at.map(utc).transpose()?,
            retired_at: self.retired_at.map(utc).transpose()?,
        })
    }

    fn authorized_by(&self, authority: KeyLifecycleAuthority) -> bool {
        self.actor_user_id
            == authority
                .scope(PlatformScope::Global)
                .administrator_id()
                .as_uuid()
            && self.github_user_id == authority.github_user_id().get()
            && self.correlation_id
                == authority
                    .scope(PlatformScope::Global)
                    .correlation_id()
                    .as_uuid()
    }
}

const LOAD_ROTATION: &str = "SELECT id, actor_user_id, github_user_id, correlation_id, source_version, \
    destination_version, reason, state, after_organization_id, envelopes_rotated, error_code, \
    live_verified_at, retired_at FROM linex.credential_key_rotations WHERE id = $1";
const LOAD_LATEST_ROTATION: &str = "SELECT id, actor_user_id, github_user_id, correlation_id, source_version, \
    destination_version, reason, state, after_organization_id, envelopes_rotated, error_code, \
    live_verified_at, retired_at FROM linex.credential_key_rotations ORDER BY id DESC LIMIT 1";
const LOCK_ROTATION: &str = "SELECT id, actor_user_id, github_user_id, correlation_id, source_version, \
    destination_version, reason, state, after_organization_id, envelopes_rotated, error_code, \
    live_verified_at, retired_at FROM linex.credential_key_rotations WHERE id = $1 FOR UPDATE";
const CLAIM_ROTATION: &str = "SELECT id, actor_user_id, github_user_id, correlation_id, source_version, \
    destination_version, reason, state, after_organization_id, envelopes_rotated, error_code, \
    live_verified_at, retired_at FROM linex.credential_key_rotations WHERE id = $1 FOR UPDATE SKIP LOCKED";

async fn lock_rotation(
    tx: &mut Transaction<'_, Postgres>,
    id: CredentialKeyRotationId,
) -> Result<RotationRow, Failure> {
    sqlx::query_as(LOCK_ROTATION)
        .bind(id.as_uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .ok_or(Failure::NotFound)
}

fn utc(value: OffsetDateTime) -> Result<UtcTimestamp, Failure> {
    UtcTimestamp::from_offset_datetime(value).map_err(|_| Failure::Unavailable)
}

async fn database_now(tx: &mut Transaction<'_, Postgres>) -> Result<UtcTimestamp, Failure> {
    utc(sqlx::query_scalar("SELECT pg_catalog.clock_timestamp()")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?)
}

async fn platform_transaction(
    repository: &PostgresPersistence,
    authority: KeyLifecycleAuthority,
) -> Result<Transaction<'_, Postgres>, Failure> {
    let mut tx = begin_platform(&repository.pool, authority.scope(PlatformScope::Global))
        .await
        .map_err(|error| match error.kind() {
            PersistenceErrorKind::InvalidSession => Failure::Forbidden,
            _ => Failure::Unavailable,
        })?;
    let github_id: Option<i64> =
        sqlx::query_scalar("SELECT github_user_id FROM linex.github_identities WHERE user_id = $1")
            .bind(
                authority
                    .scope(PlatformScope::Global)
                    .administrator_id()
                    .as_uuid(),
            )
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
    if github_id != Some(authority.github_user_id().get()) {
        return Err(Failure::Forbidden);
    }
    sqlx::query("SET LOCAL lock_timeout = '2s'")
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    Ok(tx)
}

async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    authority: KeyLifecycleAuthority,
    organization: Option<OrganizationId>,
    action: &'static str,
    reason: &str,
    metadata: Value,
) -> Result<(), Failure> {
    let scope =
        authority.scope(organization.map_or(PlatformScope::Global, PlatformScope::Organization));
    let reason = AdministrativeReason::new(reason).map_err(|_| Failure::Unavailable)?;
    append_audit(
        tx,
        scope.administrator_id(),
        if organization.is_some() {
            "platform_organization"
        } else {
            "platform_global"
        },
        organization,
        action,
        "configuration_collection",
        None,
        None,
        Some(metadata),
        Some(&reason),
        scope.correlation_id(),
    )
    .await
    .map_err(|_| Failure::Unavailable)
}

#[derive(Clone, Copy)]
pub struct RotationDispatch {
    pub id: CredentialKeyRotationId,
    pub actor: UserId,
    pub github_user_id: i64,
    pub correlation: CorrelationId,
}

impl PostgresPersistence {
    /// Distinguishes the supported blank database from an installation whose
    /// encryption inventory could not be verified.
    ///
    /// # Errors
    /// Returns a safe database failure.
    pub async fn encryption_inventory_uninitialized(&self) -> Result<bool, Failure> {
        sqlx::query_scalar(
            "SELECT NOT EXISTS (
                SELECT 1 FROM pg_catalog.pg_class relation
                JOIN pg_catalog.pg_namespace namespace ON namespace.oid = relation.relnamespace
                WHERE namespace.nspname = 'linex' AND relation.relkind IN ('r', 'p')
            )",
        )
        .fetch_one(&self.pool)
        .await
        .map_err(db)
    }

    /// Admit a writer, while a shared credential-write transaction cannot race it.
    ///
    /// # Errors
    /// Rejects invalid versions, concurrent operations, and unavailable inventory.
    pub async fn start_key_rotation(
        &self,
        authority: KeyLifecycleAuthority,
        source: &str,
        destination: &str,
        reason: RotationReason,
        encryption: &dyn CredentialRekey,
    ) -> Result<CredentialKeyRotationId, Failure> {
        if !valid_key_version(source) || !valid_key_version(destination) || source == destination {
            return Err(Failure::Conflict);
        }
        if !encryption.supports(source) || !encryption.supports(destination) {
            return Err(Failure::KeyUnavailable);
        }
        let mut tx = platform_transaction(self, authority).await?;
        lock_writers(&mut tx).await?;
        let (source_known, in_progress, destination_prohibited): (bool, bool, bool) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM linex.credential_key_references WHERE key_version = $1),
                    EXISTS (SELECT 1 FROM linex.credential_key_rotations WHERE state IN ('running','blocked')),
                    EXISTS (SELECT 1 FROM linex.credential_key_rotations WHERE source_version = $2)",
        )
        .bind(source)
        .bind(destination)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
        let writer = admitted_version(&mut tx).await?;
        CutoverFacts {
            writer: writer.as_deref(),
            source_catalogued: source_known,
            rotation_open: in_progress,
            destination_previously_closed: destination_prohibited,
        }
        .verify(source, destination)?;
        if !source_known {
            register_key(&mut tx, source).await?;
        }
        sqlx::query("UPDATE linex.credential_key_write_gate SET key_version = $1 WHERE singleton")
            .bind(destination)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        register_key(&mut tx, destination).await?;
        let id = insert_rotation(&mut tx, authority, source, destination, reason).await?;
        audit(
            &mut tx, authority, None, "credential_rotation.started", reason.as_str(),
            json!({ "rotation_id": id, "source_version": source, "destination_version": destination }),
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(id)
    }

    /// # Errors
    /// Rejects absent operations, unauthorized actors and database failures.
    pub async fn key_rotation_status(
        &self,
        authority: KeyLifecycleAuthority,
        id: Option<CredentialKeyRotationId>,
    ) -> Result<RotationStatus, Failure> {
        let mut tx = platform_transaction(self, authority).await?;
        let lookup = match id {
            Some(id) => sqlx::query_as(LOAD_ROTATION).bind(id.as_uuid()),
            None => sqlx::query_as(LOAD_LATEST_ROTATION),
        };
        let row: RotationRow = lookup
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?
            .ok_or(Failure::NotFound)?;
        audit(
            &mut tx,
            authority,
            None,
            "credential_rotation.read",
            &row.reason,
            json!({ "rotation_id": row.id.to_string() }),
        )
        .await?;
        tx.commit().await.map_err(db)?;
        row.status()
    }

    /// # Errors
    /// Rejects terminal operations and database failures.
    pub async fn resume_key_rotation(
        &self,
        authority: KeyLifecycleAuthority,
        id: CredentialKeyRotationId,
        reason: RotationReason,
    ) -> Result<CredentialKeyRotationId, Failure> {
        let mut tx = platform_transaction(self, authority).await?;
        let prior = lock_rotation(&mut tx, id).await?;
        if !matches!(prior.state.as_str(), "blocked" | "running") {
            return Err(Failure::Conflict);
        }
        sqlx::query("UPDATE linex.credential_key_rotations SET state = 'superseded', error_code = NULL WHERE id = $1")
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let next = insert_rotation(
            &mut tx,
            authority,
            &prior.source_version,
            &prior.destination_version,
            reason,
        )
        .await?;
        audit(
            &mut tx,
            authority,
            None,
            "credential_rotation.resumed",
            reason.as_str(),
            json!({ "rotation_id": next, "superseded_rotation_id": id }),
        )
        .await?;
        tx.commit().await.map_err(db)?;
        Ok(next)
    }

    /// Routes only outstanding intent metadata. Dispatch does not grant tenant access.
    ///
    /// # Errors
    /// Returns a safe database or malformed-inventory classification.
    pub async fn next_key_rotation(&self) -> Result<Option<RotationDispatch>, Failure> {
        let mut tx = begin_key_dispatch(&self.pool)
            .await
            .map_err(|_| Failure::Unavailable)?;
        let row: Option<(Uuid, Uuid, i64, Uuid)> = sqlx::query_as(
            "SELECT id, actor_user_id, github_user_id, correlation_id FROM linex.credential_key_rotations
             WHERE state = 'running' LIMIT 1",
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        tx.commit().await.map_err(db)?;
        row.map(|(id, actor, github_user_id, correlation)| {
            Ok(RotationDispatch {
                id: CredentialKeyRotationId::from_uuid(id).map_err(bad_record)?,
                actor: UserId::from_uuid(actor).map_err(bad_record)?,
                github_user_id,
                correlation: CorrelationId::from_uuid(correlation).map_err(bad_record)?,
            })
        })
        .transpose()
    }

    /// Records a loss of initiating authority without entering any tenant scope.
    ///
    /// # Errors
    /// Returns a safe database failure.
    pub async fn reject_key_rotation(&self, dispatch: RotationDispatch) -> Result<(), Failure> {
        let mut tx = begin_key_dispatch(&self.pool)
            .await
            .map_err(|_| Failure::Unavailable)?;
        sqlx::query("SELECT pg_catalog.set_config('linex.credential_rotation', $1, true)")
            .bind(dispatch.id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(db)?;
        let reason: Option<String> = sqlx::query_scalar(
            "UPDATE linex.credential_key_rotations SET state = 'blocked', error_code = 'forbidden'
             WHERE (id, actor_user_id, github_user_id, correlation_id) = ($1, $2, $3, $4)
               AND state = 'running' RETURNING reason",
        )
        .bind(dispatch.id.as_uuid())
        .bind(dispatch.actor.as_uuid())
        .bind(dispatch.github_user_id)
        .bind(dispatch.correlation.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if let Some(reason) = reason {
            let reason = AdministrativeReason::new(&reason).map_err(|_| Failure::Unavailable)?;
            append_audit(
                &mut tx,
                dispatch.actor,
                "platform_global",
                None,
                "credential_rotation.forbidden",
                "configuration_collection",
                None,
                None,
                Some(json!({ "rotation_id": dispatch.id, "error_code": "forbidden" })),
                Some(&reason),
                dispatch.correlation,
            )
            .await
            .map_err(|_| Failure::Unavailable)?;
        }
        tx.commit().await.map_err(db)
    }
}

async fn insert_rotation(
    tx: &mut Transaction<'_, Postgres>,
    authority: KeyLifecycleAuthority,
    source: &str,
    destination: &str,
    reason: RotationReason,
) -> Result<CredentialKeyRotationId, Failure> {
    let id = CredentialKeyRotationId::generate();
    let scope = authority.scope(PlatformScope::Global);
    sqlx::query(
        "INSERT INTO linex.credential_key_rotations (id, actor_user_id, github_user_id, correlation_id,
           source_version, destination_version, reason, state, created_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'running', pg_catalog.clock_timestamp())",
    )
    .bind(id.as_uuid())
    .bind(scope.administrator_id().as_uuid())
    .bind(authority.github_user_id().get())
    .bind(scope.correlation_id().as_uuid())
    .bind(source)
    .bind(destination)
    .bind(reason.as_str())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(id)
}

impl PostgresPersistence {
    /// Rotate a bounded tenant-scoped batch. The row lock is held through CAS,
    /// audit and progress. Dropping the transaction abandons the entire claim.
    ///
    /// # Errors
    /// Rejects stale authority or inconclusive state without publishing a batch.
    pub async fn advance_key_rotation(
        &self,
        authority: KeyLifecycleAuthority,
        id: CredentialKeyRotationId,
        encryption: &dyn CredentialRekey,
    ) -> Result<bool, Failure> {
        let mut tx = platform_transaction(self, authority).await?;
        let operation: Option<RotationRow> = sqlx::query_as(CLAIM_ROTATION)
            .bind(id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
        let Some(operation) = operation else {
            return Ok(false);
        };
        if operation.state != "running" || !operation.authorized_by(authority) {
            return Ok(false);
        }
        if !encryption.supports(&operation.source_version)
            || !encryption.supports(&operation.destination_version)
        {
            return Ok(false);
        }
        if admitted_version(&mut tx).await?.as_deref() != Some(&operation.destination_version) {
            return Err(Failure::Unavailable);
        }

        let next: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM linex.organizations
             WHERE id > COALESCE($1, '00000000-0000-0000-0000-000000000000'::uuid)
             ORDER BY id LIMIT 1",
        )
        .bind(operation.after_organization_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
        if let Some(organization) = next {
            let organization = OrganizationId::from_uuid(organization).map_err(bad_record)?;
            advance_tenant(&mut tx, authority, &operation, organization, encryption).await?;
        } else {
            verify_rotation(&mut tx, authority, &operation).await?;
        }
        tx.commit().await.map_err(db)?;
        Ok(true)
    }

    /// # Errors
    /// Rejects a live reference, missing or insufficient backup evidence,
    /// or any inconclusive database verification.
    pub async fn retire_credential_key(
        &self,
        authority: KeyLifecycleAuthority,
        id: CredentialKeyRotationId,
        evidence: BackupEvidence,
        reason: RotationReason,
    ) -> Result<(), Failure> {
        let mut tx = platform_transaction(self, authority).await?;
        lock_writers(&mut tx).await?;
        let operation = lock_rotation(&mut tx, id).await?;
        if operation.state != "verified" {
            return Err(Failure::Conflict);
        }
        let verified = utc(operation.live_verified_at.ok_or(Failure::Unavailable)?)?;
        let now = database_now(&mut tx).await?;
        evidence.verify(verified, now)?;
        remove_live_catalog_reference(&mut tx, &operation.source_version).await?;
        let retired = database_now(&mut tx).await?;
        sqlx::query(
            "UPDATE linex.credential_key_rotations SET state = 'retired', retired_at = $2,
                 backup_evidence_id = $3, backup_evidence_kind = $4, backup_covered_through = $5 WHERE id = $1",
        )
        .bind(operation.id)
        .bind(retired.as_offset_datetime())
        .bind(evidence.evidence_id.as_uuid())
        .bind(evidence.kind.as_str())
        .bind(evidence.covered_through.as_offset_datetime())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
        audit(
            &mut tx, authority, None, "credential_rotation.retired", reason.as_str(),
            json!({
                "rotation_id": id, "source_version": operation.source_version,
                "live_verified_at": verified, "retired_at": retired, "backup_evidence_id": evidence.evidence_id,
                "backup_evidence_kind": evidence.kind.as_str(),
                "backup_covered_through": evidence.covered_through,
            }),
        )
        .await?;
        tx.commit().await.map_err(db)
    }
}

async fn advance_tenant(
    tx: &mut Transaction<'_, Postgres>,
    authority: KeyLifecycleAuthority,
    operation: &RotationRow,
    organization: OrganizationId,
    encryption: &dyn CredentialRekey,
) -> Result<(), Failure> {
    enter_key_lifecycle(
        tx,
        authority.scope(PlatformScope::Organization(organization)),
    )
    .await
    .map_err(|_| Failure::Unavailable)?;
    let mut changed = 0_i64;
    let mut found = false;
    let mut corrupt = None;
    for family in Family::ALL {
        let rows = family
            .load(tx, organization, &operation.source_version)
            .await?;
        if rows.is_empty() {
            continue;
        }
        found = true;
        for item in rows {
            let Ok(replacement) =
                encryption.rekey(item.binding, &item.envelope, &operation.destination_version)
            else {
                corrupt = Some((family.table(), item.binding.version_id));
                break;
            };
            if family.replace(tx, &item, &replacement).await? {
                changed += 1;
            }
        }
        break;
    }
    audit(
        tx, authority, Some(organization), "credential_rotation.batch", &operation.reason,
        json!({
            "rotation_id": operation.id.to_string(),
            "envelopes_rotated": changed,
            "credential_unreadable": corrupt.map(|(family, record_id)| json!({"family": family, "record_id": record_id })),
        }),
    )
    .await?;
    enter_key_lifecycle(tx, authority.scope(PlatformScope::Global))
        .await
        .map_err(|_| Failure::Unavailable)?;
    let checkpoint = if found {
        operation.after_organization_id
    } else {
        Some(organization.as_uuid())
    };
    let (state, error) = if corrupt.is_some() {
        ("blocked", Some("credential_unreadable"))
    } else {
        ("running", None)
    };
    sqlx::query(
        "UPDATE linex.credential_key_rotations SET state = $2, error_code = $3, after_organization_id = $4,
            envelopes_rotated = envelopes_rotated + $5 WHERE id = $1",
    )
    .bind(operation.id)
    .bind(state)
    .bind(error)
    .bind(checkpoint)
    .bind(changed)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

async fn verify_rotation(
    tx: &mut Transaction<'_, Postgres>,
    authority: KeyLifecycleAuthority,
    operation: &RotationRow,
) -> Result<(), Failure> {
    // The same independent FK proof used for retirement. Keep the metadata
    // label in readiness until the subsequent backup proof commits.
    let mut probe = tx.begin().await.map_err(db)?;
    let result = remove_live_catalog_reference(&mut probe, &operation.source_version).await;
    probe.rollback().await.map_err(db)?;
    let now = match result {
        Ok(()) => database_now(tx).await?,
        Err(Failure::LiveReference) => {
            sqlx::query("UPDATE linex.credential_key_rotations SET state = 'blocked', error_code = 'live_reference' WHERE id = $1")
                .bind(operation.id)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
            return audit(
                tx,
                authority,
                None,
                "credential_rotation.blocked",
                &operation.reason,
                json!({ "rotation_id": operation.id.to_string(), "error_code": "live_reference" }),
            )
            .await;
        }
        Err(failure) => return Err(failure),
    };
    sqlx::query("UPDATE linex.credential_key_rotations SET state = 'verified', live_verified_at = $2 WHERE id = $1")
        .bind(operation.id)
        .bind(now.as_offset_datetime())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    audit(
        tx,
        authority,
        None,
        "credential_rotation.live_verified",
        &operation.reason,
        json!({ "rotation_id": operation.id.to_string(), "live_verified_at": now }),
    )
    .await
}

async fn remove_live_catalog_reference(
    tx: &mut Transaction<'_, Postgres>,
    version: &str,
) -> Result<(), Failure> {
    // Keep the physical inventory stable while validating and exercising its
    // referential integrity. This acquires no tenant data.
    sqlx::query(
        "LOCK TABLE linex.credential_key_references, linex.plane_credential_versions,
             linex.project_webhook_versions, linex.github_connection_operations,
             linex.codex_credential_versions, linex.codex_device_attempts,
             linex.codex_refresh_current, linex.github_installation_discoveries,
             linex.secret_value_envelopes IN ACCESS SHARE MODE",
    )
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let inventory_intact: bool = sqlx::query_scalar(
        "SELECT count(*) = 8 AND count(DISTINCT fk.conrelid) = 8 AND count(*) FILTER (WHERE
            fk.convalidated AND fk.conenforced AND NOT fk.condeferrable AND fk.confdeltype = 'a'
            AND source.attname = 'key_version' AND target.attname = 'key_version'
            AND (SELECT count(*) = 4 AND bool_and(t.tgisinternal AND t.tgenabled IN ('O', 'A'))
                 FROM pg_catalog.pg_trigger t WHERE t.tgconstraint = fk.oid)
         ) = 8 FROM pg_catalog.pg_constraint fk
         LEFT JOIN pg_catalog.pg_attribute source ON (source.attrelid, ARRAY[source.attnum]) = (fk.conrelid, fk.conkey)
         LEFT JOIN pg_catalog.pg_attribute target ON (target.attrelid, ARRAY[target.attnum]) = (fk.confrelid, fk.confkey)
         WHERE fk.contype = 'f' AND fk.confrelid = 'linex.credential_key_references'::regclass
           AND fk.conrelid IN ('linex.plane_credential_versions'::regclass,
               'linex.project_webhook_versions'::regclass, 'linex.github_connection_operations'::regclass,
               'linex.codex_credential_versions'::regclass, 'linex.codex_device_attempts'::regclass,
               'linex.codex_refresh_current'::regclass, 'linex.github_installation_discoveries'::regclass,
               'linex.secret_value_envelopes'::regclass)",
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    if !inventory_intact {
        return Err(Failure::Unavailable);
    }
    let result = sqlx::query("DELETE FROM linex.credential_key_references WHERE key_version = $1")
        .bind(version)
        .execute(&mut **tx)
        .await;
    match result {
        Ok(done) if done.rows_affected() == 1 => Ok(()),
        Err(sqlx::Error::Database(error)) if error.is_foreign_key_violation() => {
            Err(Failure::LiveReference)
        }
        _ => Err(Failure::Unavailable),
    }
}

#[derive(Clone, Copy)]
enum Family {
    Plane,
    Webhook,
    GitHub,
    GitHubDiscovery,
    Codex,
    CodexDevice,
    CodexRefresh,
    ProjectSecret,
}

struct StoredEnvelope {
    row_id: Uuid,
    binding: CredentialBinding,
    envelope: EncryptedCredential,
}

impl Family {
    const ALL: [Self; 8] = [
        Self::Plane,
        Self::Webhook,
        Self::GitHub,
        Self::GitHubDiscovery,
        Self::Codex,
        Self::CodexDevice,
        Self::CodexRefresh,
        Self::ProjectSecret,
    ];

    const fn table(self) -> &'static str {
        match self {
            Self::Plane => "plane_credential_versions",
            Self::Webhook => "project_webhook_versions",
            Self::GitHub => "github_connection_operations",
            Self::GitHubDiscovery => "github_installation_discoveries",
            Self::Codex => "codex_credential_versions",
            Self::CodexDevice => "codex_device_attempts",
            Self::CodexRefresh => "codex_refresh_current",
            Self::ProjectSecret => "secret_value_envelopes",
        }
    }

    fn credential_type(self, kind: Option<&str>) -> Result<CredentialType, Failure> {
        Ok(match self {
            Self::Plane => CredentialType::TicketApiKey,
            Self::Webhook => CredentialType::TicketWebhookSecret,
            Self::GitHub => CredentialType::GitAppAuthorizationMaterial,
            Self::GitHubDiscovery => CredentialType::GitAppDiscoveryMaterial,
            Self::Codex => linex_application::codex_credentials::CodexCredentialKind::from_storage(
                kind.ok_or(Failure::Unavailable)?,
            )
            .ok_or(Failure::Unavailable)?
            .credential_type(),
            Self::CodexDevice => CredentialType::CodexDeviceChallenge,
            Self::CodexRefresh => CredentialType::CodexChatGptRefresh,
            Self::ProjectSecret => linex_application::secrets::credential_type(
                linex_domain::secrets::SecretKind::from_storage(kind.ok_or(Failure::Unavailable)?)
                    .ok_or(Failure::Unavailable)?,
            ),
        })
    }

    async fn load(
        self,
        tx: &mut Transaction<'_, Postgres>,
        organization: OrganizationId,
        source: &str,
    ) -> Result<Vec<StoredEnvelope>, Failure> {
        type EnvelopeRow = (Uuid, Uuid, Uuid, String, Vec<u8>, Vec<u8>, Option<String>);
        let query = match self {
            Self::Plane => sqlx::query_as("SELECT id, connection_id, id, algorithm, nonce, ciphertext, NULL::text
                FROM linex.plane_credential_versions WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
            Self::Webhook => sqlx::query_as("SELECT id, project_id, id, algorithm, nonce, ciphertext, NULL::text
                FROM linex.project_webhook_versions WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
            Self::GitHub => sqlx::query_as("SELECT id, connection_id, material_id, algorithm, nonce, ciphertext, NULL::text
                FROM linex.github_connection_operations WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
            Self::GitHubDiscovery => sqlx::query_as("SELECT id, id, material_version, algorithm, nonce, ciphertext, NULL::text
                FROM linex.github_installation_discoveries WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
            Self::Codex => sqlx::query_as("SELECT id, organization_id, id, algorithm, nonce, ciphertext, kind
                FROM linex.codex_credential_versions WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
            Self::CodexRefresh => sqlx::query_as("SELECT version_id, version_id, material_id, algorithm, nonce, ciphertext, NULL::text
                FROM linex.codex_refresh_current WHERE key_version = $1 AND organization_id = $2 ORDER BY version_id LIMIT $3"),
            Self::ProjectSecret => sqlx::query_as("SELECT version_id, secret_id, version_id, algorithm, nonce, ciphertext, kind
                FROM linex.secret_value_envelopes WHERE key_version = $1 AND organization_id = $2 ORDER BY version_id LIMIT $3"),
            Self::CodexDevice => sqlx::query_as("SELECT id, organization_id, id, algorithm, nonce, ciphertext, NULL::text
                FROM linex.codex_device_attempts WHERE key_version = $1 AND organization_id = $2 ORDER BY id LIMIT $3"),
        };
        let rows: Vec<EnvelopeRow> = query
            .bind(source)
            .bind(organization.as_uuid())
            .bind(ENVELOPE_BATCH_SIZE)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
        rows.into_iter()
            .map(
                |(row_id, resource, record_id, algorithm, nonce, ciphertext, kind)| {
                    Ok(StoredEnvelope {
                        row_id,
                        binding: CredentialBinding {
                            organization_id: organization,
                            connection_id: ProviderConnectionId::from_uuid(resource)
                                .map_err(bad_record)?,
                            version_id: CredentialVersionId::from_uuid(record_id)
                                .map_err(bad_record)?,
                            credential_type: self.credential_type(kind.as_deref())?,
                        },
                        envelope: EncryptedCredential {
                            algorithm,
                            key_version: source.to_owned(),
                            nonce,
                            ciphertext,
                        },
                    })
                },
            )
            .collect()
    }

    async fn replace(
        self,
        tx: &mut Transaction<'_, Postgres>,
        old: &StoredEnvelope,
        new: &EncryptedCredential,
    ) -> Result<bool, Failure> {
        if old.envelope.algorithm != new.algorithm {
            return Err(Failure::Unavailable);
        }
        let query = match self {
            Self::Plane => sqlx::query("UPDATE linex.plane_credential_versions SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND connection_id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND id = $11"),
            Self::Webhook => sqlx::query("UPDATE linex.project_webhook_versions SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND project_id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND id = $11"),
            Self::GitHub => sqlx::query("UPDATE linex.github_connection_operations SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND connection_id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND material_id = $11"),
            Self::GitHubDiscovery => sqlx::query("UPDATE linex.github_installation_discoveries SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND material_version = $11"),
            Self::Codex => sqlx::query("UPDATE linex.codex_credential_versions SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND organization_id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND id = $11"),
            Self::CodexRefresh => sqlx::query("UPDATE linex.codex_refresh_current SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND version_id = $2 AND version_id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND material_id = $11"),
            Self::ProjectSecret => sqlx::query("UPDATE linex.secret_value_envelopes SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND secret_id = $2 AND version_id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND version_id = $11"),
            Self::CodexDevice => sqlx::query("UPDATE linex.codex_device_attempts SET key_version = $8, nonce = $9, ciphertext = $10
                WHERE organization_id = $1 AND organization_id = $2 AND id = $3 AND algorithm = $4
                  AND key_version = $5 AND nonce = $6 AND ciphertext = $7 AND id = $11"),
        };
        let updated = query
            .bind(old.binding.organization_id.as_uuid())
            .bind(old.binding.connection_id.as_uuid())
            .bind(old.row_id)
            .bind(&old.envelope.algorithm)
            .bind(&old.envelope.key_version)
            .bind(&old.envelope.nonce)
            .bind(&old.envelope.ciphertext)
            .bind(&new.key_version)
            .bind(&new.nonce)
            .bind(&new.ciphertext)
            .bind(old.binding.version_id.as_uuid())
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        Ok(updated.rows_affected() == 1)
    }
}
