//! RLS-scoped connection persistence. HTTP never runs within these transactions.
use crate::{
    PostgresPersistence,
    context::{begin_member, begin_platform},
    tenancy::{append_audit, require_owner_for_update},
};
use linex_application::connections::policy::{
    CONNECTION_LEASE_SECONDS, ClaimDecision, ClaimFacts, MAX_PENDING_CONNECTION_OPERATIONS,
    completion_state, decide_claim, operation_is_abandoned,
};
use linex_application::{
    BoxFuture, Page, TenancyFailure,
    connections::limiter::{
        Admission, ConnectionRequestGate, RatePolicy, RateState, RequestPriority, Reservation,
        observe, reserve,
    },
    connections::{
        ConnectionAuthority, ConnectionHealth, ConnectionLease, ConnectionOperationKind,
        ConnectionOperationRecord, ConnectionOperationState, ConnectionRecord,
        ConnectionRepository, CreateConnection, CredentialBinding, CredentialType,
        DiscoveredProject, EncryptedCredential, valid_workspace,
    },
    ports::providers::RateObservation,
};
use linex_domain::{
    ConnectionOperationId, CredentialVersionId, OrganizationId, ProviderConnectionId, Revision,
    UtcTimestamp,
};
use sqlx::{Postgres, Row, Transaction, postgres::PgRow};

fn unavailable(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn internal<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
pub(crate) fn context_error(error: crate::PersistenceError) -> TenancyFailure {
    match error.kind() {
        crate::PersistenceErrorKind::InvalidSession => TenancyFailure::Forbidden,
        crate::PersistenceErrorKind::Unavailable => TenancyFailure::Unavailable,
        _ => TenancyFailure::Internal,
    }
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
pub(crate) fn health(value: &str) -> Result<ConnectionHealth, TenancyFailure> {
    Ok(match value {
        "unchecked" => ConnectionHealth::Unchecked,
        "healthy" => ConnectionHealth::Healthy,
        "denied" => ConnectionHealth::Denied,
        "missing" => ConnectionHealth::Missing,
        "rate_limited" => ConnectionHealth::RateLimited,
        "unavailable" => ConnectionHealth::Unavailable,
        "invalid_response" => ConnectionHealth::InvalidResponse,
        _ => return Err(TenancyFailure::Internal),
    })
}
fn connection(row: &PgRow) -> Result<ConnectionRecord, TenancyFailure> {
    Ok(ConnectionRecord {
        id: ProviderConnectionId::from_uuid(row.try_get("id").map_err(internal)?)
            .map_err(internal)?,
        display_name: row.try_get("display_name").map_err(internal)?,
        workspace_slug: row.try_get("workspace_slug").map_err(internal)?,
        revision: Revision::new(row.try_get("revision").map_err(internal)?).map_err(internal)?,
        created_at: ts(row, "created_at")?,
        removed_at: optional_ts(row, "removed_at")?,
        health: health(row.try_get("health").map_err(internal)?)?,
        checked_at: optional_ts(row, "checked_at")?,
        retry_at: optional_ts(row, "retry_at")?,
    })
}

pub(crate) async fn begin<'a>(
    p: &'a PostgresPersistence,
    a: &ConnectionAuthority,
) -> Result<Transaction<'a, Postgres>, TenancyFailure> {
    let mut tx = begin_authorized(p, a).await?;
    if let ConnectionAuthority::Administrator { reason, .. } = a {
        append_audit(
            &mut tx,
            a.actor(),
            "platform_organization",
            Some(a.organization_id()?),
            "connection.admin_access",
            "organization",
            Some(a.organization_id()?.as_uuid()),
            None,
            None,
            Some(reason),
            a.correlation_id(),
        )
        .await?;
    }
    Ok(tx)
}

