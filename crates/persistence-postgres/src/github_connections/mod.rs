//! Explicit RLS-scoped GitHub connection repositories; provider I/O stays outside.
mod authorization;
mod budget;
mod checks;
mod discovery;
mod lifecycle;
#[cfg(test)]
pub(crate) use lifecycle::ROUTE_QUERY;

use crate::{
    PostgresPersistence,
    connections::{audit, begin},
};
use linex_application::{
    BoxFuture, IdempotencyInput, Page, TenancyFailure,
    connections::{
        ConnectionAuthority, ConnectionOperationState, CredentialBinding, CredentialType,
        EncryptedCredential,
        limiter::{Admission, RatePolicy, Reservation},
    },
    git_connections::{
        PermissionLevel, PermissionRequirement, RepositoryPermission,
        state::{
            CreateGitAuthorization, GitAuthorizationClaim, GitAuthorizationOutcome,
            GitCheckOutcome, GitConnectionRecord, GitConnectionRepository, GitConnectionState,
            GitHealthCode, GitLease, GitOperationKind, GitOperationRecord, GitProtocolHashes,
            GitRepositoryPage, GitRepositoryRecord,
        },
    },
    ports::providers::{
        ExternalId, InstallationRequestTarget, InstalledRepository, RateObservation, RefName,
        Resource, ResourceScope, UntrustedText,
    },
};
use linex_domain::{
    ConnectionOperationId, CredentialVersionId, GitHubUserId, OrganizationId, ProviderConnectionId,
    Revision, UtcTimestamp,
};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

type Tx<'a> = Transaction<'a, Postgres>;
async fn invalidate_task_git_bindings(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    connection: ProviderConnectionId,
    repositories: Option<&[i64]>,
) -> Result<(), TenancyFailure> {
    // RLS admits only rows whose pinned GitHub facts differ from the catalog.
    sqlx::query(
        "UPDATE linex.project_task_git_bindings SET invalidated=true
         WHERE organization_id=$1 AND github_connection_id=$2 AND NOT invalidated
           AND ($3::bigint[] IS NULL OR github_repository_id=ANY($3))",
    )
    .bind(org.as_uuid())
    .bind(connection.as_uuid())
    .bind(repositories)
    .execute(&mut **tx)
    .await
    .map_err(unavailable)?;
    Ok(())
}

