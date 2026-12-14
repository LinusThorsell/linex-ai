use linex_application::{
    AuthorizationGrant, BoxFuture, IdempotencyInput, TenancyFailure as Failure,
    ViewProjectCredentialHealth,
    codex_credentials::{
        ActiveCredential, CodexCredentialKind, CodexCredentialRepository, CredentialCandidate,
        CredentialCheck, CredentialMetadata, CredentialStatus, CredentialTestCheckout,
        DEVICE_ATTEMPT_SECONDS, DEVICE_LEASE_SECONDS, DEVICE_REQUEST_REPLAY_SECONDS,
        DeviceAdmission, DeviceAttempt, DeviceFailure, DeviceLease, DeviceState,
        execution::{RateObservation, credential_pause},
    },
    connections::{ConnectionAuthority, ConnectionHealth, EncryptedCredential},
};
use linex_domain::{ConnectionOperationId, CredentialVersionId, OrganizationId, UtcTimestamp};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};
use time::OffsetDateTime;
use uuid::Uuid;

use crate::{
    PostgresPersistence,
    connections::{begin_authorized, context_error, health},
    context::{begin_active_tenant, begin_codex_device_cleanup},
    key_lifecycle::admit_credential_write,
    tenancy::append_audit,
};

type Tx<'a> = Transaction<'a, Postgres>;

fn db(_: sqlx::Error) -> Failure {
    Failure::Unavailable
}

fn invalid<T>(_: T) -> Failure {
    Failure::Internal
}

fn timestamp(value: OffsetDateTime) -> Result<UtcTimestamp, Failure> {
    UtcTimestamp::from_offset_datetime(value).map_err(invalid)
}

async fn database_now(tx: &mut Tx<'_>) -> Result<UtcTimestamp, Failure> {
    timestamp(
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?,
    )
}

fn administrator(authority: &ConnectionAuthority) -> bool {
    matches!(authority, ConnectionAuthority::Administrator { .. })
}

async fn audit(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    action: &'static str,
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
        None,
        reason,
        authority.correlation_id(),
    )
    .await
}

pub(super) async fn project_credential_healthy(
    tx: &mut Tx<'_>,
    org: OrganizationId,
) -> Result<bool, Failure> {
    // Workflow upgrade fixtures build projects on migration 15 before upgrading.
    #[cfg(test)]
    if sqlx::query_scalar("SELECT pg_catalog.to_regclass('linex.codex_use_state') IS NULL")
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?
    {
        return Ok(false);
    }
    let now = database_now(tx).await?;
    Ok(head(tx, org)
        .await?
        .current
        .is_some_and(|active| credential_pause(active.health, active.rate, now).is_none()))
}

pub(crate) async fn head(
    tx: &mut Tx<'_>,
    org: OrganizationId,
) -> Result<CredentialStatus, Failure> {
    let row = sqlx::query(
        "SELECT head.revision, head.active_version_id, head.kind, head.last_four, head.masked_identity, head.plan,
             CASE WHEN state.failure IS NOT NULL THEN 'denied'
                  WHEN state.observed_at > head.checked_at THEN COALESCE(state.health, 'unchecked')
                  ELSE head.health END AS health,
             GREATEST(head.checked_at, state.observed_at) AS checked_at,
             state.last_success_at,
             CASE WHEN state.observed_at > head.checked_at THEN state.used_percent ELSE head.tested_used_percent END AS used_percent,
             CASE WHEN state.observed_at > head.checked_at THEN state.resets_at ELSE head.tested_resets_at END AS resets_at,
             CASE WHEN state.observed_at > head.checked_at THEN state.rate_limited ELSE head.tested_rate_limited END AS rate_limited
         FROM linex.codex_credential_heads AS head LEFT JOIN linex.codex_use_state AS state
           ON state.organization_id = head.organization_id AND state.version_id = head.active_version_id
         WHERE head.organization_id = $1",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some(row) = row else {
        return Ok(CredentialStatus {
            revision: 1,
            current: None,
        });
    };
    let current = row
        .try_get::<Option<Uuid>, _>("active_version_id")
        .map_err(invalid)?
        .map(|id| active_credential(&row, id))
        .transpose()?;
    Ok(CredentialStatus {
        revision: row.try_get("revision").map_err(invalid)?,
        current,
    })
}

