use super::authorization::{append_observation, idempotent, store_idempotency};
use super::{
    ConnectionAuthority, ConnectionOperationId, ConnectionOperationState, ExternalId,
    GitCheckOutcome, GitConnectionRecord, GitConnectionState, GitHealthCode, GitLease,
    GitOperationRecord, GitRepositoryPage, GitRepositoryRecord, IdempotencyInput,
    InstalledRepository, Page, PermissionLevel, PermissionRequirement, PostgresPersistence,
    ProviderConnectionId, RefName, RepositoryPermission, Resource, ResourceScope, Revision,
    TenancyFailure, Tx, UntrustedText, audit, begin, connection as map_connection, health,
    internal, lease as map_lease, load_connection, load_operation, now, operation as map_operation,
    optional_ts, ts, unavailable, validate_lease,
};
use linex_application::{
    connections::policy::{
        ClaimDecision, ClaimFacts, decide_claim, operation_is_abandoned,
        owner_operation_may_continue,
    },
    git_connections::state::{MAX_PENDING_GIT_OPERATIONS, admit_operation},
};
use linex_domain::OrganizationRole;
use sqlx::Row;

pub(super) async fn audit_operation(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    action: &'static str,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
    code: GitHealthCode,
) -> Result<(), TenancyFailure> {
    let (scope, reason) = match a {
        ConnectionAuthority::Owner(_) => ("organization", None),
        ConnectionAuthority::Administrator { reason, .. } => {
            ("platform_organization", Some(reason))
        }
    };
    crate::tenancy::append_audit(
        tx,
        a.actor(),
        scope,
        Some(a.organization_id()?),
        action,
        "connection_operation",
        Some(id.as_uuid()),
        None,
        Some(serde_json::json!({"connection_id":c.to_string(),"health":code.as_str()})),
        reason,
        a.correlation_id(),
    )
    .await
}
async fn terminate(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
    state: &str,
    code: GitHealthCode,
    action: &'static str,
) -> Result<(), TenancyFailure> {
    sqlx::query("UPDATE linex.github_connection_operations SET state=$4,health=$5,fence=fence+1,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp(),algorithm=NULL,key_version=NULL,nonce=NULL,ciphertext=NULL WHERE organization_id=$1 AND connection_id=$2 AND id=$3 AND state IN ('pending','running')")
        .bind(a.organization_id()?.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).bind(state).bind(code.as_str()).execute(&mut **tx).await.map_err(unavailable)?;
    append_observation(tx, a.organization_id()?, c, id, &[], &[]).await?;
    audit_operation(tx, a, action, c, id, code).await
}
pub(super) async fn cancel_other_operations(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    c: ProviderConnectionId,
    keep: Option<ConnectionOperationId>,
    code: GitHealthCode,
) -> Result<(), TenancyFailure> {
    let ids=sqlx::query_scalar::<_,uuid::Uuid>("SELECT id FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running') AND ($3::uuid IS NULL OR id<>$3) ORDER BY id LIMIT 4 FOR UPDATE")
        .bind(a.organization_id()?.as_uuid()).bind(c.as_uuid()).bind(keep.map(ConnectionOperationId::as_uuid)).fetch_all(&mut **tx).await.map_err(unavailable)?;
    for id in ids {
        terminate(
            tx,
            a,
            c,
            ConnectionOperationId::from_uuid(id).map_err(internal)?,
            "canceled",
            code,
            "github.connection.operation_canceled",
        )
        .await?;
    }
    Ok(())
}
pub(super) async fn reclaim(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    c: ProviderConnectionId,
) -> Result<(), TenancyFailure> {
    let org = a.organization_id()?;
    let parent = load_connection(tx, org, c).await?;
    let rows=sqlx::query("SELECT o.id,o.kind,o.state,o.created_at,o.expires_at,o.lease_until,o.retry_at,o.connection_revision,o.connection_generation,o.administrative,(u.lifecycle_state='active') AS actor_active,m.role AS actor_role FROM linex.github_connection_operations o LEFT JOIN linex.users u ON u.id=o.actor_user_id LEFT JOIN linex.organization_memberships m ON m.organization_id=o.organization_id AND m.user_id=o.actor_user_id WHERE o.organization_id=$1 AND o.connection_id=$2 AND o.state IN ('pending','running') ORDER BY o.id LIMIT 4 FOR UPDATE OF o")
        .bind(org.as_uuid()).bind(c.as_uuid()).fetch_all(&mut **tx).await.map_err(unavailable)?;
    let observed = now(tx).await?;
    for row in rows {
        let id = ConnectionOperationId::from_uuid(row.try_get("id").map_err(internal)?)
            .map_err(internal)?;
        let administrative = row.try_get::<bool, _>("administrative").map_err(internal)?;
        let role = match row
            .try_get::<Option<&str>, _>("actor_role")
            .map_err(internal)?
        {
            Some("owner") => Some(OrganizationRole::Owner),
            Some("member") => Some(OrganizationRole::Member),
            None => None,
            _ => return Err(TenancyFailure::Internal),
        };
        if !administrative
            && !owner_operation_may_continue(
                row.try_get::<Option<bool>, _>("actor_active")
                    .map_err(internal)?
                    .unwrap_or(false),
                role,
            )
        {
            terminate(
                tx,
                a,
                c,
                id,
                "canceled",
                GitHealthCode::Forbidden,
                "github.connection.operation_revoked",
            )
            .await?;
            continue;
        }
        let current = row
            .try_get::<i64, _>("connection_revision")
            .map_err(internal)?
            == parent.try_get::<i64, _>("revision").map_err(internal)?
            && row
                .try_get::<i64, _>("connection_generation")
                .map_err(internal)?
                == parent.try_get::<i64, _>("generation").map_err(internal)?;
        let running = row.try_get::<&str, _>("state").map_err(internal)? == "running";
        let expired = if row.try_get::<&str, _>("kind").map_err(internal)? == "authorize" {
            optional_ts(&row, "expires_at")?.is_none_or(|t| t <= observed)
                || (running && optional_ts(&row, "lease_until")?.is_none_or(|t| t <= observed))
        } else {
            operation_is_abandoned(
                if running {
                    ConnectionOperationState::Running
                } else {
                    ConnectionOperationState::Pending
                },
                ts(&row, "created_at")?,
                optional_ts(&row, "lease_until")?,
                optional_ts(&row, "retry_at")?,
                observed,
            )
        };
        if !current || expired {
            terminate(
                tx,
                a,
                c,
                id,
                "failed",
                GitHealthCode::VerificationRequired,
                "github.connection.operation_expired",
            )
            .await?;
        }
    }
    Ok(())
}