pub(crate) async fn begin_authorized<'a>(
    p: &'a PostgresPersistence,
    a: &ConnectionAuthority,
) -> Result<Transaction<'a, Postgres>, TenancyFailure> {
    let tx = match a {
        ConnectionAuthority::Owner(o) => {
            let mut tx = begin_member(&p.pool, o.member())
                .await
                .map_err(context_error)?;
            require_owner_for_update(&mut tx, *o).await?;
            tx
        }
        ConnectionAuthority::Administrator { context, .. } => {
            let mut tx = begin_platform(&p.pool, *context)
                .await
                .map_err(context_error)?;
            let active = sqlx::query_scalar::<_, bool>(
                "SELECT lifecycle_state = 'active' FROM linex.organizations WHERE id=$1 FOR UPDATE",
            )
            .bind(a.organization_id()?.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?
            .unwrap_or(false);
            if !active {
                return Err(TenancyFailure::NotFound);
            }
            tx
        }
    };
    Ok(tx)
}
pub(crate) async fn audit(
    tx: &mut Transaction<'_, Postgres>,
    a: &ConnectionAuthority,
    action: &'static str,
    id: ProviderConnectionId,
) -> Result<(), TenancyFailure> {
    let (scope, reason) = match a {
        ConnectionAuthority::Owner(_) => ("organization", None),
        ConnectionAuthority::Administrator { reason, .. } => {
            ("platform_organization", Some(reason))
        }
    };
    append_audit(
        tx,
        a.actor(),
        scope,
        Some(a.organization_id()?),
        action,
        "provider_connection",
        Some(id.as_uuid()),
        None,
        None,
        reason,
        a.correlation_id(),
    )
    .await
}
async fn load_connection(
    tx: &mut Transaction<'_, Postgres>,
    org: OrganizationId,
    id: ProviderConnectionId,
) -> Result<ConnectionRecord, TenancyFailure> {
    let row=sqlx::query("SELECT c.id,c.display_name,c.workspace_slug,c.revision,c.created_at,c.removed_at, COALESCE(h.health,'unchecked') AS health,h.checked_at,h.retry_at FROM linex.plane_connections c LEFT JOIN LATERAL (SELECT h.health,h.checked_at,h.retry_at FROM linex.plane_connection_observations h JOIN linex.plane_connection_operations o ON o.organization_id=h.organization_id AND o.connection_id=h.connection_id AND o.id=h.operation_id WHERE h.organization_id=c.organization_id AND h.connection_id=c.id AND h.credential_version_id=c.current_version_id AND h.connection_revision=c.revision AND o.workspace_slug=c.workspace_slug ORDER BY h.sequence DESC LIMIT 1) h ON true WHERE c.organization_id=$1 AND c.id=$2 AND c.removed_at IS NULL")
        .bind(org.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)?;
    connection(&row)
}