fn active_credential(row: &PgRow, version: Uuid) -> Result<ActiveCredential, Failure> {
    let metadata = match CodexCredentialKind::from_storage(row.try_get("kind").map_err(invalid)?) {
        Some(CodexCredentialKind::ApiKey) => CredentialMetadata::ApiKey {
            last_four: row.try_get("last_four").map_err(invalid)?,
        },
        Some(CodexCredentialKind::ChatGpt) => CredentialMetadata::ChatGpt {
            masked_identity: row.try_get("masked_identity").map_err(invalid)?,
            plan: row.try_get("plan").map_err(invalid)?,
        },
        None => return Err(Failure::Internal),
    };
    Ok(ActiveCredential {
        version: CredentialVersionId::from_uuid(version).map_err(invalid)?,
        metadata,
        health: health(row.try_get("health").map_err(invalid)?)?,
        checked_at: timestamp(row.try_get("checked_at").map_err(invalid)?)?,
        last_success_at: row
            .try_get::<Option<OffsetDateTime>, _>("last_success_at")
            .map_err(invalid)?
            .map(timestamp)
            .transpose()?,
        rate: RateObservation {
            used_percent: row
                .try_get::<Option<i16>, _>("used_percent")
                .map_err(invalid)?
                .map(u8::try_from)
                .transpose()
                .map_err(invalid)?,
            resets_at: row
                .try_get::<Option<OffsetDateTime>, _>("resets_at")
                .map_err(invalid)?
                .map(timestamp)
                .transpose()?,
            limited: row.try_get("rate_limited").map_err(invalid)?,
        },
    })
}

fn envelope(row: &PgRow) -> Result<EncryptedCredential, Failure> {
    Ok(EncryptedCredential {
        algorithm: row.try_get("algorithm").map_err(invalid)?,
        key_version: row.try_get("key_version").map_err(invalid)?,
        nonce: row.try_get("nonce").map_err(invalid)?,
        ciphertext: row.try_get("ciphertext").map_err(invalid)?,
    })
}

async fn require_revision(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    expected: i64,
) -> Result<CredentialStatus, Failure> {
    let status = head(tx, org).await?;
    if status.revision != expected {
        return Err(Failure::RevisionConflict);
    }
    Ok(status)
}

async fn activate(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    expected: i64,
    candidate: &CredentialCandidate,
) -> Result<CredentialStatus, Failure> {
    let org = authority.organization_id()?;
    require_revision(tx, org, expected).await?;
    admit_credential_write(tx, &candidate.envelope.key_version).await?;
    let kind = candidate.metadata.kind().as_str();
    let (last_four, identity, plan) = match &candidate.metadata {
        CredentialMetadata::ApiKey { last_four } => (Some(last_four), None, None),
        CredentialMetadata::ChatGpt {
            masked_identity,
            plan,
        } => (None, Some(masked_identity), Some(plan)),
    };
    let sealed = &candidate.envelope;
    sqlx::query(
        "INSERT INTO linex.codex_credential_versions
            (id, organization_id, author_user_id, kind, created_at, algorithm, key_version, nonce, ciphertext)
         VALUES ($1, $2, $3, $4, clock_timestamp(), $5, $6, $7, $8)",
    )
    .bind(candidate.version.as_uuid()).bind(org.as_uuid()).bind(authority.actor().as_uuid())
    .bind(kind).bind(&sealed.algorithm).bind(&sealed.key_version).bind(&sealed.nonce).bind(&sealed.ciphertext)
    .execute(&mut **tx).await.map_err(db)?;
    let updated = sqlx::query(
        "INSERT INTO linex.codex_credential_heads AS head
            (organization_id, revision, active_version_id, kind, last_four, masked_identity, plan, health, checked_at)
         VALUES ($1, $2 + 1, $3, $4, $5, $6, $7, 'healthy', clock_timestamp())
         ON CONFLICT (organization_id) DO UPDATE SET revision = EXCLUDED.revision,
             active_version_id = EXCLUDED.active_version_id, kind = EXCLUDED.kind, last_four = EXCLUDED.last_four,
             masked_identity = EXCLUDED.masked_identity, plan = EXCLUDED.plan, health = EXCLUDED.health,
             checked_at = EXCLUDED.checked_at, tested_used_percent = NULL, tested_resets_at = NULL, tested_rate_limited = NULL, tested_after_use = 0
             WHERE head.revision = $2",
    )
    .bind(org.as_uuid()).bind(expected).bind(candidate.version.as_uuid())
    .bind(kind).bind(last_four).bind(identity).bind(plan)
    .execute(&mut **tx).await.map_err(db)?;
    if updated.rows_affected() != 1 {
        return Err(Failure::RevisionConflict);
    }
    crate::workflow::codex_queue::enqueue(tx, org)
        .await
        .map_err(db)?;
    audit(tx, authority, "codex_credential.activate").await?;
    head(tx, org).await
}