fn unavailable(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn internal<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
fn ts(row: &PgRow, name: &str) -> Result<UtcTimestamp, TenancyFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(name).map_err(internal)?).map_err(internal)
}
fn optional_ts(row: &PgRow, name: &str) -> Result<Option<UtcTimestamp>, TenancyFailure> {
    row.try_get::<Option<time::OffsetDateTime>, _>(name)
        .map_err(internal)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(internal)
}
async fn now(tx: &mut Tx<'_>) -> Result<UtcTimestamp, TenancyFailure> {
    UtcTimestamp::from_offset_datetime(
        sqlx::query_scalar("SELECT clock_timestamp()")
            .fetch_one(&mut **tx)
            .await
            .map_err(unavailable)?,
    )
    .map_err(internal)
}
pub(crate) fn health(value: &str) -> Result<GitHealthCode, TenancyFailure> {
    Ok(match value {
        "unchecked" => GitHealthCode::Unchecked,
        "ready" => GitHealthCode::Ready,
        "permission_missing" => GitHealthCode::PermissionMissing,
        "archived" => GitHealthCode::Archived,
        "disabled" => GitHealthCode::Disabled,
        "empty" => GitHealthCode::Empty,
        "denied" => GitHealthCode::Denied,
        "missing" => GitHealthCode::Missing,
        "rate_limited" => GitHealthCode::RateLimited,
        "unavailable" => GitHealthCode::Unavailable,
        "invalid_response" => GitHealthCode::InvalidResponse,
        "verification_required" => GitHealthCode::VerificationRequired,
        "removed" => GitHealthCode::Removed,
        "forbidden" => GitHealthCode::Forbidden,
        _ => return Err(TenancyFailure::Internal),
    })
}
fn operation_state(value: &str) -> Result<ConnectionOperationState, TenancyFailure> {
    Ok(match value {
        "pending" => ConnectionOperationState::Pending,
        "running" => ConnectionOperationState::Running,
        "succeeded" => ConnectionOperationState::Succeeded,
        "failed" => ConnectionOperationState::Failed,
        "canceled" => ConnectionOperationState::Canceled,
        _ => return Err(TenancyFailure::Internal),
    })
}
fn connection(row: &PgRow) -> Result<GitConnectionRecord, TenancyFailure> {
    Ok(GitConnectionRecord {
        id: ProviderConnectionId::from_uuid(row.try_get("id").map_err(internal)?)
            .map_err(internal)?,
        installation_id: row.try_get("installation_id").map_err(internal)?,
        display_name: row.try_get("display_name").map_err(internal)?,
        account_id: row.try_get("account_id").map_err(internal)?,
        account_name: row.try_get("account_name").map_err(internal)?,
        state: match row.try_get::<&str, _>("state").map_err(internal)? {
            "pending" => GitConnectionState::Pending,
            "active" => GitConnectionState::Active,
            "invalid" => GitConnectionState::Invalid,
            "removed" => GitConnectionState::Removed,
            _ => return Err(TenancyFailure::Internal),
        },
        revision: Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?,
        created_at: ts(row, "created_at")?,
        verified_at: optional_ts(row, "verified_at")?,
        removed_at: optional_ts(row, "removed_at")?,
    })
}
fn operation(row: &PgRow) -> Result<GitOperationRecord, TenancyFailure> {
    Ok(GitOperationRecord {
        id: ConnectionOperationId::from_uuid(row.try_get("id").map_err(internal)?)
            .map_err(internal)?,
        connection_id: ProviderConnectionId::from_uuid(
            row.try_get("connection_id").map_err(internal)?,
        )
        .map_err(internal)?,
        repository_id: row.try_get("repository_id").map_err(internal)?,
        state: operation_state(row.try_get("state").map_err(internal)?)?,
        health: health(row.try_get("health").map_err(internal)?)?,
        created_at: ts(row, "created_at")?,
        expires_at: optional_ts(row, "expires_at")?,
        finished_at: optional_ts(row, "finished_at")?,
        retry_at: optional_ts(row, "retry_at")?,
    })
}
async fn load_connection(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    id: ProviderConnectionId,
) -> Result<PgRow, TenancyFailure> {
    sqlx::query("SELECT id,organization_id,app_id,installation_id,display_name,account_id,account_name,state,revision,generation,check_sequence,created_at,verified_at,removed_at FROM linex.github_connections WHERE organization_id=$1 AND id=$2 AND removed_at IS NULL FOR UPDATE")
        .bind(org.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)
}
async fn load_operation(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<PgRow, TenancyFailure> {
    sqlx::query("SELECT id,connection_id,kind,repository_id,connection_revision,connection_generation,sequence,actor_user_id,github_user_id,administrative,state,health,fence,attempts,lease_until,retry_at,created_at,expires_at,finished_at,material_id,state_hash,browser_binding_hash,algorithm,key_version,nonce,ciphertext FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$3 FOR UPDATE")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)
}
fn lease(row: &PgRow, parent: &PgRow) -> Result<GitLease, TenancyFailure> {
    Ok(GitLease {
        operation_id: ConnectionOperationId::from_uuid(row.try_get("id").map_err(internal)?)
            .map_err(internal)?,
        connection_id: ProviderConnectionId::from_uuid(
            row.try_get("connection_id").map_err(internal)?,
        )
        .map_err(internal)?,
        installation_id: parent.try_get("installation_id").map_err(internal)?,
        app_id: parent.try_get("app_id").map_err(internal)?,
        github_user_id: row.try_get("github_user_id").map_err(internal)?,
        connection_revision: Revision::new(row.try_get("connection_revision").map_err(internal)?)
            .map_err(internal)?,
        generation: row.try_get("connection_generation").map_err(internal)?,
        fence: row.try_get("fence").map_err(internal)?,
        attempt: u16::try_from(row.try_get::<i32, _>("attempts").map_err(internal)?)
            .map_err(internal)?,
        kind: match row.try_get::<&str, _>("kind").map_err(internal)? {
            "authorize" => GitOperationKind::Authorization,
            "inspect" => GitOperationKind::RepositoryInspection(
                row.try_get("repository_id").map_err(internal)?,
            ),
            _ => return Err(TenancyFailure::Internal),
        },
    })
}
async fn validate_lease(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    l: &GitLease,
) -> Result<(), TenancyFailure> {
    let parent = load_connection(tx, a.organization_id()?, l.connection_id).await?;
    let row = load_operation(tx, a.organization_id()?, l.connection_id, l.operation_id).await?;
    let current = lease(&row, &parent)?;
    let valid = current.operation_id == l.operation_id
        && current.connection_id == l.connection_id
        && current.app_id == l.app_id
        && current.installation_id == l.installation_id
        && current.github_user_id == l.github_user_id
        && current.connection_revision == l.connection_revision
        && current.generation == l.generation
        && current.fence == l.fence
        && current.attempt == l.attempt
        && current.kind == l.kind
        && row
            .try_get::<uuid::Uuid, _>("actor_user_id")
            .map_err(internal)?
            == a.actor().as_uuid()
        && row.try_get::<bool, _>("administrative").map_err(internal)?
            == matches!(a, ConnectionAuthority::Administrator { .. })
        && row.try_get::<&str, _>("state").map_err(internal)? == "running"
        && optional_ts(&row, "lease_until")?.is_some();
    if !valid
        || parent.try_get::<i64, _>("revision").map_err(internal)? != l.connection_revision.get()
        || parent.try_get::<i64, _>("generation").map_err(internal)? != l.generation
    {
        return Err(TenancyFailure::Forbidden);
    }
    let observed = now(tx).await?;
    if optional_ts(&row, "lease_until")?.is_none_or(|t| t <= observed)
        || (l.kind == GitOperationKind::Authorization
            && optional_ts(&row, "expires_at")?.is_none_or(|t| t <= observed))
    {
        return Err(TenancyFailure::Forbidden);
    }
    if let GitOperationKind::RepositoryInspection(repository_id) = l.kind {
        if parent.try_get::<&str, _>("state").map_err(internal)? != "active" {
            return Err(TenancyFailure::Forbidden);
        }
        let mapped=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3 AND invalidated_at IS NULL)").bind(a.organization_id()?.as_uuid()).bind(l.connection_id.as_uuid()).bind(repository_id).fetch_one(&mut **tx).await.map_err(unavailable)?;
        if !mapped {
            return Err(TenancyFailure::Forbidden);
        }
    }
    Ok(())
}
fn material(
    row: &PgRow,
    org: OrganizationId,
    c: ProviderConnectionId,
) -> Result<(CredentialBinding, EncryptedCredential), TenancyFailure> {
    Ok((
        CredentialBinding {
            organization_id: org,
            connection_id: c,
            version_id: CredentialVersionId::from_uuid(
                row.try_get("material_id").map_err(internal)?,
            )
            .map_err(internal)?,
            credential_type: CredentialType::GitAppAuthorizationMaterial,
        },
        EncryptedCredential {
            algorithm: row.try_get("algorithm").map_err(internal)?,
            key_version: row.try_get("key_version").map_err(internal)?,
            nonce: row.try_get("nonce").map_err(internal)?,
            ciphertext: row.try_get("ciphertext").map_err(internal)?,
        },
    ))
}