pub(super) async fn list(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    after: Option<ProviderConnectionId>,
    limit: u16,
) -> Result<Page<GitConnectionRecord>, TenancyFailure> {
    if !(1..=100).contains(&limit) {
        return Err(TenancyFailure::InvalidInput);
    }
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    if let Some(id) = after {
        let valid=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.github_connections WHERE organization_id=$1 AND id=$2)").bind(org.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
        if !valid {
            return Err(TenancyFailure::InvalidInput);
        }
    }
    let rows=sqlx::query("SELECT id,installation_id,display_name,account_id,account_name,state,revision,created_at,verified_at,removed_at FROM linex.github_connections WHERE organization_id=$1 AND removed_at IS NULL AND ($2::uuid IS NULL OR id>$2) ORDER BY id LIMIT $3")
        .bind(org.as_uuid()).bind(after.map(ProviderConnectionId::as_uuid)).bind(i32::from(limit)+1).fetch_all(&mut *tx).await.map_err(unavailable)?;
    let has_more = rows.len() > usize::from(limit);
    let items = rows
        .iter()
        .take(usize::from(limit))
        .map(map_connection)
        .collect::<Result<_, _>>()?;
    tx.commit().await.map_err(unavailable)?;
    Ok(Page { items, has_more })
}
pub(super) async fn read(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
) -> Result<GitConnectionRecord, TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let row = load_connection(&mut tx, a.organization_id()?, c).await?;
    let record = map_connection(&row)?;
    tx.commit().await.map_err(unavailable)?;
    Ok(record)
}
fn permission(value: &str) -> Result<RepositoryPermission, TenancyFailure> {
    Ok(match value {
        "metadata" => RepositoryPermission::Metadata,
        "contents" => RepositoryPermission::Contents,
        "pull_requests" => RepositoryPermission::PullRequests,
        "issues" => RepositoryPermission::Issues,
        "checks" => RepositoryPermission::Checks,
        "commit_statuses" => RepositoryPermission::CommitStatuses,
        "actions" => RepositoryPermission::Actions,
        "workflows" => RepositoryPermission::Workflows,
        _ => return Err(TenancyFailure::Internal),
    })
}
pub(super) async fn repositories(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    after: Option<i64>,
    limit: u16,
    expected: Option<Revision>,
) -> Result<GitRepositoryPage, TenancyFailure> {
    if !(1..=100).contains(&limit) || after.is_some_and(|id| id <= 0) {
        return Err(TenancyFailure::InvalidInput);
    }
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    let parent = load_connection(&mut tx, org, c).await?;
    let revision =
        Revision::new(parent.try_get("revision").map_err(internal)?).map_err(internal)?;
    if expected.is_some_and(|expected| expected != revision) {
        return Err(TenancyFailure::RevisionConflict);
    }
    if let Some(id) = after {
        let valid=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3)").bind(org.as_uuid()).bind(c.as_uuid()).bind(id).fetch_one(&mut *tx).await.map_err(unavailable)?;
        if !valid {
            return Err(TenancyFailure::InvalidInput);
        }
    }
    let rows=sqlx::query("SELECT external_id,display_name,default_branch,archived,disabled,health,latest_operation_id,checked_at,invalidated_at FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND ($3::bigint IS NULL OR external_id>$3) ORDER BY external_id LIMIT $4")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(after).bind(i32::from(limit)+1).fetch_all(&mut *tx).await.map_err(unavailable)?;
    let has_more = rows.len() > usize::from(limit);
    let mut items = Vec::new();
    for row in rows.into_iter().take(usize::from(limit)) {
        let code = health(row.try_get("health").map_err(internal)?)?;
        let latest: Option<uuid::Uuid> = row.try_get("latest_operation_id").map_err(internal)?;
        let mut missing_permissions = Vec::new();
        if code == GitHealthCode::PermissionMissing {
            let permissions=sqlx::query("SELECT permission,level FROM linex.github_permission_observations WHERE organization_id=$1 AND connection_id=$2 AND operation_id=$3 AND missing ORDER BY permission")
                .bind(org.as_uuid()).bind(c.as_uuid()).bind(latest).fetch_all(&mut *tx).await.map_err(unavailable)?;
            for row in permissions {
                missing_permissions.push(PermissionRequirement {
                    permission: permission(row.try_get("permission").map_err(internal)?)?,
                    level: match row.try_get::<&str, _>("level").map_err(internal)? {
                        "read" => PermissionLevel::Read,
                        "write" => PermissionLevel::Write,
                        _ => return Err(TenancyFailure::Internal),
                    },
                });
            }
        }
        let external_id: i64 = row.try_get("external_id").map_err(internal)?;
        items.push(GitRepositoryRecord {
            repository: InstalledRepository {
                resource: Resource {
                    scope: ResourceScope {
                        organization_id: org,
                        connection_id: c,
                        namespace: ExternalId::new(
                            parent
                                .try_get::<i64, _>("installation_id")
                                .map_err(internal)?
                                .to_string(),
                        )
                        .map_err(internal)?,
                    },
                    id: ExternalId::new(external_id.to_string()).map_err(internal)?,
                },
                display_name: UntrustedText::new(
                    row.try_get::<String, _>("display_name").map_err(internal)?,
                )
                .map_err(internal)?,
                default_ref: row
                    .try_get::<Option<String>, _>("default_branch")
                    .map_err(internal)?
                    .map(RefName::new)
                    .transpose()
                    .map_err(internal)?,
                archived: row.try_get("archived").map_err(internal)?,
                disabled: row.try_get("disabled").map_err(internal)?,
            },
            health: code,
            missing_permissions,
            checked_at: optional_ts(&row, "checked_at")?,
            invalidated_at: optional_ts(&row, "invalidated_at")?,
        });
    }
    tx.commit().await.map_err(unavailable)?;
    Ok(GitRepositoryPage {
        revision,
        page: Page { items, has_more },
    })
}
pub(super) async fn remove(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    expected: Revision,
) -> Result<(), TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    let row = load_connection(&mut tx, org, c).await?;
    if row.try_get::<i64, _>("revision").map_err(internal)? != expected.get() {
        return Err(TenancyFailure::RevisionConflict);
    }
    cancel_other_operations(&mut tx, &a, c, None, GitHealthCode::Removed).await?;
    sqlx::query("UPDATE linex.github_repositories SET health='removed',invalidated_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2").bind(org.as_uuid()).bind(c.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
    sqlx::query("UPDATE linex.github_connections SET state='removed',removed_at=clock_timestamp(),revision=revision+1,generation=generation+1 WHERE organization_id=$1 AND id=$2").bind(org.as_uuid()).bind(c.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
    super::invalidate_task_git_bindings(&mut tx, org, c, None).await?;
    audit(&mut tx, &a, "github.connection.remove", c).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(())
}
pub(super) async fn operation(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<GitOperationRecord, TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    load_connection(&mut tx, a.organization_id()?, c).await?;
    reclaim(&mut tx, &a, c).await?;
    let record = map_operation(&load_operation(&mut tx, a.organization_id()?, c, id).await?)?;
    tx.commit().await.map_err(unavailable)?;
    Ok(record)
}
pub(super) async fn request(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    repository_id: i64,
    expected: Revision,
    input: IdempotencyInput,
) -> Result<GitOperationRecord, TenancyFailure> {
    if repository_id <= 0 {
        return Err(TenancyFailure::InvalidInput);
    }
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    if let Some((connection, id)) = idempotent(&mut tx, &a, "github.check", input).await? {
        if connection != c {
            return Err(TenancyFailure::IdempotencyKeyReused);
        }
        let record = map_operation(&load_operation(&mut tx, org, c, id).await?)?;
        tx.commit().await.map_err(unavailable)?;
        return Ok(record);
    }
    let parent = load_connection(&mut tx, org, c).await?;
    let record = map_connection(&parent)?;
    if record.revision != expected {
        return Err(TenancyFailure::RevisionConflict);
    }
    if record.state != GitConnectionState::Active {
        return Err(TenancyFailure::InvalidTransition);
    }
    let mapped=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.github_repositories WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3 AND invalidated_at IS NULL)").bind(org.as_uuid()).bind(c.as_uuid()).bind(repository_id).fetch_one(&mut *tx).await.map_err(unavailable)?;
    if !mapped {
        return Err(TenancyFailure::NotFound);
    }
    reclaim(&mut tx, &a, c).await?;
    let pending=sqlx::query_scalar::<_,i64>("SELECT count(*) FROM (SELECT id FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running') LIMIT $3) bounded")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(MAX_PENDING_GIT_OPERATIONS).fetch_one(&mut *tx).await.map_err(unavailable)?;
    admit_operation(pending)?;
    let sequence:i64=sqlx::query_scalar("UPDATE linex.github_connections SET check_sequence=check_sequence+1 WHERE organization_id=$1 AND id=$2 RETURNING check_sequence").bind(org.as_uuid()).bind(c.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
    let github_user_id: i64 =
        sqlx::query_scalar("SELECT github_user_id FROM linex.github_identities WHERE user_id=$1")
            .bind(a.actor().as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(unavailable)?;
    let id = ConnectionOperationId::generate();
    sqlx::query("INSERT INTO linex.github_connection_operations (id,organization_id,connection_id,kind,repository_id,connection_revision,connection_generation,sequence,actor_user_id,github_user_id,administrative,state,health,fence,attempts,created_at) VALUES ($1,$2,$3,'inspect',$4,$5,$6,$7,$8,$9,$10,'pending','unchecked',0,0,clock_timestamp())")
        .bind(id.as_uuid()).bind(org.as_uuid()).bind(c.as_uuid()).bind(repository_id).bind(expected.get()).bind(parent.try_get::<i64,_>("generation").map_err(internal)?).bind(sequence).bind(a.actor().as_uuid()).bind(github_user_id).bind(matches!(a,ConnectionAuthority::Administrator{..})).execute(&mut *tx).await.map_err(unavailable)?;
    sqlx::query("UPDATE linex.github_repositories SET health='unchecked' WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3").bind(org.as_uuid()).bind(c.as_uuid()).bind(repository_id).execute(&mut *tx).await.map_err(unavailable)?;
    store_idempotency(&mut tx, &a, "github.check", input, c, id).await?;
    audit_operation(
        &mut tx,
        &a,
        "github.connection.check_requested",
        c,
        id,
        GitHealthCode::Unchecked,
    )
    .await?;
    let record = map_operation(&load_operation(&mut tx, org, c, id).await?)?;
    tx.commit().await.map_err(unavailable)?;
    Ok(record)
}
pub(super) async fn claim(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<Option<GitLease>, TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    let parent = load_connection(&mut tx, org, c).await?;
    reclaim(&mut tx, &a, c).await?;
    let row = load_operation(&mut tx, org, c, id).await?;
    let record = map_operation(&row)?;
    if record.state.terminal() {
        tx.commit().await.map_err(unavailable)?;
        return Ok(None);
    }
    if row.try_get::<&str, _>("kind").map_err(internal)? != "inspect"
        || row
            .try_get::<uuid::Uuid, _>("actor_user_id")
            .map_err(internal)?
            != a.actor().as_uuid()
        || row.try_get::<bool, _>("administrative").map_err(internal)?
            != matches!(a, ConnectionAuthority::Administrator { .. })
    {
        return Err(TenancyFailure::Forbidden);
    }
    let observed = now(&mut tx).await?;
    let current = row
        .try_get::<i64, _>("connection_revision")
        .map_err(internal)?
        == parent.try_get::<i64, _>("revision").map_err(internal)?
        && row
            .try_get::<i64, _>("connection_generation")
            .map_err(internal)?
            == parent.try_get::<i64, _>("generation").map_err(internal)?;
    match decide_claim(
        ClaimFacts {
            state: record.state,
            lease_until: optional_ts(&row, "lease_until")?,
            retry_at: record.retry_at,
            attempts: u16::try_from(row.try_get::<i32, _>("attempts").map_err(internal)?)
                .map_err(internal)?,
            revision_is_current: current,
        },
        observed,
    ) {
        ClaimDecision::Wait => {
            tx.commit().await.map_err(unavailable)?;
            return Ok(None);
        }
        ClaimDecision::Fail => {
            terminate(
                &mut tx,
                &a,
                c,
                id,
                "failed",
                GitHealthCode::Unavailable,
                "github.connection.check_expired",
            )
            .await?;
            tx.commit().await.map_err(unavailable)?;
            return Ok(None);
        }
        ClaimDecision::Claim => {}
    }
    sqlx::query("UPDATE linex.github_connection_operations SET state='running',fence=fence+1,attempts=attempts+1,lease_until=clock_timestamp()+interval '90 seconds',retry_at=NULL WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
    let lease = map_lease(&load_operation(&mut tx, org, c, id).await?, &parent)?;
    validate_lease(&mut tx, &a, &lease).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(Some(lease))
}
pub(super) async fn finish(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    l: GitLease,
    outcome: GitCheckOutcome,
) -> Result<(), TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    validate_lease(&mut tx, &a, &l).await?;
    let linex_application::git_connections::state::GitOperationKind::RepositoryInspection(
        repository_id,
    ) = l.kind
    else {
        return Err(TenancyFailure::InvalidInput);
    };
    let outcome = outcome.into_parts();
    let state = if outcome.retry_seconds.is_some() {
        "pending"
    } else if outcome.health == GitHealthCode::Ready {
        "succeeded"
    } else {
        "failed"
    };
    let limits = super::budget::retry_deadline(&mut tx, &l).await?;
    sqlx::query("UPDATE linex.github_connection_operations SET state=$4,health=$5,lease_until=NULL,retry_at=CASE WHEN $6::bigint IS NOT NULL THEN GREATEST(clock_timestamp()+$6*interval '1 second',$7::timestamptz) WHEN $5='rate_limited' THEN $7::timestamptz ELSE NULL END,finished_at=CASE WHEN $4='pending' THEN NULL ELSE clock_timestamp() END WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(state).bind(outcome.health.as_str()).bind(outcome.retry_seconds.map(i64::from)).bind(limits.as_offset_datetime()).execute(&mut *tx).await.map_err(unavailable)?;
    let newest=sqlx::query_scalar::<_,bool>("SELECT NOT EXISTS(SELECT 1 FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND repository_id=$3 AND connection_revision=$4 AND connection_generation=$5 AND sequence>(SELECT sequence FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$6))")
        .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(repository_id).bind(l.connection_revision.get()).bind(l.generation).bind(l.operation_id.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
    if state != "pending" {
        append_observation(
            &mut tx,
            org,
            l.connection_id,
            l.operation_id,
            &outcome.permissions,
            &outcome.missing_permissions,
        )
        .await?;
    }
    if newest {
        sqlx::query("UPDATE linex.github_repositories SET health=$4,checked_at=CASE WHEN $5 THEN clock_timestamp() ELSE checked_at END,latest_operation_id=CASE WHEN $5 THEN $6 ELSE latest_operation_id END,invalidated_at=CASE WHEN $7 THEN clock_timestamp() ELSE invalidated_at END WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3")
            .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(repository_id).bind(outcome.health.as_str()).bind(state!="pending").bind(l.operation_id.as_uuid()).bind(outcome.invalidate_repository).execute(&mut *tx).await.map_err(unavailable)?;
        if let Some(repository) = outcome.repository {
            sqlx::query("UPDATE linex.github_repositories SET display_name=$4,default_branch=$5,archived=$6,disabled=$7 WHERE organization_id=$1 AND connection_id=$2 AND external_id=$3")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(repository_id).bind(repository.display_name.as_str()).bind(repository.default_ref.as_ref().map(RefName::as_str)).bind(repository.archived).bind(repository.disabled).execute(&mut *tx).await.map_err(unavailable)?;
        }
        if state != "pending" {
            super::invalidate_task_git_bindings(
                &mut tx,
                org,
                l.connection_id,
                Some(&[repository_id]),
            )
            .await?;
        }
    }
    audit_operation(
        &mut tx,
        &a,
        "github.connection.check_completed",
        l.connection_id,
        l.operation_id,
        outcome.health,
    )
    .await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(())
}