async fn reclaim_abandoned_operations(
    tx: &mut Transaction<'_, Postgres>,
    authority: &ConnectionAuthority,
    connection_id: ProviderConnectionId,
) -> Result<(), TenancyFailure> {
    let org = authority.organization_id()?;
    // begin() serializes admission, claims and completion under the organization
    // lock. At most four nonterminal operations exist for this connection.
    let rows = sqlx::query("SELECT id,created_at,lease_until,retry_at,clock_timestamp() AS observed_at FROM linex.plane_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running') ORDER BY id LIMIT $3 FOR UPDATE")
        .bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(MAX_PENDING_CONNECTION_OPERATIONS).fetch_all(&mut **tx).await.map_err(unavailable)?;
    for row in rows {
        if !operation_is_abandoned(
            ConnectionOperationState::Pending,
            ts(&row, "created_at")?,
            optional_ts(&row, "lease_until")?,
            optional_ts(&row, "retry_at")?,
            ts(&row, "observed_at")?,
        ) {
            continue;
        }
        let id: uuid::Uuid = row.try_get("id").map_err(internal)?;
        sqlx::query("UPDATE linex.plane_connection_operations SET state='canceled',fence=fence+1,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
            .bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(id).execute(&mut **tx).await.map_err(unavailable)?;
        let (scope, reason) = match authority {
            ConnectionAuthority::Owner(_) => ("organization", None),
            ConnectionAuthority::Administrator { reason, .. } => {
                ("platform_organization", Some(reason))
            }
        };
        append_audit(
            tx,
            authority.actor(),
            scope,
            Some(org),
            "connection.check_abandoned",
            "connection_operation",
            Some(id),
            None,
            Some(serde_json::json!({"result":"canceled"})),
            reason,
            authority.correlation_id(),
        )
        .await?;
    }
    Ok(())
}

async fn cancel_revoked_owner_operations(
    tx: &mut Transaction<'_, Postgres>,
    authority: &ConnectionAuthority,
    connection_id: ProviderConnectionId,
) -> Result<(), TenancyFailure> {
    let org = authority.organization_id()?;
    let rows=sqlx::query("SELECT o.id,u.lifecycle_state,m.role FROM linex.plane_connection_operations o LEFT JOIN linex.users u ON u.id=o.actor_user_id LEFT JOIN linex.organization_memberships m ON m.organization_id=o.organization_id AND m.user_id=o.actor_user_id WHERE o.organization_id=$1 AND o.connection_id=$2 AND NOT o.administrative AND o.state IN ('pending','running') ORDER BY o.id LIMIT 4").bind(org.as_uuid()).bind(connection_id.as_uuid()).fetch_all(&mut **tx).await.map_err(unavailable)?;
    for row in rows {
        let active = row
            .try_get::<Option<&str>, _>("lifecycle_state")
            .map_err(internal)?
            == Some("active");
        let role = match row.try_get::<Option<&str>, _>("role").map_err(internal)? {
            Some("owner") => Some(linex_domain::OrganizationRole::Owner),
            Some("member") => Some(linex_domain::OrganizationRole::Member),
            None => None,
            _ => return Err(TenancyFailure::Internal),
        };
        if linex_application::connections::policy::owner_operation_may_continue(active, role) {
            continue;
        }
        let id: uuid::Uuid = row.try_get("id").map_err(internal)?;
        sqlx::query("UPDATE linex.plane_connection_operations SET state='canceled',fence=fence+1,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2 AND id=$3 AND state IN ('pending','running')").bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(id).execute(&mut **tx).await.map_err(unavailable)?;
        let (scope, reason) = match authority {
            ConnectionAuthority::Owner(_) => ("organization", None),
            ConnectionAuthority::Administrator { reason, .. } => {
                ("platform_organization", Some(reason))
            }
        };
        append_audit(
            tx,
            authority.actor(),
            scope,
            Some(org),
            "connection.check_forbidden",
            "connection_operation",
            Some(id),
            None,
            Some(serde_json::json!({"result":"forbidden"})),
            reason,
            authority.correlation_id(),
        )
        .await?;
    }
    Ok(())
}

async fn operation(
    tx: &mut Transaction<'_, Postgres>,
    org: OrganizationId,
    connection_id: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<ConnectionOperationRecord, TenancyFailure> {
    let row=sqlx::query("SELECT id,connection_id,kind,state,workspace_slug,health,created_at,finished_at,retry_at,complete FROM linex.plane_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut **tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)?;
    let projects=sqlx::query("SELECT external_id,display_name FROM linex.plane_discovered_projects WHERE organization_id=$1 AND connection_id=$2 AND operation_id=$3 ORDER BY external_id LIMIT 2001").bind(org.as_uuid()).bind(connection_id.as_uuid()).bind(id.as_uuid()).fetch_all(&mut **tx).await.map_err(unavailable)?;
    if projects.len() > 2000 {
        return Err(TenancyFailure::Internal);
    }
    Ok(ConnectionOperationRecord {
        id,
        connection_id,
        kind: match row.try_get::<&str, _>("kind").map_err(internal)? {
            "test" => ConnectionOperationKind::Test,
            "discover" => ConnectionOperationKind::Discover,
            _ => return Err(TenancyFailure::Internal),
        },
        state: match row.try_get::<&str, _>("state").map_err(internal)? {
            "pending" => ConnectionOperationState::Pending,
            "running" => ConnectionOperationState::Running,
            "succeeded" => ConnectionOperationState::Succeeded,
            "failed" => ConnectionOperationState::Failed,
            "canceled" => ConnectionOperationState::Canceled,
            _ => return Err(TenancyFailure::Internal),
        },
        workspace_slug: row.try_get("workspace_slug").map_err(internal)?,
        health: health(row.try_get("health").map_err(internal)?)?,
        created_at: ts(&row, "created_at")?,
        finished_at: optional_ts(&row, "finished_at")?,
        retry_at: optional_ts(&row, "retry_at")?,
        complete: row.try_get("complete").map_err(internal)?,
        projects: projects
            .into_iter()
            .map(|row| {
                Ok(DiscoveredProject {
                    id: row.try_get("external_id").map_err(internal)?,
                    name: row.try_get("display_name").map_err(internal)?,
                })
            })
            .collect::<Result<Vec<_>, TenancyFailure>>()?,
    })
}

async fn idempotent(
    tx: &mut Transaction<'_, Postgres>,
    a: &ConnectionAuthority,
    op: &str,
    input: linex_application::IdempotencyInput,
) -> Result<Option<(ProviderConnectionId, Option<ConnectionOperationId>)>, TenancyFailure> {
    let lock = i64::from_be_bytes(input.key_hash[..8].try_into().map_err(internal)?);
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
        .bind(lock)
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    sqlx::query("DELETE FROM linex.plane_connection_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND operation=$3 AND key_hash=$4 AND expires_at<=clock_timestamp()")
        .bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(op).bind(input.key_hash.as_slice()).execute(&mut **tx).await.map_err(unavailable)?;
    let existing=sqlx::query("SELECT fingerprint,connection_id,operation_id FROM linex.plane_connection_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND operation=$3 AND key_hash=$4")
        .bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(op).bind(input.key_hash.as_slice()).fetch_optional(&mut **tx).await.map_err(unavailable)?;
    existing
        .map(|r| {
            if r.try_get::<Vec<u8>, _>("fingerprint").map_err(internal)?
                != input.request_fingerprint
            {
                return Err(TenancyFailure::IdempotencyKeyReused);
            }
            Ok((
                ProviderConnectionId::from_uuid(r.try_get("connection_id").map_err(internal)?)
                    .map_err(internal)?,
                r.try_get::<Option<uuid::Uuid>, _>("operation_id")
                    .map_err(internal)?
                    .map(ConnectionOperationId::from_uuid)
                    .transpose()
                    .map_err(internal)?,
            ))
        })
        .transpose()
}
async fn store_idempotency(
    tx: &mut Transaction<'_, Postgres>,
    a: &ConnectionAuthority,
    op: &str,
    input: linex_application::IdempotencyInput,
    id: ProviderConnectionId,
    operation: Option<ConnectionOperationId>,
) -> Result<(), TenancyFailure> {
    sqlx::query("INSERT INTO linex.plane_connection_idempotency (organization_id,actor_user_id,operation,key_hash,fingerprint,connection_id,operation_id,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,clock_timestamp()+interval '24 hours')").bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(op).bind(input.key_hash.as_slice()).bind(input.request_fingerprint.as_slice()).bind(id.as_uuid()).bind(operation.map(ConnectionOperationId::as_uuid)).execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}

async fn validate_lease(
    tx: &mut Transaction<'_, Postgres>,
    a: &ConnectionAuthority,
    l: &ConnectionLease,
) -> Result<(), TenancyFailure> {
    let valid=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.plane_connection_operations o JOIN linex.plane_connections c ON c.organization_id=o.organization_id AND c.id=o.connection_id WHERE o.organization_id=$1 AND o.connection_id=$2 AND o.id=$3 AND o.state='running' AND o.fence=$4 AND o.lease_until>clock_timestamp() AND o.actor_user_id=$5 AND o.administrative=$6 AND o.credential_version_id=$7 AND o.connection_revision=$8 AND c.current_version_id=o.credential_version_id AND c.revision=o.connection_revision AND c.removed_at IS NULL)")
        .bind(a.organization_id()?.as_uuid()).bind(l.operation.connection_id.as_uuid()).bind(l.operation.id.as_uuid()).bind(l.fence).bind(a.actor().as_uuid()).bind(matches!(a,ConnectionAuthority::Administrator{..})).bind(l.binding.version_id.as_uuid()).bind(l.connection_revision.get()).fetch_one(&mut **tx).await.map_err(unavailable)?;
    if !valid || l.binding.organization_id != a.organization_id()? {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

impl ConnectionRepository for PostgresPersistence {
    fn create(
        &self,
        a: ConnectionAuthority,
        c: CreateConnection,
    ) -> BoxFuture<'_, Result<ConnectionRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            let org = a.organization_id()?;
            if let Some((id, _)) =
                idempotent(&mut tx, &a, "connection.create", c.idempotency).await?
            {
                let record = load_connection(&mut tx, org, id).await?;
                tx.commit().await.map_err(unavailable)?;
                return Ok(record);
            }
            crate::key_lifecycle::admit_credential_write(&mut tx, &c.envelope.key_version).await?;
            sqlx::query("INSERT INTO linex.plane_connections (id,organization_id,display_name,workspace_slug,revision,current_version_id,check_sequence,created_at) VALUES ($1,$2,$3,$4,1,$5,0,clock_timestamp())").bind(c.id.as_uuid()).bind(org.as_uuid()).bind(c.metadata.display_name()).bind(c.metadata.workspace_slug()).bind(c.version_id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO linex.plane_credential_versions (id,organization_id,connection_id,credential_type,algorithm,key_version,nonce,ciphertext,created_at) VALUES ($1,$2,$3,'ticket_api_key',$4,$5,$6,$7,clock_timestamp())").bind(c.version_id.as_uuid()).bind(org.as_uuid()).bind(c.id.as_uuid()).bind(c.envelope.algorithm).bind(c.envelope.key_version).bind(c.envelope.nonce).bind(c.envelope.ciphertext).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO linex.plane_connection_limits (organization_id,connection_id,remaining,resets_at,blocked_until,generation) VALUES ($1,$2,0,clock_timestamp(),clock_timestamp(),0)").bind(org.as_uuid()).bind(c.id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
            store_idempotency(&mut tx, &a, "connection.create", c.idempotency, c.id, None).await?;
            audit(&mut tx, &a, "connection.create", c.id).await?;
            let record = load_connection(&mut tx, org, c.id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(record)
        })
    }
    fn list(
        &self,
        a: ConnectionAuthority,
        after: Option<ProviderConnectionId>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ConnectionRecord>, TenancyFailure>> {
        Box::pin(async move {
            if !(1..=100).contains(&limit) {
                return Err(TenancyFailure::InvalidInput);
            }
            let mut tx = begin(self, &a).await?;
            let org = a.organization_id()?;
            if let Some(after) = after {
                let valid=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.plane_connections WHERE organization_id=$1 AND id=$2)").bind(org.as_uuid()).bind(after.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
                if !valid {
                    return Err(TenancyFailure::InvalidInput);
                }
            }
            let rows=sqlx::query_scalar::<_,uuid::Uuid>("SELECT id FROM linex.plane_connections WHERE organization_id=$1 AND removed_at IS NULL AND ($2::uuid IS NULL OR id>$2) ORDER BY id LIMIT $3").bind(org.as_uuid()).bind(after.map(ProviderConnectionId::as_uuid)).bind(i32::from(limit)+1).fetch_all(&mut *tx).await.map_err(unavailable)?;
            let has_more = rows.len() > usize::from(limit);
            let mut items = Vec::new();
            for id in rows.into_iter().take(usize::from(limit)) {
                items.push(
                    load_connection(
                        &mut tx,
                        org,
                        ProviderConnectionId::from_uuid(id).map_err(internal)?,
                    )
                    .await?,
                );
            }
            tx.commit().await.map_err(unavailable)?;
            Ok(Page { items, has_more })
        })
    }
    fn read(
        &self,
        a: ConnectionAuthority,
        id: ProviderConnectionId,
    ) -> BoxFuture<'_, Result<ConnectionRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            let record = load_connection(&mut tx, a.organization_id()?, id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(record)
        })
    }
    fn remove(
        &self,
        a: ConnectionAuthority,
        id: ProviderConnectionId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            let org = a.organization_id()?;
            let current = load_connection(&mut tx, org, id).await?;
            if current.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            sqlx::query("UPDATE linex.plane_connections SET removed_at=clock_timestamp(),revision=revision+1 WHERE organization_id=$1 AND id=$2 AND revision=$3 AND removed_at IS NULL").bind(org.as_uuid()).bind(id.as_uuid()).bind(expected.get()).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("UPDATE linex.plane_connection_operations SET state='canceled',fence=fence+1,lease_until=NULL,finished_at=clock_timestamp(),retry_at=NULL WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running')").bind(org.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query(
                "UPDATE linex.tasks SET work_item_eligibility=NULL,
                    work_item_eligibility_revision=NULL,work_item_eligibility_at=NULL,
                    work_item_eligibility_setup_at=NULL,work_item_eligibility_setup_number=NULL
                 WHERE organization_id=$1 AND plane_connection_id=$2
                   AND work_item_eligibility IS NOT NULL",
            )
            .bind(org.as_uuid())
            .bind(id.as_uuid())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            audit(&mut tx, &a, "connection.remove", id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(())
        })
    }
    fn request_operation(
        &self,
        a: ConnectionAuthority,
        id: ProviderConnectionId,
        expected: Revision,
        kind: ConnectionOperationKind,
        workspace: String,
        input: linex_application::IdempotencyInput,
    ) -> BoxFuture<'_, Result<ConnectionOperationRecord, TenancyFailure>> {
        Box::pin(async move {
            if !valid_workspace(&workspace) {
                return Err(TenancyFailure::InvalidInput);
            }
            let mut tx = begin(self, &a).await?;
            let org = a.organization_id()?;
            let op = "connection.check";
            if let Some((connection, Some(operation_id))) =
                idempotent(&mut tx, &a, op, input).await?
            {
                if connection != id {
                    return Err(TenancyFailure::IdempotencyKeyReused);
                }
                let value = operation(&mut tx, org, id, operation_id).await?;
                tx.commit().await.map_err(unavailable)?;
                return Ok(value);
            }
            let current = load_connection(&mut tx, org, id).await?;
            if current.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            cancel_revoked_owner_operations(&mut tx, &a, id).await?;
            reclaim_abandoned_operations(&mut tx, &a, id).await?;
            let active=sqlx::query_scalar::<_,i64>("SELECT count(*) FROM linex.plane_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running')").bind(org.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
            if active >= MAX_PENDING_CONNECTION_OPERATIONS {
                return Err(TenancyFailure::InvalidTransition);
            }
            let (sequence,version):(i64,uuid::Uuid)=sqlx::query_as("UPDATE linex.plane_connections SET check_sequence=check_sequence+1 WHERE organization_id=$1 AND id=$2 RETURNING check_sequence,current_version_id").bind(org.as_uuid()).bind(id.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
            let operation_id = ConnectionOperationId::generate();
            sqlx::query("INSERT INTO linex.plane_connection_operations (id,organization_id,connection_id,credential_version_id,connection_revision,sequence,actor_user_id,administrative,kind,workspace_slug,state,fence,attempts,health,complete,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,'pending',0,0,'unchecked',false,clock_timestamp())").bind(operation_id.as_uuid()).bind(org.as_uuid()).bind(id.as_uuid()).bind(version).bind(expected.get()).bind(sequence).bind(a.actor().as_uuid()).bind(matches!(a,ConnectionAuthority::Administrator{..})).bind(kind.as_str()).bind(workspace).execute(&mut *tx).await.map_err(unavailable)?;
            store_idempotency(&mut tx, &a, op, input, id, Some(operation_id)).await?;
            audit(&mut tx, &a, "connection.check_requested", id).await?;
            let value = operation(&mut tx, org, id, operation_id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(value)
        })
    }
    fn operation(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<ConnectionOperationRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            cancel_revoked_owner_operations(&mut tx, &a, c).await?;
            let value = operation(&mut tx, a.organization_id()?, c, id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(value)
        })
    }
    fn claim(
        &self,
        a: ConnectionAuthority,
        c: ProviderConnectionId,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<ConnectionLease>, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            let org = a.organization_id()?;
            let current = load_connection(&mut tx, org, c).await?;
            let row=sqlx::query("SELECT credential_version_id,connection_revision,fence,attempts,state,lease_until,retry_at,actor_user_id,administrative,clock_timestamp() AS observed_at FROM linex.plane_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$3 FOR UPDATE").bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).fetch_optional(&mut *tx).await.map_err(unavailable)?.ok_or(TenancyFailure::NotFound)?;
            let value = operation(&mut tx, org, c, id).await?;
            if value.state.terminal() {
                tx.commit().await.map_err(unavailable)?;
                return Ok(None);
            }
            let actor: uuid::Uuid = row.try_get("actor_user_id").map_err(internal)?;
            if actor != a.actor().as_uuid()
                || row.try_get::<bool, _>("administrative").map_err(internal)?
                    != matches!(a, ConnectionAuthority::Administrator { .. })
            {
                return Err(TenancyFailure::Forbidden);
            }
            let now = ts(&row, "observed_at")?;
            let attempts: i32 = row.try_get("attempts").map_err(internal)?;
            let revision = Revision::new(row.try_get("connection_revision").map_err(internal)?)
                .map_err(internal)?;
            let decision = decide_claim(
                ClaimFacts {
                    state: value.state,
                    lease_until: optional_ts(&row, "lease_until")?,
                    retry_at: optional_ts(&row, "retry_at")?,
                    attempts: u16::try_from(attempts).map_err(internal)?,
                    revision_is_current: current.revision == revision,
                },
                now,
            );
            if decision == ClaimDecision::Wait {
                tx.commit().await.map_err(unavailable)?;
                return Ok(None);
            }
            if decision == ClaimDecision::Fail {
                sqlx::query("UPDATE linex.plane_connection_operations SET state='failed',health='unavailable',finished_at=clock_timestamp(),lease_until=NULL,retry_at=NULL WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
                append_observation(&mut tx, org, c, id).await?;
                audit(&mut tx, &a, "connection.check_expired", c).await?;
                tx.commit().await.map_err(unavailable)?;
                return Ok(None);
            }
            let fence: i64 = row.try_get("fence").map_err(internal)?;
            sqlx::query("UPDATE linex.plane_connection_operations SET state='running',fence=fence+1,attempts=attempts+1,lease_until=clock_timestamp()+$4*interval '1 second',retry_at=NULL WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).bind(i64::from(CONNECTION_LEASE_SECONDS)).execute(&mut *tx).await.map_err(unavailable)?;
            let value = operation(&mut tx, org, c, id).await?;
            let lease = ConnectionLease {
                operation: value,
                binding: CredentialBinding {
                    organization_id: org,
                    connection_id: c,
                    version_id: CredentialVersionId::from_uuid(
                        row.try_get("credential_version_id").map_err(internal)?,
                    )
                    .map_err(internal)?,
                    credential_type: CredentialType::TicketApiKey,
                },
                connection_revision: revision,
                fence: fence + 1,
                attempt: u16::try_from(attempts + 1).map_err(internal)?,
            };
            validate_lease(&mut tx, &a, &lease).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(Some(lease))
        })
    }
    fn credential(
        &self,
        a: ConnectionAuthority,
        l: ConnectionLease,
    ) -> BoxFuture<'_, Result<EncryptedCredential, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            validate_lease(&mut tx, &a, &l).await?;
            let row=sqlx::query("SELECT algorithm,key_version,nonce,ciphertext FROM linex.plane_credential_versions WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(a.organization_id()?.as_uuid()).bind(l.operation.connection_id.as_uuid()).bind(l.binding.version_id.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
            let value = EncryptedCredential {
                algorithm: row.try_get("algorithm").map_err(internal)?,
                key_version: row.try_get("key_version").map_err(internal)?,
                nonce: row.try_get("nonce").map_err(internal)?,
                ciphertext: row.try_get("ciphertext").map_err(internal)?,
            };
            audit(
                &mut tx,
                &a,
                "connection.credential_use",
                l.operation.connection_id,
            )
            .await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(value)
        })
    }
    fn complete(
        &self,
        a: ConnectionAuthority,
        l: ConnectionLease,
        health: ConnectionHealth,
        projects: Vec<DiscoveredProject>,
        complete: bool,
        retry_seconds: Option<u32>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            validate_lease(&mut tx, &a, &l).await?;
            let org = a.organization_id()?;
            let state = completion_state(
                l.operation.kind,
                health,
                projects.len(),
                complete,
                retry_seconds,
            )?;
            let terminal_retry =
                if retry_seconds.is_none() && health == ConnectionHealth::RateLimited {
                    let (limits, now) = rate_state(&mut tx, org, l.operation.connection_id).await?;
                    Some(
                        limits
                            .resets_at
                            .max(limits.blocked_until)
                            .max(now)
                            .as_offset_datetime(),
                    )
                } else {
                    None
                };
            sqlx::query("UPDATE linex.plane_connection_operations SET state=$4,health=$5,complete=$6,lease_until=NULL,retry_at=CASE WHEN $7::bigint IS NULL THEN $8::timestamptz ELSE clock_timestamp()+$7*interval '1 second' END,finished_at=CASE WHEN $4='pending' THEN NULL ELSE clock_timestamp() END WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(org.as_uuid()).bind(l.operation.connection_id.as_uuid()).bind(l.operation.id.as_uuid()).bind(state.as_str()).bind(health.as_str()).bind(complete).bind(retry_seconds.map(i64::from)).bind(terminal_retry).execute(&mut *tx).await.map_err(unavailable)?;
            if state == ConnectionOperationState::Succeeded {
                for project in projects {
                    sqlx::query("INSERT INTO linex.plane_discovered_projects (organization_id,connection_id,operation_id,external_id,display_name) VALUES ($1,$2,$3,$4,$5)").bind(org.as_uuid()).bind(l.operation.connection_id.as_uuid()).bind(l.operation.id.as_uuid()).bind(project.id).bind(project.name).execute(&mut *tx).await.map_err(unavailable)?;
                }
            }
            if state != ConnectionOperationState::Pending {
                append_observation(&mut tx, org, l.operation.connection_id, l.operation.id).await?;
            }
            audit(
                &mut tx,
                &a,
                "connection.check_completed",
                l.operation.connection_id,
            )
            .await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(())
        })
    }
    fn required_key_versions(&self) -> BoxFuture<'_, Result<Vec<String>, TenancyFailure>> {
        Box::pin(async move {
            let (writer, versions): (Option<String>, Vec<String>) = sqlx::query_as(
                "SELECT gate.key_version, ARRAY(
                    SELECT key_version FROM linex.credential_key_references ORDER BY key_version LIMIT 1025
                 ) FROM linex.credential_key_write_gate gate WHERE gate.singleton",
            )
            .fetch_one(&self.pool)
            .await
            .map_err(unavailable)?;
            if versions.len() > 1024 || writer.is_some_and(|version| !versions.contains(&version)) {
                return Err(TenancyFailure::Unavailable);
            }
            Ok(versions)
        })
    }
}