impl GitConnectionRepository for PostgresPersistence {
    fn start_authorization(
        &self,
        a: ConnectionAuthority,
        c: CreateGitAuthorization,
    ) -> BoxFuture<'_, Result<(GitConnectionRecord, GitOperationRecord), TenancyFailure>> {
        Box::pin(authorization::start(self, a, c))
    }
    fn authorization_material(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<(CredentialBinding, EncryptedCredential), TenancyFailure>> {
        Box::pin(authorization::read_material(self, a, c, id))
    }
    fn claim_authorization(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
        hashes: GitProtocolHashes,
    ) -> BoxFuture<'_, Result<GitAuthorizationClaim, TenancyFailure>> {
        Box::pin(authorization::claim(self, a, c, id, hashes))
    }
    fn finish_authorization(
        &self,
        a: ConnectionAuthority,
        l: GitLease,
        o: GitAuthorizationOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(authorization::finish(self, a, l, o))
    }
    fn list(
        &self,
        a: ConnectionAuthority,
        after: Option<ProviderConnectionId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<GitConnectionRecord>, TenancyFailure>> {
        Box::pin(checks::list(self, a, after, limit))
    }
    fn read(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
    ) -> BoxFuture<'_, Result<GitConnectionRecord, TenancyFailure>> {
        Box::pin(checks::read(self, a, c))
    }
    fn repositories(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        after: Option<i64>,
        limit: u16,
        expected: Option<Revision>,
    ) -> BoxFuture<'_, Result<GitRepositoryPage, TenancyFailure>> {
        Box::pin(checks::repositories(self, a, c, after, limit, expected))
    }
    fn remove(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(checks::remove(self, a, c, expected))
    }
    fn operation(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<GitOperationRecord, TenancyFailure>> {
        Box::pin(checks::operation(self, a, c, id))
    }
    fn request_check(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        r: i64,
        expected: Revision,
        input: IdempotencyInput,
    ) -> BoxFuture<'_, Result<GitOperationRecord, TenancyFailure>> {
        Box::pin(checks::request(self, a, c, r, expected, input))
    }
    fn claim_check(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<GitLease>, TenancyFailure>> {
        Box::pin(checks::claim(self, a, c, id))
    }
    fn finish_check(
        &self,
        a: ConnectionAuthority,
        l: GitLease,
        o: GitCheckOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(checks::finish(self, a, l, o))
    }
    fn recheck<'a>(
        &'a self,
        a: ConnectionAuthority,
        l: GitLease,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>> {
        Box::pin(budget::recheck(self, a, l, scope, target))
    }
    fn admit<'a>(
        &'a self,
        a: ConnectionAuthority,
        l: GitLease,
        scope: &'a ResourceScope,
        target: &'a InstallationRequestTarget,
        policy: RatePolicy,
    ) -> BoxFuture<'a, Result<Admission, TenancyFailure>> {
        Box::pin(budget::admit(self, a, l, scope, target, policy))
    }
    fn observe(
        &self,
        a: ConnectionAuthority,
        l: GitLease,
        r: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(budget::observe(self, a, l, r, rate, throttled))
    }
}
