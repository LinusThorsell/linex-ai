//! PostgreSQL-backed one-time OAuth attempts and safe completion results.

use linex_application::{
    AuthFailure, BoxFuture, OAuthAttemptClaim, OAuthAttemptCreate, OAuthAttemptStore,
    OAuthCallbackFinalizer, OAuthCompletion, OAuthCompletionOutcome, OAuthCompletionStore,
    OAuthFailureFinalization, OAuthLoginFinalization, ProtocolSecret, RetryAfterSeconds,
    SessionRecord,
};
use linex_domain::{CorrelationId, OAuthAttemptId, UtcTimestamp};
use sqlx::Row;

use crate::{
    PostgresPersistence,
    context::{IdentityOperation, begin_identity},
};

fn unavailable() -> AuthFailure {
    AuthFailure::PersistenceUnavailable
}

fn outcome_text(outcome: OAuthCompletionOutcome) -> &'static str {
    match outcome {
        OAuthCompletionOutcome::Authenticated => "authenticated",
        OAuthCompletionOutcome::InvalidFlow => "invalid_flow",
        OAuthCompletionOutcome::ProviderDenied => "provider_denied",
        OAuthCompletionOutcome::EmailVerificationRequired => "email_verification_required",
        OAuthCompletionOutcome::AccountSuspended => "account_suspended",
        OAuthCompletionOutcome::InvalidScope => "invalid_scope",
        OAuthCompletionOutcome::ProviderUnavailable => "provider_unavailable",
        OAuthCompletionOutcome::RateLimited(_) => "rate_limited",
    }
}

fn retry_after_value(outcome: OAuthCompletionOutcome) -> Option<i32> {
    match outcome {
        OAuthCompletionOutcome::RateLimited(value) => i32::try_from(value.get()).ok(),
        _ => None,
    }
}

fn parse_outcome(
    value: &str,
    retry_after_seconds: Option<i32>,
) -> Result<OAuthCompletionOutcome, AuthFailure> {
    match value {
        "authenticated" => Ok(OAuthCompletionOutcome::Authenticated),
        "invalid_flow" => Ok(OAuthCompletionOutcome::InvalidFlow),
        "provider_denied" => Ok(OAuthCompletionOutcome::ProviderDenied),
        "email_verification_required" => Ok(OAuthCompletionOutcome::EmailVerificationRequired),
        "account_suspended" => Ok(OAuthCompletionOutcome::AccountSuspended),
        "invalid_scope" => Ok(OAuthCompletionOutcome::InvalidScope),
        "provider_unavailable" => Ok(OAuthCompletionOutcome::ProviderUnavailable),
        "rate_limited" => {
            let seconds = retry_after_seconds
                .and_then(|value| u32::try_from(value).ok())
                .ok_or(AuthFailure::Internal)?;
            Ok(OAuthCompletionOutcome::RateLimited(RetryAfterSeconds::new(
                seconds,
            )?))
        }
        _ => Err(AuthFailure::Internal),
    }
}

fn finalized_session_record(
    row: &sqlx::postgres::PgRow,
    finalization: &OAuthLoginFinalization,
) -> Result<SessionRecord, AuthFailure> {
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
    let cookie_max_age_seconds: i64 = row
        .try_get("cookie_max_age_seconds")
        .map_err(|_| AuthFailure::Internal)?;
    Ok(SessionRecord {
        id: finalization.session_id,
        user_id: finalization.user_id,
        inactivity_expires_at,
        absolute_expires_at,
        cookie_max_age_seconds: u64::try_from(cookie_max_age_seconds)
            .map_err(|_| AuthFailure::Internal)?,
    })
}

