//! Authoritative opaque browser-session lifecycle operations.

use linex_application::{
    AuthenticatedSession, BoxFuture, CleanupBatchSize, CsrfToken, CurrentSessionInvalidator,
    SessionAuthenticator, SessionCleanupDecision, SessionCleanupFacts, SessionCleanupRevocation,
    SessionFailure, SessionIssue, SessionIssuer, SessionRecord, SessionRevocationReason,
    SessionRotation, SessionRotator, UserSessionInvalidator, decide_session_cleanup,
};
use linex_domain::{SessionId, UserId, UserState, UtcTimestamp};
use sqlx::{Postgres, Row, Transaction};

use crate::{
    PostgresPersistence,
    context::{IdentityOperation, begin_identity, lock_user_state},
};

const MAX_REPLACEMENT_CHAIN: usize = 32;

const LOCK_SESSION_CLEANUP_CANDIDATES_SQL: &str = "SELECT id, \
    revoked_at IS NOT NULL AS revoked, revocation_reason, \
    inactivity_expires_at <= transaction_timestamp() AS inactivity_deadline_reached, \
    absolute_expires_at <= transaction_timestamp() AS absolute_deadline_reached \
    FROM linex.sessions \
    WHERE $1::integer BETWEEN 1 AND 1000 \
      AND (revoked_at IS NOT NULL \
        OR inactivity_expires_at <= transaction_timestamp() \
        OR absolute_expires_at <= transaction_timestamp()) \
    ORDER BY LEAST(inactivity_expires_at, absolute_expires_at), id \
    LIMIT $1 FOR UPDATE SKIP LOCKED";

fn unavailable() -> SessionFailure {
    SessionFailure::Unavailable
}

fn timestamp(row: &sqlx::postgres::PgRow, name: &str) -> Result<UtcTimestamp, SessionFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(name).map_err(|_| SessionFailure::Internal)?)
        .map_err(|_| SessionFailure::Internal)
}

fn session_record(
    row: &sqlx::postgres::PgRow,
    id: SessionId,
    user_id: UserId,
) -> Result<SessionRecord, SessionFailure> {
    let cookie_max_age: i64 = row
        .try_get("cookie_max_age_seconds")
        .map_err(|_| SessionFailure::Internal)?;
    Ok(SessionRecord {
        id,
        user_id,
        inactivity_expires_at: timestamp(row, "inactivity_expires_at")?,
        absolute_expires_at: timestamp(row, "absolute_expires_at")?,
        cookie_max_age_seconds: u64::try_from(cookie_max_age)
            .map_err(|_| SessionFailure::Internal)?,
    })
}