async fn project_access(
    tx: &mut Tx<'_>,
    grant: AuthorizationGrant<ViewProjectCredentialHealth>,
) -> Result<(), Failure> {
    let project = grant.scope().project_id().ok_or(Failure::Forbidden)?;
    let org = grant.scope().organization_id();
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state = 'active' FROM linex.organizations WHERE id = $1 FOR SHARE",
    )
    .bind(org.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    if active != Some(true) {
        return Err(Failure::NotFound);
    }
    let allowed = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM linex.projects AS project
         JOIN linex.organization_memberships AS membership ON membership.organization_id = project.organization_id
         LEFT JOIN linex.project_role_assignments AS assignment
            ON assignment.organization_id = project.organization_id AND assignment.project_id = project.id
            AND assignment.organization_membership_id = membership.id
         WHERE project.organization_id = $1 AND project.id = $2 AND membership.user_id = $3
           AND project.lifecycle_state <> 'deleting'
           AND (membership.role = 'owner' OR assignment.role = 'operator'))",
    )
    .bind(org.as_uuid()).bind(project.as_uuid()).bind(grant.actor_user_id().as_uuid())
    .fetch_one(&mut **tx).await.map_err(db)?;
    if !allowed {
        return Err(Failure::NotFound);
    }
    Ok(())
}

struct AttemptRow {
    public: DeviceAttempt,
    owner: ConnectionOperationId,
    until: UtcTimestamp,
    expected_revision: i64,
}

fn attempt_record(row: &PgRow) -> Result<AttemptRow, Failure> {
    let id =
        ConnectionOperationId::from_uuid(row.try_get("id").map_err(invalid)?).map_err(invalid)?;
    let state = DeviceState::from_storage(row.try_get("state").map_err(invalid)?)
        .ok_or(Failure::Internal)?;
    Ok(AttemptRow {
        public: DeviceAttempt {
            id,
            state,
            expires_at: timestamp(row.try_get("expires_at").map_err(invalid)?)?,
            finished_at: row
                .try_get::<Option<OffsetDateTime>, _>("finished_at")
                .map_err(invalid)?
                .map(timestamp)
                .transpose()?,
            error_code: row.try_get("error_code").map_err(invalid)?,
            challenge: (state == DeviceState::AwaitingUser)
                .then(|| envelope(row))
                .transpose()?,
        },
        owner: ConnectionOperationId::from_uuid(row.try_get("lease_owner").map_err(invalid)?)
            .map_err(invalid)?,
        until: timestamp(row.try_get("lease_until").map_err(invalid)?)?,
        expected_revision: row.try_get("expected_revision").map_err(invalid)?,
    })
}