impl OAuthAttemptStore for PostgresPersistence {
    fn create(
        &self,
        attempt: OAuthAttemptCreate,
    ) -> BoxFuture<'_, Result<UtcTimestamp, AuthFailure>> {
        Box::pin(async move {
            let verifier = attempt.pkce_verifier.expose_text()?;
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            sqlx::query(
                "DELETE FROM linex.oauth_authorization_attempts WHERE id IN (\
                    SELECT id FROM linex.oauth_authorization_attempts \
                    WHERE expires_at <= transaction_timestamp() LIMIT 1000\
                 )",
            )
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let expires_at: time::OffsetDateTime = sqlx::query_scalar(
                "INSERT INTO linex.oauth_authorization_attempts (\
                    id, state_hash, browser_binding_hash, pkce_verifier, status, created_at, expires_at\
                 ) VALUES ($1, $2, $3, $4, 'pending', transaction_timestamp(), \
                    transaction_timestamp() + interval '10 minutes') \
                 RETURNING expires_at",
            )
            .bind(attempt.id.as_uuid())
            .bind(attempt.state_hash.as_slice())
            .bind(attempt.browser_binding_hash.as_slice())
            .bind(verifier)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            transaction.commit().await.map_err(|_| unavailable())?;
            UtcTimestamp::from_offset_datetime(expires_at).map_err(|_| AuthFailure::Internal)
        })
    }

    fn claim(
        &self,
        state_hash: [u8; 32],
        browser_binding_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthAttemptClaim, AuthFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            let row = sqlx::query(
                "WITH candidate AS (\
                    SELECT id, pkce_verifier FROM linex.oauth_authorization_attempts \
                    WHERE state_hash = $1 AND browser_binding_hash = $2 \
                      AND status = 'pending' AND expires_at > transaction_timestamp() \
                    FOR UPDATE SKIP LOCKED\
                 ), claimed AS (\
                    UPDATE linex.oauth_authorization_attempts attempt \
                    SET status = 'processing', state_hash = NULL, browser_binding_hash = NULL, \
                        pkce_verifier = NULL, claimed_at = transaction_timestamp() \
                    FROM candidate WHERE attempt.id = candidate.id \
                    RETURNING attempt.id, candidate.pkce_verifier\
                 ) SELECT id, pkce_verifier FROM claimed",
            )
            .bind(state_hash.as_slice())
            .bind(browser_binding_hash.as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(AuthFailure::InvalidFlow)?;
            let id =
                OAuthAttemptId::from_uuid(row.try_get("id").map_err(|_| AuthFailure::Internal)?)
                    .map_err(|_| AuthFailure::Internal)?;
            let verifier: String = row
                .try_get("pkce_verifier")
                .map_err(|_| AuthFailure::Internal)?;
            let claim = OAuthAttemptClaim {
                id,
                pkce_verifier: ProtocolSecret::new(verifier.into_bytes()),
            };
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(claim)
        })
    }
}

impl OAuthCompletionStore for PostgresPersistence {
    fn create(
        &self,
        verifier_hash: [u8; 32],
        outcome: OAuthCompletionOutcome,
        request_id: CorrelationId,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            sqlx::query(
                "DELETE FROM linex.oauth_completion_results WHERE completion_hash IN (\
                    SELECT completion_hash FROM linex.oauth_completion_results \
                    WHERE expires_at <= transaction_timestamp() LIMIT 1000\
                 )",
            )
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            sqlx::query(
                "INSERT INTO linex.oauth_completion_results (\
                    completion_hash, outcome, request_id, retry_after_seconds, created_at, expires_at\
                 ) VALUES ($1, $2, $3, $4, transaction_timestamp(), \
                    transaction_timestamp() + interval '5 minutes')",
            )
            .bind(verifier_hash.as_slice())
            .bind(outcome_text(outcome))
            .bind(request_id.as_uuid())
            .bind(retry_after_value(outcome))
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }

    fn consume(
        &self,
        verifier_hash: [u8; 32],
    ) -> BoxFuture<'_, Result<OAuthCompletion, AuthFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            let row = sqlx::query(
                "UPDATE linex.oauth_completion_results \
                 SET consumed_at = transaction_timestamp() \
                 WHERE completion_hash = $1 AND consumed_at IS NULL \
                   AND expires_at > transaction_timestamp() \
                 RETURNING outcome, request_id, retry_after_seconds",
            )
            .bind(verifier_hash.as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(AuthFailure::InvalidFlow)?;
            let outcome = parse_outcome(
                row.try_get("outcome").map_err(|_| AuthFailure::Internal)?,
                row.try_get("retry_after_seconds")
                    .map_err(|_| AuthFailure::Internal)?,
            )?;
            let request_id = CorrelationId::from_uuid(
                row.try_get("request_id")
                    .map_err(|_| AuthFailure::Internal)?,
            )
            .map_err(|_| AuthFailure::Internal)?;
            let completion = OAuthCompletion {
                outcome,
                request_id,
            };
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(completion)
        })
    }
}

