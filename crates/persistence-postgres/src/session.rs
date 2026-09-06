//! Minimal final-format opaque human sessions for M2.1.

use linex_application::{AuthFailure, BoxFuture, SessionRecord, SessionStore};
use linex_domain::{SessionId, UserId, UtcTimestamp};
use sqlx::Row;

use crate::PostgresPersistence;

fn unavailable() -> AuthFailure {
    AuthFailure::PersistenceUnavailable
}

impl SessionStore for PostgresPersistence {
    fn issue(
        &self,
        id: SessionId,
        user_id: UserId,
        verifier_hash: [u8; 32],
        previous_verifier_hash: Option<[u8; 32]>,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>> {
        Box::pin(async move {
            let mut transaction = self.pool.begin().await.map_err(|_| unavailable())?;
            if let Some(previous) = previous_verifier_hash {
                sqlx::query(
                    "UPDATE linex.sessions SET revoked_at = transaction_timestamp() \
                     WHERE verifier_hash = $1 AND revoked_at IS NULL",
                )
                .bind(previous.as_slice())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            }
            sqlx::query_scalar::<_, i32>("SELECT linex.purge_expired_sessions(1000)")
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            let inactivity_seconds =
                i64::try_from(self.session_policy.inactivity_timeout.as_secs())
                    .map_err(|_| AuthFailure::Internal)?;
            let absolute_seconds = i64::try_from(self.session_policy.absolute_lifetime.as_secs())
                .map_err(|_| AuthFailure::Internal)?;
            let row = sqlx::query(
                "INSERT INTO linex.sessions (\
                    id, user_id, verifier_hash, created_at, last_seen_at, \
                    inactivity_expires_at, absolute_expires_at\
                 ) VALUES ($1, $2, $3, transaction_timestamp(), transaction_timestamp(), \
                    transaction_timestamp() + make_interval(secs => $4), \
                    transaction_timestamp() + make_interval(secs => $5)) \
                 RETURNING created_at, inactivity_expires_at, absolute_expires_at",
            )
            .bind(id.as_uuid())
            .bind(user_id.as_uuid())
            .bind(verifier_hash.as_slice())
            .bind(inactivity_seconds)
            .bind(absolute_seconds)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let inactivity_expires_at = UtcTimestamp::from_offset_datetime(
                row.try_get("inactivity_expires_at")
                    .map_err(|_| AuthFailure::Internal)?,
            )
            .map_err(|_| AuthFailure::Internal)?;
            let absolute_expires_at = UtcTimestamp::from_offset_datetime(
                row.try_get("absolute_expires_at")
                    .map_err(|_| AuthFailure::Internal)?,
            )
            .map_err(|_| AuthFailure::Internal)?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(SessionRecord {
                id,
                user_id,
                inactivity_expires_at,
                absolute_expires_at,
                revoked: false,
            })
        })
    }

    fn authenticate(
        &self,
        verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>> {
        Box::pin(async move {
            let row = sqlx::query(
                "SELECT id, user_id, inactivity_expires_at, absolute_expires_at, revoked_at \
                 FROM linex.sessions WHERE verifier_hash = $1 \
                   AND revoked_at IS NULL \
                   AND inactivity_expires_at > transaction_timestamp() \
                   AND absolute_expires_at > transaction_timestamp()",
            )
            .bind(verifier_hash.as_slice())
            .fetch_optional(&self.pool)
            .await
            .map_err(|_| unavailable())?
            .ok_or(AuthFailure::InvalidFlow)?;
            Ok(SessionRecord {
                id: SessionId::from_uuid(row.try_get("id").map_err(|_| AuthFailure::Internal)?)
                    .map_err(|_| AuthFailure::Internal)?,
                user_id: UserId::from_uuid(
                    row.try_get("user_id").map_err(|_| AuthFailure::Internal)?,
                )
                .map_err(|_| AuthFailure::Internal)?,
                inactivity_expires_at: UtcTimestamp::from_offset_datetime(
                    row.try_get("inactivity_expires_at")
                        .map_err(|_| AuthFailure::Internal)?,
                )
                .map_err(|_| AuthFailure::Internal)?,
                absolute_expires_at: UtcTimestamp::from_offset_datetime(
                    row.try_get("absolute_expires_at")
                        .map_err(|_| AuthFailure::Internal)?,
                )
                .map_err(|_| AuthFailure::Internal)?,
                revoked: false,
            })
        })
    }
}