async fn load_attempt(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    id: Option<ConnectionOperationId>,
) -> Result<Option<AttemptRow>, Failure> {
    let query = match id {
        Some(_) => sqlx::query(
            "SELECT id, state, expires_at, finished_at, error_code, algorithm, key_version, nonce,
                    ciphertext, lease_owner, lease_until, expected_revision
             FROM linex.codex_device_attempts
             WHERE organization_id = $1 AND actor_user_id = $2 AND administrator = $3 AND id = $4
             FOR UPDATE",
        ),
        None => sqlx::query(
            "SELECT id, state, expires_at, finished_at, error_code, algorithm, key_version, nonce,
                    ciphertext, lease_owner, lease_until, expected_revision
             FROM linex.codex_device_attempts
             WHERE organization_id = $1 AND actor_user_id = $2 AND administrator = $3
             ORDER BY created_at DESC, id DESC LIMIT 1 FOR UPDATE",
        ),
    };
    let query = query
        .bind(authority.organization_id()?.as_uuid())
        .bind(authority.actor().as_uuid())
        .bind(administrator(authority));
    let query = if let Some(id) = id {
        query.bind(id.as_uuid())
    } else {
        query
    };
    query
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?
        .as_ref()
        .map(attempt_record)
        .transpose()
}

async fn reclaim(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    row: &mut AttemptRow,
) -> Result<(), Failure> {
    let now = database_now(tx).await?;
    if row.public.state.is_pending() && (now >= row.until || now >= row.public.expires_at) {
        let failure = DeviceFailure::RestartRequired;
        sqlx::query(
            "UPDATE linex.codex_device_attempts SET state = $3, error_code = $4, finished_at = $5,
                    algorithm = NULL, key_version = NULL, nonce = NULL, ciphertext = NULL
             WHERE organization_id = $1 AND id = $2 AND state IN ('starting', 'awaiting_user')",
        )
        .bind(authority.organization_id()?.as_uuid())
        .bind(row.public.id.as_uuid())
        .bind(failure.state().as_str())
        .bind(failure.code())
        .bind(now.as_offset_datetime())
        .execute(&mut **tx)
        .await
        .map_err(db)?;
        audit(tx, authority, "codex_credential.device_restart_required").await?;
        row.public.state = failure.state();
        row.public.error_code = Some(failure.code().to_owned());
        row.public.finished_at = Some(now);
        row.public.challenge = None;
    }
    Ok(())
}

async fn owned_attempt(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    lease: DeviceLease,
) -> Result<AttemptRow, Failure> {
    let row = load_attempt(tx, authority, Some(lease.attempt))
        .await?
        .ok_or(Failure::NotFound)?;
    let now = database_now(tx).await?;
    if !row.public.state.is_pending()
        || !lease.is_current(row.owner, now, row.until, row.public.expires_at)
    {
        return Err(Failure::InvalidTransition);
    }
    Ok(row)
}

async fn replay_attempt(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    input: &IdempotencyInput,
) -> Result<Option<DeviceAttempt>, Failure> {
    let existing: Option<(Uuid, Vec<u8>)> = sqlx::query_as(
        "SELECT id, request_fingerprint FROM linex.codex_device_attempts
         WHERE organization_id = $1 AND actor_user_id = $2 AND administrator = $3
            AND idempotency_key_hash = $4 AND created_at > clock_timestamp() - $5 * interval '1 second'
         ORDER BY created_at DESC, id DESC LIMIT 1",
    )
    .bind(authority.organization_id()?.as_uuid()).bind(authority.actor().as_uuid())
    .bind(administrator(authority)).bind(input.key_hash.as_slice()).bind(DEVICE_REQUEST_REPLAY_SECONDS)
    .fetch_optional(&mut **tx).await.map_err(db)?;
    let Some((id, fingerprint)) = existing else {
        return Ok(None);
    };
    if fingerprint != input.request_fingerprint {
        return Err(Failure::IdempotencyKeyReused);
    }
    let id = ConnectionOperationId::from_uuid(id).map_err(invalid)?;
    let mut row = load_attempt(tx, authority, Some(id))
        .await?
        .ok_or(Failure::Internal)?;
    reclaim(tx, authority, &mut row).await?;
    if administrator(authority) {
        audit(tx, authority, "codex_credential.admin_device_read").await?;
    }
    Ok(Some(row.public))
}