async fn append_observation(
    tx: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    connection_id: ProviderConnectionId,
    operation_id: ConnectionOperationId,
) -> Result<(), TenancyFailure> {
    sqlx::query("INSERT INTO linex.plane_connection_observations (organization_id,connection_id,operation_id,credential_version_id,connection_revision,sequence,health,checked_at,retry_at) SELECT organization_id,connection_id,id,credential_version_id,connection_revision,sequence,health,clock_timestamp(),retry_at FROM linex.plane_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$3").bind(organization_id.as_uuid()).bind(connection_id.as_uuid()).bind(operation_id.as_uuid()).execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}

pub(crate) async fn rate_state(
    tx: &mut Transaction<'_, Postgres>,
    org: OrganizationId,
    id: ProviderConnectionId,
) -> Result<(RateState, UtcTimestamp), TenancyFailure> {
    let r=sqlx::query("SELECT remaining,resets_at,blocked_until,generation,clock_timestamp() AS observed_at FROM linex.plane_connection_limits WHERE organization_id=$1 AND connection_id=$2 FOR UPDATE").bind(org.as_uuid()).bind(id.as_uuid()).fetch_one(&mut **tx).await.map_err(unavailable)?;
    Ok((
        RateState {
            remaining: u32::try_from(r.try_get::<i32, _>("remaining").map_err(internal)?)
                .map_err(internal)?,
            resets_at: ts(&r, "resets_at")?,
            blocked_until: ts(&r, "blocked_until")?,
            generation: r.try_get("generation").map_err(internal)?,
        },
        ts(&r, "observed_at")?,
    ))
}
pub(crate) async fn save_rate(
    tx: &mut Transaction<'_, Postgres>,
    org: OrganizationId,
    id: ProviderConnectionId,
    s: RateState,
) -> Result<(), TenancyFailure> {
    sqlx::query("UPDATE linex.plane_connection_limits SET remaining=$3,resets_at=$4,blocked_until=$5,generation=$6 WHERE organization_id=$1 AND connection_id=$2").bind(org.as_uuid()).bind(id.as_uuid()).bind(i32::try_from(s.remaining).map_err(internal)?).bind(s.resets_at.as_offset_datetime()).bind(s.blocked_until.as_offset_datetime()).bind(s.generation).execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}
impl ConnectionRequestGate for PostgresPersistence {
    fn reserve(
        &self,
        a: ConnectionAuthority,
        l: ConnectionLease,
        p: RatePolicy,
        priority: RequestPriority,
    ) -> BoxFuture<'_, Result<Admission, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            validate_lease(&mut tx, &a, &l).await?;
            let org = a.organization_id()?;
            let (mut state, now) = rate_state(&mut tx, org, l.operation.connection_id).await?;
            let admission = reserve(&mut state, p, now, priority)?;
            save_rate(&mut tx, org, l.operation.connection_id, state).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(admission)
        })
    }
    fn observe(
        &self,
        a: ConnectionAuthority,
        l: ConnectionLease,
        r: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &a).await?;
            validate_lease(&mut tx, &a, &l).await?;
            let org = a.organization_id()?;
            let (mut state, now) = rate_state(&mut tx, org, l.operation.connection_id).await?;
            observe(&mut state, r, &rate, throttled, now)?;
            save_rate(&mut tx, org, l.operation.connection_id, state).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(())
        })
    }
}