pub(crate) async fn lock_user(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(), SessionFailure> {
    if lock_user_state(transaction, user_id)
        .await
        .map_err(|_| unavailable())?
        .is_none()
    {
        return Err(SessionFailure::Invalid);
    }
    Ok(())
}

async fn require_active_user(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(), SessionFailure> {
    if lock_user_state(transaction, user_id)
        .await
        .map_err(|_| unavailable())?
        != Some(UserState::Active)
    {
        return Err(SessionFailure::Invalid);
    }
    Ok(())
}

pub(crate) async fn purge_expired_sessions_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    batch_size: CleanupBatchSize,
) -> Result<u64, SessionFailure> {
    purge_expired_sessions_with_limit(transaction, batch_size.get()).await
}

async fn purge_expired_sessions_with_limit(
    transaction: &mut Transaction<'_, Postgres>,
    batch_size: i32,
) -> Result<u64, SessionFailure> {
    let rows = sqlx::query(LOCK_SESSION_CLEANUP_CANDIDATES_SQL)
        .bind(batch_size)
        .fetch_all(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    let mut eligible = Vec::with_capacity(rows.len());
    for row in rows {
        let revoked: bool = row
            .try_get("revoked")
            .map_err(|_| SessionFailure::Internal)?;
        let reason = match row
            .try_get::<Option<String>, _>("revocation_reason")
            .map_err(|_| SessionFailure::Internal)?
            .as_deref()
        {
            None => None,
            Some("current_logout") => Some(SessionRevocationReason::CurrentLogout),
            Some("rotation") => Some(SessionRevocationReason::Rotation),
            Some("user_wide") => Some(SessionRevocationReason::UserWide),
            Some("schema_upgrade") => Some(SessionRevocationReason::SchemaUpgrade),
            Some(_) => return Err(SessionFailure::Internal),
        };
        if revoked != reason.is_some() {
            return Err(SessionFailure::Internal);
        }
        let facts = SessionCleanupFacts {
            revocation: SessionCleanupRevocation::from_reason(reason),
            inactivity_deadline_reached: row
                .try_get("inactivity_deadline_reached")
                .map_err(|_| SessionFailure::Internal)?,
            absolute_deadline_reached: row
                .try_get("absolute_deadline_reached")
                .map_err(|_| SessionFailure::Internal)?,
        };
        if decide_session_cleanup(facts) == SessionCleanupDecision::Delete {
            eligible.push(
                row.try_get::<uuid::Uuid, _>("id")
                    .map_err(|_| SessionFailure::Internal)?,
            );
        }
    }
    if eligible.is_empty() {
        return Ok(0);
    }
    let deleted = sqlx::query("DELETE FROM linex.sessions WHERE id = ANY($1)")
        .bind(&eligible)
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .rows_affected();
    if deleted != u64::try_from(eligible.len()).map_err(|_| SessionFailure::Internal)? {
        return Err(SessionFailure::Internal);
    }
    Ok(deleted)
}

#[cfg(test)]
pub(crate) async fn purge_expired_sessions_with_raw_limit_for_test(
    transaction: &mut Transaction<'_, Postgres>,
    batch_size: i32,
) -> Result<u64, SessionFailure> {
    purge_expired_sessions_with_limit(transaction, batch_size).await
}

async fn sample_revocation_time(
    transaction: &mut Transaction<'_, Postgres>,
) -> Result<time::OffsetDateTime, SessionFailure> {
    sqlx::query_scalar("SELECT clock_timestamp()")
        .fetch_one(&mut **transaction)
        .await
        .map_err(|_| unavailable())
}

/// Transaction-compatible seam for M2.3 user suspension and later security
/// workflows. The caller remains inside this adapter and never receives a raw
/// pool or transaction.
pub(crate) async fn revoke_all_for_user_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
    reason: SessionRevocationReason,
) -> Result<u64, SessionFailure> {
    lock_user(transaction, user_id).await?;
    let revoked_at = sample_revocation_time(transaction).await?;
    let result = sqlx::query(
        "UPDATE linex.sessions \
         SET revoked_at = $3, revocation_reason = $2 \
         WHERE user_id = $1 AND revoked_at IS NULL",
    )
    .bind(user_id.as_uuid())
    .bind(reason.as_str())
    .bind(revoked_at)
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(result.rows_affected())
}

/// Transaction-owned implementation used by the public current-session port
/// and deterministic lock-order verification inside this adapter.
pub(crate) async fn revoke_current_in_transaction(
    transaction: &mut Transaction<'_, Postgres>,
    session_id: SessionId,
) -> Result<(), SessionFailure> {
    let mut current = session_id;
    for _ in 0..MAX_REPLACEMENT_CHAIN {
        let replacement = sqlx::query_scalar::<_, Option<uuid::Uuid>>(
            "SELECT replaced_by_session_id \
             FROM linex.sessions WHERE id = $1 FOR UPDATE",
        )
        .bind(current.as_uuid())
        .fetch_optional(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .ok_or(SessionFailure::Invalid)?;
        if let Some(replacement) = replacement {
            current = SessionId::from_uuid(replacement).map_err(|_| SessionFailure::Internal)?;
            continue;
        }

        let revoked_at = sample_revocation_time(transaction).await?;
        let affected = sqlx::query(
            "UPDATE linex.sessions \
             SET revoked_at = $2, revocation_reason = 'current_logout' \
             WHERE id = $1 AND revoked_at IS NULL \
                AND inactivity_expires_at > $2 \
                AND absolute_expires_at > $2",
        )
        .bind(current.as_uuid())
        .bind(revoked_at)
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .rows_affected();
        if affected != 1 {
            return Err(SessionFailure::Invalid);
        }
        return Ok(());
    }
    Err(SessionFailure::Internal)
}

impl SessionIssuer for PostgresPersistence {
    fn issue(&self, issue: SessionIssue) -> BoxFuture<'_, Result<SessionRecord, SessionFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::SessionProtocol)
                .await
                .map_err(|_| unavailable())?;
            require_active_user(&mut transaction, issue.user_id).await?;
            purge_expired_sessions_in_transaction(&mut transaction, CleanupBatchSize::STANDARD)
                .await?;
            let inactivity_seconds =
                i32::try_from(self.session_policy.inactivity_timeout.as_secs())
                    .map_err(|_| SessionFailure::Internal)?;
            let absolute_seconds = i64::try_from(self.session_policy.absolute_lifetime.as_secs())
                .map_err(|_| SessionFailure::Internal)?;
            let row = sqlx::query(
                "INSERT INTO linex.sessions (\
                    id, user_id, verifier_hash, created_at, last_seen_at, \
                    inactivity_expires_at, absolute_expires_at, \
                    inactivity_timeout_seconds, csrf_token\
                 ) VALUES ($1, $2, $3, transaction_timestamp(), transaction_timestamp(), \
                    transaction_timestamp() + make_interval(secs => $4), \
                    transaction_timestamp() + make_interval(secs => $5), $4, $6) \
                 RETURNING inactivity_expires_at, absolute_expires_at, \
                    GREATEST(0, EXTRACT(EPOCH FROM \
                        (absolute_expires_at - transaction_timestamp()))::bigint) \
                        AS cookie_max_age_seconds",
            )
            .bind(issue.id.as_uuid())
            .bind(issue.user_id.as_uuid())
            .bind(issue.verifier_hash.expose().as_slice())
            .bind(inactivity_seconds)
            .bind(absolute_seconds)
            .bind(issue.csrf_token.expose())
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let record = session_record(&row, issue.id, issue.user_id)?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(record)
        })
    }
}

