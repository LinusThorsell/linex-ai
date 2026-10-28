//! PostgreSQL-backed bounded pre-authentication rate limits.

use linex_application::{AuthFailure, BoxFuture, PreAuthRateLimiter, RetryAfterSeconds};

use crate::{
    PostgresPersistence,
    context::{IdentityOperation, begin_identity},
};

impl PreAuthRateLimiter for PostgresPersistence {
    fn check(&self, client_ip: &str, kind: &'static str) -> BoxFuture<'_, Result<(), AuthFailure>> {
        let client_ip = client_ip.to_owned();
        Box::pin(async move {
            let limit = match kind {
                "start" => 10_i32,
                "callback" => 30_i32,
                "github_webhook" => 600_i32,
                _ => return Err(AuthFailure::Internal),
            };
            let mut transaction = begin_identity(&self.pool, IdentityOperation::RateLimit)
                .await
                .map_err(|_| AuthFailure::PersistenceUnavailable)?;
            sqlx::query(
                "DELETE FROM linex.oauth_rate_limit_buckets WHERE ctid IN (\
                    SELECT ctid FROM linex.oauth_rate_limit_buckets \
                    WHERE expires_at <= transaction_timestamp() LIMIT 1000\
                 )",
            )
            .execute(&mut *transaction)
            .await
            .map_err(|_| AuthFailure::PersistenceUnavailable)?;
            let (count, retry_after): (i32, i32) = sqlx::query_as(
                "INSERT INTO linex.oauth_rate_limit_buckets (\
                    client_ip, kind, window_started_at, request_count, expires_at\
                 ) VALUES ($1::inet, $2, \
                    date_bin(interval '10 minutes', transaction_timestamp(), timestamptz '2000-01-01 00:00:00+00'), \
                    1, date_bin(interval '10 minutes', transaction_timestamp(), \
                        timestamptz '2000-01-01 00:00:00+00') + interval '10 minutes') \
                 ON CONFLICT (client_ip, kind, window_started_at) DO UPDATE \
                    SET request_count = linex.oauth_rate_limit_buckets.request_count + 1 \
                 RETURNING request_count, GREATEST(1, CEIL(EXTRACT(EPOCH FROM \
                     expires_at - transaction_timestamp())))::integer",
            )
            .bind(client_ip)
            .bind(kind)
            .fetch_one(&mut *transaction)
            .await
            .map_err(|_| AuthFailure::PersistenceUnavailable)?;
            if count > limit {
                transaction
                    .commit()
                    .await
                    .map_err(|_| AuthFailure::PersistenceUnavailable)?;
                let retry_after = u32::try_from(retry_after).map_err(|_| AuthFailure::Internal)?;
                return Err(AuthFailure::RateLimited(RetryAfterSeconds::new(
                    retry_after,
                )?));
            }
            transaction
                .commit()
                .await
                .map_err(|_| AuthFailure::PersistenceUnavailable)?;
            Ok(())
        })
    }
}