impl CodexCredentialRepository for PostgresPersistence {
    fn credential_status(
        &self,
        authority: ConnectionAuthority,
    ) -> BoxFuture<'_, Result<CredentialStatus, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let result = head(&mut tx, authority.organization_id()?).await?;
            if administrator(&authority) {
                audit(&mut tx, &authority, "codex_credential.admin_read").await?;
            }
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn project_credential_status(
        &self,
        grant: AuthorizationGrant<ViewProjectCredentialHealth>,
    ) -> BoxFuture<'_, Result<CredentialStatus, Failure>> {
        Box::pin(async move {
            if grant.platform_context().is_some() {
                return Err(Failure::Forbidden);
            }
            let mut tx = begin_active_tenant(&self.pool, grant.tenant_context())
                .await
                .map_err(context_error)?;
            project_access(&mut tx, grant).await?;
            let result = head(&mut tx, grant.scope().organization_id()).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn activate_credential(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        candidate: CredentialCandidate,
    ) -> BoxFuture<'_, Result<CredentialStatus, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let result = activate(&mut tx, &authority, expected_revision, &candidate).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn checkout_for_test(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
    ) -> BoxFuture<'_, Result<CredentialTestCheckout, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            let active = require_revision(&mut tx, org, expected_revision)
                .await?
                .current
                .ok_or(Failure::NotFound)?;
            let row = sqlx::query(
                "SELECT version.kind, COALESCE(refresh.generation, 0) AS generation,
                    refresh.material_id, COALESCE(state.observed, 0) AS observed, COALESCE(state.issued, 0) AS issued,
                    COALESCE(refresh.algorithm, version.algorithm) AS algorithm,
                    COALESCE(refresh.key_version, version.key_version) AS key_version,
                    COALESCE(refresh.nonce, version.nonce) AS nonce,
                    COALESCE(refresh.ciphertext, version.ciphertext) AS ciphertext
                 FROM linex.codex_credential_versions AS version
                 LEFT JOIN linex.codex_refresh_current AS refresh ON (refresh.organization_id, refresh.version_id) = (version.organization_id, version.id)
                 LEFT JOIN linex.codex_use_state AS state ON (state.organization_id, state.version_id) = (version.organization_id, version.id)
                 WHERE version.organization_id = $1 AND version.id = $2",
            ).bind(org.as_uuid()).bind(active.version.as_uuid()).fetch_one(&mut *tx).await.map_err(db)?;
            let kind = active.metadata.kind();
            let associated = match row
                .try_get::<Option<Uuid>, _>("material_id")
                .map_err(invalid)?
            {
                Some(material) => {
                    crate::codex_execution::refresh_binding(org, active.version, material)
                        .map_err(invalid)?
                }
                None => linex_application::codex_credentials::binding(
                    org,
                    active.version,
                    kind.credential_type(),
                )?,
            };
            let checkout = CredentialTestCheckout {
                version: active.version,
                kind,
                binding: associated,
                envelope: envelope(&row)?,
                generation: row.try_get("generation").map_err(invalid)?,
                observed: row.try_get("observed").map_err(invalid)?,
                issued: row.try_get("issued").map_err(invalid)?,
            };
            audit(&mut tx, &authority, "codex_credential.test_requested").await?;
            tx.commit().await.map_err(db)?;
            Ok(checkout)
        })
    }

    fn record_test(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        checkout: CredentialTestCheckout,
        check: CredentialCheck,
    ) -> BoxFuture<'_, Result<CredentialStatus, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            let health = match check.health {
                ConnectionHealth::Missing => ConnectionHealth::Denied,
                ConnectionHealth::Unchecked => ConnectionHealth::InvalidResponse,
                other => other,
            };
            let updated = sqlx::query(
                "UPDATE linex.codex_credential_heads AS head SET health = $4, checked_at = clock_timestamp(),
                    revision = revision + 1, tested_used_percent = $7, tested_resets_at = $8, tested_rate_limited = $9, tested_after_use = $10
                 WHERE organization_id = $1 AND revision = $2 AND active_version_id = $3
                   AND COALESCE((SELECT generation FROM linex.codex_refresh_current WHERE organization_id = $1 AND version_id = $3), 0) = $5
                   AND COALESCE((SELECT observed FROM linex.codex_use_state WHERE organization_id = $1 AND version_id = $3), 0) = $6",
            )
            .bind(org.as_uuid()).bind(expected_revision).bind(checkout.version.as_uuid()).bind(health.as_str())
            .bind(checkout.generation).bind(checkout.observed)
            .bind(check.rate.used_percent.filter(|percent| *percent <= 100).map(i16::from))
            .bind(check.rate.resets_at.map(UtcTimestamp::as_offset_datetime)) .bind(check.rate.limited).bind(checkout.issued)
            .execute(&mut *tx).await.map_err(db)?;
            if updated.rows_affected() != 1 {
                return Err(Failure::RevisionConflict);
            }
            crate::workflow::codex_queue::enqueue(&mut tx, org)
                .await
                .map_err(db)?;
            audit(&mut tx, &authority, "codex_credential.test_completed").await?;
            let result = head(&mut tx, org).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn remove_credential(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
    ) -> BoxFuture<'_, Result<CredentialStatus, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            let status = require_revision(&mut tx, org, expected_revision).await?;
            if status.current.is_none() {
                return Err(Failure::NotFound);
            }
            let updated = sqlx::query(
                "UPDATE linex.codex_credential_heads SET revision = revision + 1, active_version_id = NULL,
                    kind = NULL, last_four = NULL, masked_identity = NULL, plan = NULL, health = NULL, checked_at = NULL, revoked_before = clock_timestamp(),
                    tested_used_percent = NULL, tested_resets_at = NULL, tested_rate_limited = NULL
                 WHERE organization_id = $1 AND revision = $2",
            )
            .bind(org.as_uuid()).bind(expected_revision).execute(&mut *tx).await.map_err(db)?;
            if updated.rows_affected() != 1 {
                return Err(Failure::RevisionConflict);
            }
            crate::workflow::codex_queue::enqueue(&mut tx, org)
                .await
                .map_err(db)?;
            audit(&mut tx, &authority, "codex_credential.remove").await?;
            let result = head(&mut tx, org).await?;
            tx.commit().await.map_err(db)?;
            Ok(result)
        })
    }

    fn start_device_attempt(
        &self,
        authority: ConnectionAuthority,
        expected_revision: i64,
        lease: DeviceLease,
        idempotency: IdempotencyInput,
    ) -> BoxFuture<'_, Result<DeviceAdmission, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            if let Some(attempt) = replay_attempt(&mut tx, &authority, &idempotency).await? {
                tx.commit().await.map_err(db)?;
                return Ok(DeviceAdmission {
                    attempt,
                    started: false,
                });
            }
            require_revision(&mut tx, org, expected_revision).await?;
            let pending = sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM linex.codex_device_attempts
                 WHERE organization_id = $1 AND actor_user_id = $2 AND administrator = $3
                     AND state IN ('starting', 'awaiting_user')",
            )
            .bind(org.as_uuid())
            .bind(authority.actor().as_uuid())
            .bind(administrator(&authority))
            .fetch_optional(&mut *tx)
            .await
            .map_err(db)?;
            if let Some(pending) = pending {
                let id = ConnectionOperationId::from_uuid(pending).map_err(invalid)?;
                let mut previous = load_attempt(&mut tx, &authority, Some(id))
                    .await?
                    .ok_or(Failure::Internal)?;
                reclaim(&mut tx, &authority, &mut previous).await?;
                if previous.public.state.is_pending() {
                    return Err(Failure::InvalidTransition);
                }
            }
            let row = sqlx::query(
                "INSERT INTO linex.codex_device_attempts
                    (id, organization_id, actor_user_id, administrator, expected_revision, lease_owner,
                     created_at, expires_at, lease_until, state, version_kind, idempotency_key_hash, request_fingerprint)
                 SELECT $1, $2, $3, $4, $5, $6, observed.now,
                     observed.now + $7 * interval '1 second', observed.now + $8 * interval '1 second',
                     'starting', 'chatgpt', $9, $10 FROM (SELECT clock_timestamp() AS now) AS observed
                 RETURNING id, state, expires_at, finished_at, error_code, lease_owner, lease_until, expected_revision",
            )
            .bind(lease.attempt.as_uuid()).bind(org.as_uuid()).bind(authority.actor().as_uuid())
            .bind(administrator(&authority)).bind(expected_revision).bind(lease.owner.as_uuid())
            .bind(DEVICE_ATTEMPT_SECONDS).bind(DEVICE_LEASE_SECONDS)
            .bind(idempotency.key_hash.as_slice()).bind(idempotency.request_fingerprint.as_slice())
            .fetch_one(&mut *tx).await.map_err(db)?;
            let attempt = attempt_record(&row)?.public;
            audit(&mut tx, &authority, "codex_credential.device_start").await?;
            tx.commit().await.map_err(db)?;
            Ok(DeviceAdmission {
                attempt,
                started: true,
            })
        })
    }

    fn device_attempt(
        &self,
        authority: ConnectionAuthority,
        id: Option<ConnectionOperationId>,
    ) -> BoxFuture<'_, Result<Option<DeviceAttempt>, Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let mut row = load_attempt(&mut tx, &authority, id).await?;
            if let Some(row) = row.as_mut() {
                reclaim(&mut tx, &authority, row).await?;
            }
            if administrator(&authority) {
                audit(&mut tx, &authority, "codex_credential.admin_device_read").await?;
            }
            tx.commit().await.map_err(db)?;
            Ok(row.map(|row| row.public))
        })
    }

    fn publish_device_challenge(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
        challenge: EncryptedCredential,
    ) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            owned_attempt(&mut tx, &authority, lease).await?;
            admit_credential_write(&mut tx, &challenge.key_version).await?;
            let updated = sqlx::query(
                "UPDATE linex.codex_device_attempts SET state = 'awaiting_user',
                    algorithm = $4, key_version = $5, nonce = $6, ciphertext = $7
                 WHERE organization_id = $1 AND id = $2 AND lease_owner = $3 AND state = 'starting'
                    AND lease_until > clock_timestamp() AND expires_at > clock_timestamp()",
            )
            .bind(authority.organization_id()?.as_uuid())
            .bind(lease.attempt.as_uuid())
            .bind(lease.owner.as_uuid())
            .bind(&challenge.algorithm)
            .bind(&challenge.key_version)
            .bind(&challenge.nonce)
            .bind(&challenge.ciphertext)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            if updated.rows_affected() != 1 {
                return Err(Failure::InvalidTransition);
            }
            tx.commit().await.map_err(db)
        })
    }

    fn renew_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
    ) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let updated = sqlx::query(
                "UPDATE linex.codex_device_attempts SET lease_until = LEAST(expires_at, clock_timestamp() + $4 * interval '1 second')
                 WHERE organization_id = $1 AND id = $2 AND lease_owner = $3
                    AND state IN ('starting', 'awaiting_user')
                    AND lease_until > clock_timestamp() AND expires_at > clock_timestamp()",
            )
            .bind(authority.organization_id()?.as_uuid()).bind(lease.attempt.as_uuid()).bind(lease.owner.as_uuid())
            .bind(DEVICE_LEASE_SECONDS).execute(&mut *tx).await.map_err(db)?;
            if updated.rows_affected() != 1 {
                return Err(Failure::InvalidTransition);
            }
            tx.commit().await.map_err(db)
        })
    }

    fn finish_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
        result: Result<CredentialCandidate, DeviceFailure>,
    ) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let mut tx = begin_authorized(self, &authority).await?;
            let org = authority.organization_id()?;
            let row = owned_attempt(&mut tx, &authority, lease).await?;
            let (state, error, version) = match result {
                Ok(candidate) => {
                    if row.public.state != DeviceState::AwaitingUser
                        || candidate.metadata.kind() != CodexCredentialKind::ChatGpt
                    {
                        return Err(Failure::InvalidTransition);
                    }
                    if head(&mut tx, org).await?.revision == row.expected_revision {
                        activate(&mut tx, &authority, row.expected_revision, &candidate).await?;
                        (
                            DeviceState::Connected,
                            None,
                            Some(candidate.version.as_uuid()),
                        )
                    } else {
                        let failure = DeviceFailure::RevisionConflict;
                        (failure.state(), Some(failure.code()), None)
                    }
                }
                Err(failure) => (failure.state(), Some(failure.code()), None),
            };
            let updated = sqlx::query(
                "UPDATE linex.codex_device_attempts SET state = $4, error_code = $5,
                    finished_at = clock_timestamp(), active_version_id = $6,
                    algorithm = NULL, key_version = NULL, nonce = NULL, ciphertext = NULL
                 WHERE organization_id = $1 AND id = $2 AND lease_owner = $3
                    AND state IN ('starting', 'awaiting_user')
                    AND lease_until > clock_timestamp() AND expires_at > clock_timestamp()",
            )
            .bind(org.as_uuid())
            .bind(lease.attempt.as_uuid())
            .bind(lease.owner.as_uuid())
            .bind(state.as_str())
            .bind(error)
            .bind(version)
            .execute(&mut *tx)
            .await
            .map_err(db)?;
            if updated.rows_affected() != 1 {
                return Err(Failure::InvalidTransition);
            }
            let action = match state {
                DeviceState::Connected => "codex_credential.device_connected",
                DeviceState::RestartRequired => "codex_credential.device_restart_required",
                _ => "codex_credential.device_failed",
            };
            audit(&mut tx, &authority, action).await?;
            tx.commit().await.map_err(db)
        })
    }

    fn reject_revoked_device_attempt(
        &self,
        authority: ConnectionAuthority,
        lease: DeviceLease,
    ) -> BoxFuture<'_, Result<(), Failure>> {
        Box::pin(async move {
            let org = authority.organization_id()?;
            let mut tx = begin_codex_device_cleanup(
                &self.pool,
                org,
                authority.actor(),
                authority.correlation_id(),
                lease,
            )
            .await
            .map_err(context_error)?;
            let Some(mut row) = load_attempt(&mut tx, &authority, Some(lease.attempt)).await?
            else {
                return Ok(());
            };
            reclaim(&mut tx, &authority, &mut row).await?;
            if row.public.state.is_pending() && row.owner == lease.owner {
                let denied = DeviceFailure::Forbidden;
                let updated = sqlx::query(
                    "UPDATE linex.codex_device_attempts
                     SET state = $4, error_code = $5, finished_at = clock_timestamp(),
                         algorithm = NULL, key_version = NULL, nonce = NULL, ciphertext = NULL
                     WHERE organization_id = $1 AND id = $2 AND lease_owner = $3
                         AND state IN ('starting', 'awaiting_user')",
                )
                .bind(org.as_uuid())
                .bind(lease.attempt.as_uuid())
                .bind(lease.owner.as_uuid())
                .bind(denied.state().as_str())
                .bind(denied.code())
                .execute(&mut *tx)
                .await
                .map_err(db)?;
                if updated.rows_affected() != 1 {
                    return Err(Failure::InvalidTransition);
                }
                audit(&mut tx, &authority, "codex_credential.device_forbidden").await?;
            }
            tx.commit().await.map_err(db)
        })
    }
}