impl SessionAuthenticator for PostgresPersistence {
    fn authenticate_and_renew(
        &self,
        verifier_hash: linex_application::SessionVerifierHash,
    ) -> BoxFuture<'_, Result<AuthenticatedSession, SessionFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::SessionProtocol)
                .await
                .map_err(|_| unavailable())?;
            let user_id = sqlx::query_scalar::<_, uuid::Uuid>(
                "SELECT user_id FROM linex.sessions WHERE verifier_hash = $1",
            )
            .bind(verifier_hash.expose().as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(SessionFailure::Invalid)
            .and_then(|value| UserId::from_uuid(value).map_err(|_| SessionFailure::Internal))?;
            require_active_user(&mut transaction, user_id).await?;
            let row = sqlx::query(
                "SELECT id, user_id, inactivity_expires_at, absolute_expires_at, csrf_token, \
                    revoked_at IS NULL \
                        AND inactivity_expires_at > transaction_timestamp() \
                        AND absolute_expires_at > transaction_timestamp() \
                        AND inactivity_timeout_seconds IS NOT NULL \
                        AND csrf_token IS NOT NULL AS active, \
                    transaction_timestamp() >= last_seen_at + LEAST(\
                        interval '24 hours', \
                        make_interval(secs => inactivity_timeout_seconds) \
                            / 4::double precision\
                    ) AS renewal_due \
                 FROM linex.sessions WHERE verifier_hash = $1 FOR UPDATE",
            )
            .bind(verifier_hash.expose().as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(SessionFailure::Invalid)?;
            let active: bool = row
                .try_get("active")
                .map_err(|_| SessionFailure::Internal)?;
            if !active {
                return Err(SessionFailure::Invalid);
            }

            let id = SessionId::from_uuid(row.try_get("id").map_err(|_| SessionFailure::Internal)?)
                .map_err(|_| SessionFailure::Internal)?;
            let locked_user_id = UserId::from_uuid(
                row.try_get("user_id")
                    .map_err(|_| SessionFailure::Internal)?,
            )
            .map_err(|_| SessionFailure::Internal)?;
            if locked_user_id != user_id {
                return Err(SessionFailure::Internal);
            }
            let renewal_due: bool = row
                .try_get("renewal_due")
                .map_err(|_| SessionFailure::Internal)?;
            let (inactivity_expires_at, absolute_expires_at) = if renewal_due {
                let renewed = sqlx::query(
                    "UPDATE linex.sessions \
                     SET last_seen_at = transaction_timestamp(), \
                         inactivity_expires_at = LEAST(\
                            transaction_timestamp() \
                                + make_interval(secs => inactivity_timeout_seconds), \
                            absolute_expires_at\
                         ) \
                     WHERE id = $1 AND revoked_at IS NULL \
                        AND inactivity_expires_at > transaction_timestamp() \
                        AND absolute_expires_at > transaction_timestamp() \
                     RETURNING inactivity_expires_at, absolute_expires_at",
                )
                .bind(id.as_uuid())
                .fetch_optional(&mut *transaction)
                .await
                .map_err(|_| unavailable())?
                .ok_or(SessionFailure::Invalid)?;
                (
                    timestamp(&renewed, "inactivity_expires_at")?,
                    timestamp(&renewed, "absolute_expires_at")?,
                )
            } else {
                (
                    timestamp(&row, "inactivity_expires_at")?,
                    timestamp(&row, "absolute_expires_at")?,
                )
            };
            let csrf_token = CsrfToken::from_bytes(
                row.try_get("csrf_token")
                    .map_err(|_| SessionFailure::Internal)?,
            )?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(AuthenticatedSession {
                id,
                user_id,
                inactivity_expires_at,
                absolute_expires_at,
                csrf_token,
                renewed: renewal_due,
            })
        })
    }
}