impl OAuthCallbackFinalizer for PostgresPersistence {
    #[allow(
        clippy::too_many_lines,
        reason = "OAuth completion and active-user session handoff must remain one atomic transaction"
    )]
    fn finalize_login(
        &self,
        finalization: OAuthLoginFinalization,
    ) -> BoxFuture<'_, Result<SessionRecord, AuthFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            let user_exists: bool = sqlx::query_scalar("SELECT linex.lock_session_user($1)")
                .bind(finalization.user_id.as_uuid())
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            if !user_exists {
                return Err(AuthFailure::Internal);
            }
            let active: bool = sqlx::query_scalar(
                "SELECT lifecycle_state = 'active' FROM linex.users WHERE id = $1",
            )
            .bind(finalization.user_id.as_uuid())
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            if !active {
                let affected = sqlx::query(
                    "UPDATE linex.oauth_authorization_attempts \
                     SET status = 'failed', completed_at = transaction_timestamp(), \
                         failure_code = 'account_suspended' \
                     WHERE id = $1 AND status = 'processing'",
                )
                .bind(finalization.attempt_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?
                .rows_affected();
                if affected != 1 {
                    return Err(AuthFailure::InvalidFlow);
                }
                sqlx::query(
                    "INSERT INTO linex.oauth_completion_results (\
                        completion_hash, outcome, request_id, retry_after_seconds, created_at, expires_at\
                     ) VALUES ($1, 'account_suspended', $2, NULL, transaction_timestamp(), \
                        transaction_timestamp() + interval '5 minutes')",
                )
                .bind(finalization.completion_verifier_hash.as_slice())
                .bind(finalization.request_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
                transaction.commit().await.map_err(|_| unavailable())?;
                return Err(AuthFailure::AccountSuspended);
            }
            let affected = sqlx::query(
                "UPDATE linex.oauth_authorization_attempts \
                 SET status = 'succeeded', completed_at = transaction_timestamp(), user_id = $2 \
                 WHERE id = $1 AND status = 'processing'",
            )
            .bind(finalization.attempt_id.as_uuid())
            .bind(finalization.user_id.as_uuid())
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .rows_affected();
            if affected != 1 {
                return Err(AuthFailure::InvalidFlow);
            }
            sqlx::query_scalar::<_, i32>("SELECT linex.purge_expired_sessions(1000)")
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            let inactivity_seconds =
                i32::try_from(self.session_policy.inactivity_timeout.as_secs())
                    .map_err(|_| AuthFailure::Internal)?;
            let absolute_seconds = i64::try_from(self.session_policy.absolute_lifetime.as_secs())
                .map_err(|_| AuthFailure::Internal)?;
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
            .bind(finalization.session_id.as_uuid())
            .bind(finalization.user_id.as_uuid())
            .bind(finalization.session_verifier_hash.expose().as_slice())
            .bind(inactivity_seconds)
            .bind(absolute_seconds)
            .bind(finalization.session_csrf_token.expose())
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            if let Some(previous) = finalization.previous_session_verifier_hash {
                sqlx::query(
                    "UPDATE linex.sessions \
                     SET revoked_at = transaction_timestamp(), revocation_reason = 'rotation', \
                         replaced_by_session_id = $2 \
                     WHERE verifier_hash = $1 AND revoked_at IS NULL",
                )
                .bind(previous.expose().as_slice())
                .bind(finalization.session_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            }
            let session = finalized_session_record(&row, &finalization)?;
            sqlx::query(
                "DELETE FROM linex.oauth_completion_results WHERE completion_hash IN (\
                    SELECT completion_hash FROM linex.oauth_completion_results \
                    WHERE expires_at <= transaction_timestamp() LIMIT 1000\
                 )",
            )
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            sqlx::query(
                "INSERT INTO linex.oauth_completion_results (\
                    completion_hash, outcome, request_id, retry_after_seconds, created_at, expires_at\
                 ) VALUES ($1, 'authenticated', $2, NULL, transaction_timestamp(), \
                    transaction_timestamp() + interval '5 minutes')",
            )
            .bind(finalization.completion_verifier_hash.as_slice())
            .bind(finalization.request_id.as_uuid())
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(session)
        })
    }

    fn finalize_failure(
        &self,
        finalization: OAuthFailureFinalization,
    ) -> BoxFuture<'_, Result<(), AuthFailure>> {
        Box::pin(async move {
            if finalization.outcome == OAuthCompletionOutcome::Authenticated {
                return Err(AuthFailure::Internal);
            }
            let mut transaction = begin_identity(&self.pool, IdentityOperation::OauthProtocol)
                .await
                .map_err(|_| unavailable())?;
            let affected = sqlx::query(
                "UPDATE linex.oauth_authorization_attempts \
                 SET status = 'failed', completed_at = transaction_timestamp(), failure_code = $2 \
                 WHERE id = $1 AND status = 'processing'",
            )
            .bind(finalization.attempt_id.as_uuid())
            .bind(outcome_text(finalization.outcome))
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .rows_affected();
            if affected != 1 {
                return Err(AuthFailure::InvalidFlow);
            }
            sqlx::query(
                "DELETE FROM linex.oauth_completion_results WHERE completion_hash IN (\
                    SELECT completion_hash FROM linex.oauth_completion_results \
                    WHERE expires_at <= transaction_timestamp() LIMIT 1000\
                 )",
            )
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            sqlx::query(
                "INSERT INTO linex.oauth_completion_results (\
                    completion_hash, outcome, request_id, retry_after_seconds, created_at, expires_at\
                 ) VALUES ($1, $2, $3, $4, transaction_timestamp(), \
                    transaction_timestamp() + interval '5 minutes')",
            )
            .bind(finalization.completion_verifier_hash.as_slice())
            .bind(outcome_text(finalization.outcome))
            .bind(finalization.request_id.as_uuid())
            .bind(retry_after_value(finalization.outcome))
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }
}
