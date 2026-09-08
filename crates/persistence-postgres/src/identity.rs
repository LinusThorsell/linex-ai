//! Atomic GitHub numeric-identity resolution and verified-email snapshot replacement.

use linex_application::{
    AuthFailure, AuthenticatedIdentity, AuthenticatedIdentityRepository, AuthenticatedUserContext,
    BoxFuture, IdentityBootstrapRepository, NormalizedProviderIdentity,
};
use std::collections::BTreeSet;

use linex_domain::{DisplayName, GitHubLogin, UserId, VerifiedEmailStatus};
use sqlx::Row;

use crate::{
    PostgresPersistence,
    context::{IdentityOperation, begin_identity, begin_user_self},
};

fn unavailable() -> AuthFailure {
    AuthFailure::PersistenceUnavailable
}

fn status_text(status: VerifiedEmailStatus) -> &'static str {
    match status {
        VerifiedEmailStatus::Available => "available",
        VerifiedEmailStatus::Missing => "missing",
    }
}

fn parse_status(value: &str) -> Result<VerifiedEmailStatus, AuthFailure> {
    match value {
        "available" => Ok(VerifiedEmailStatus::Available),
        "missing" => Ok(VerifiedEmailStatus::Missing),
        _ => Err(AuthFailure::Internal),
    }
}

impl IdentityBootstrapRepository for PostgresPersistence {
    #[allow(
        clippy::too_many_lines,
        reason = "identity refresh and its sorted email-lock replacement must remain one transaction"
    )]
    fn resolve_and_refresh(
        &self,
        identity: NormalizedProviderIdentity,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        Box::pin(async move {
            let mut transaction = begin_identity(&self.pool, IdentityOperation::IdentityRefresh)
                .await
                .map_err(|_| unavailable())?;
            let lock_key = identity.github_user_id.get() ^ 0x4c49_4e45_584f_4155_i64;
            sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
                .bind(lock_key)
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;

            let existing: Option<uuid::Uuid> = sqlx::query_scalar(
                "SELECT user_id FROM linex.github_identities WHERE github_user_id = $1",
            )
            .bind(identity.github_user_id.get())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let user_id = existing.map_or_else(
                || Ok::<_, AuthFailure>(UserId::generate()),
                |id| UserId::from_uuid(id).map_err(|_| AuthFailure::Internal),
            )?;

            let old_emails = if existing.is_some() {
                sqlx::query_scalar::<_, String>(
                    "SELECT normalized_email FROM linex.github_verified_emails \
                     WHERE user_id = $1 ORDER BY normalized_email",
                )
                .bind(user_id.as_uuid())
                .fetch_all(&mut *transaction)
                .await
                .map_err(|_| unavailable())?
            } else {
                Vec::new()
            };
            let email_locks = old_emails
                .into_iter()
                .chain(
                    identity
                        .verified_emails
                        .emails()
                        .iter()
                        .map(|email| email.normalized().to_owned()),
                )
                .collect::<BTreeSet<_>>();
            for normalized in email_locks {
                sqlx::query(
                    "SELECT pg_catalog.pg_advisory_xact_lock(\
                        pg_catalog.hashtextextended($1, 5497007652289077581))",
                )
                .bind(normalized)
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            }

            if existing.is_none() {
                sqlx::query(
                    "INSERT INTO linex.users (\
                        id, created_at, lifecycle_state, revision, updated_at\
                     ) VALUES (\
                        $1, transaction_timestamp(), 'active', 1, transaction_timestamp()\
                     )",
                )
                .bind(user_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
                sqlx::query(
                    "INSERT INTO linex.github_identities (\
                        user_id, github_user_id, login, display_name, verified_email_status, \
                        created_at, profile_refreshed_at, email_snapshot_refreshed_at\
                     ) VALUES ($1, $2, $3, $4, $5, transaction_timestamp(), \
                        transaction_timestamp(), transaction_timestamp())",
                )
                .bind(user_id.as_uuid())
                .bind(identity.github_user_id.get())
                .bind(identity.login.as_str())
                .bind(identity.display_name.as_ref().map(DisplayName::as_str))
                .bind(status_text(identity.verified_emails.status()))
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            } else {
                sqlx::query(
                    "UPDATE linex.github_identities SET login = $2, display_name = $3, \
                        verified_email_status = $4, profile_refreshed_at = statement_timestamp(), \
                        email_snapshot_refreshed_at = statement_timestamp() WHERE user_id = $1",
                )
                .bind(user_id.as_uuid())
                .bind(identity.login.as_str())
                .bind(identity.display_name.as_ref().map(DisplayName::as_str))
                .bind(status_text(identity.verified_emails.status()))
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            }

            sqlx::query("DELETE FROM linex.github_verified_emails WHERE user_id = $1")
                .bind(user_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            for email in identity.verified_emails.emails() {
                sqlx::query(
                    "INSERT INTO linex.github_verified_emails (\
                        user_id, original_email, normalized_email, is_primary, snapshot_refreshed_at\
                     ) VALUES ($1, $2, $3, $4, transaction_timestamp())",
                )
                .bind(user_id.as_uuid())
                .bind(email.original())
                .bind(email.normalized())
                .bind(email.is_primary())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            }
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(AuthenticatedIdentity {
                user_id,
                github_user_id: identity.github_user_id,
                login: identity.login.as_str().to_owned(),
                display_name: identity
                    .display_name
                    .as_ref()
                    .map(|name| name.as_str().to_owned()),
                verified_email_status: identity.verified_emails.status(),
            })
        })
    }
}

impl AuthenticatedIdentityRepository for PostgresPersistence {
    fn get_current(
        &self,
        authenticated: AuthenticatedUserContext,
    ) -> BoxFuture<'_, Result<AuthenticatedIdentity, AuthFailure>> {
        Box::pin(async move {
            let user_id = authenticated.user_id();
            let mut transaction = begin_user_self(&self.pool, authenticated)
                .await
                .map_err(|_| unavailable())?;
            let row = sqlx::query(
                "SELECT github_user_id, login, display_name, verified_email_status \
                 FROM linex.github_identities WHERE user_id = $1",
            )
            .bind(user_id.as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(AuthFailure::InvalidFlow)?;
            let login: String = row.try_get("login").map_err(|_| AuthFailure::Internal)?;
            let display_name: Option<String> = row
                .try_get("display_name")
                .map_err(|_| AuthFailure::Internal)?;
            let status: String = row
                .try_get("verified_email_status")
                .map_err(|_| AuthFailure::Internal)?;
            GitHubLogin::new(login.clone()).map_err(|_| AuthFailure::Internal)?;
            if let Some(name) = &display_name {
                DisplayName::new(name).map_err(|_| AuthFailure::Internal)?;
            }
            let identity = AuthenticatedIdentity {
                user_id,
                github_user_id: linex_domain::GitHubUserId::new(
                    row.try_get("github_user_id")
                        .map_err(|_| AuthFailure::Internal)?,
                )
                .map_err(|_| AuthFailure::Internal)?,
                login,
                display_name,
                verified_email_status: parse_status(&status)?,
            };
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(identity)
        })
    }
}