impl CurrentSessionInvalidator for PostgresPersistence {
    fn revoke_current(&self, session_id: SessionId) -> BoxFuture<'_, Result<(), SessionFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::SessionProtocol)
                .await
                .map_err(|_| unavailable())?;
            revoke_current_in_transaction(&mut transaction, session_id).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }
}

impl UserSessionInvalidator for PostgresPersistence {
    fn revoke_all_for_user(&self, user_id: UserId) -> BoxFuture<'_, Result<u64, SessionFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::SessionProtocol)
                .await
                .map_err(|_| unavailable())?;
            let count = revoke_all_for_user_in_transaction(
                &mut transaction,
                user_id,
                SessionRevocationReason::UserWide,
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(count)
        })
    }
}

impl SessionRotator for PostgresPersistence {
    fn rotate(
        &self,
        rotation: SessionRotation,
    ) -> BoxFuture<'_, Result<SessionRecord, SessionFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::SessionProtocol)
                .await
                .map_err(|_| unavailable())?;
            let user_id = sqlx::query_scalar::<_, uuid::Uuid>(
                "SELECT user_id FROM linex.sessions WHERE id = $1",
            )
            .bind(rotation.current_session_id.as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(SessionFailure::Invalid)
            .and_then(|value| UserId::from_uuid(value).map_err(|_| SessionFailure::Internal))?;
            require_active_user(&mut transaction, user_id).await?;
            let current = sqlx::query(
                "SELECT absolute_expires_at, inactivity_timeout_seconds, \
                    revoked_at IS NULL \
                        AND inactivity_expires_at > transaction_timestamp() \
                        AND absolute_expires_at > transaction_timestamp() \
                        AND inactivity_timeout_seconds IS NOT NULL \
                        AND csrf_token IS NOT NULL AS active \
                 FROM linex.sessions WHERE id = $1 AND user_id = $2 FOR UPDATE",
            )
            .bind(rotation.current_session_id.as_uuid())
            .bind(user_id.as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(SessionFailure::Invalid)?;
            if !current
                .try_get::<bool, _>("active")
                .map_err(|_| SessionFailure::Internal)?
            {
                return Err(SessionFailure::Invalid);
            }
            let inactivity_seconds: i32 = current
                .try_get("inactivity_timeout_seconds")
                .map_err(|_| SessionFailure::Internal)?;
            let absolute_expires_at: time::OffsetDateTime = current
                .try_get("absolute_expires_at")
                .map_err(|_| SessionFailure::Internal)?;
            let replacement = sqlx::query(
                "INSERT INTO linex.sessions (\
                    id, user_id, verifier_hash, created_at, last_seen_at, \
                    inactivity_expires_at, absolute_expires_at, \
                    inactivity_timeout_seconds, csrf_token\
                 ) VALUES ($1, $2, $3, transaction_timestamp(), transaction_timestamp(), \
                    LEAST(transaction_timestamp() + make_interval(secs => $4), $5), \
                    $5, $4, $6) \
                 RETURNING inactivity_expires_at, absolute_expires_at, \
                    GREATEST(0, EXTRACT(EPOCH FROM \
                        (absolute_expires_at - transaction_timestamp()))::bigint) \
                        AS cookie_max_age_seconds",
            )
            .bind(rotation.replacement_session_id.as_uuid())
            .bind(user_id.as_uuid())
            .bind(rotation.replacement_verifier_hash.expose().as_slice())
            .bind(inactivity_seconds)
            .bind(absolute_expires_at)
            .bind(rotation.replacement_csrf_token.expose())
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let affected = sqlx::query(
                "UPDATE linex.sessions \
                 SET revoked_at = transaction_timestamp(), revocation_reason = 'rotation', \
                     replaced_by_session_id = $2 \
                 WHERE id = $1 AND revoked_at IS NULL \
                    AND inactivity_expires_at > transaction_timestamp() \
                    AND absolute_expires_at > transaction_timestamp()",
            )
            .bind(rotation.current_session_id.as_uuid())
            .bind(rotation.replacement_session_id.as_uuid())
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .rows_affected();
            if affected != 1 {
                return Err(SessionFailure::Invalid);
            }
            let record = session_record(&replacement, rotation.replacement_session_id, user_id)?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(record)
        })
    }
}
