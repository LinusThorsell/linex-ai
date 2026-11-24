use super::{
    ConnectionAuthority, ConnectionOperationId, ConnectionOperationState, CreateGitAuthorization,
    CredentialBinding, EncryptedCredential, GitAuthorizationClaim, GitAuthorizationOutcome,
    GitConnectionRecord, GitHealthCode, GitHubUserId, GitLease, GitOperationRecord,
    GitProtocolHashes, IdempotencyInput, OrganizationId, PostgresPersistence, ProviderConnectionId,
    TenancyFailure, Tx, audit, begin, connection, internal, lease, load_connection, load_operation,
    material, now, operation, optional_ts, unavailable, validate_lease,
};
use linex_application::git_connections::{
    PermissionRequirement,
    state::{
        GitAuthorizationMode, MAX_PENDING_GIT_OPERATIONS, admit_operation, authorization_expiry,
        validate_authorization_request,
    },
};
use sqlx::Row;

pub(super) async fn idempotent(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    kind: &str,
    input: IdempotencyInput,
) -> Result<Option<(ProviderConnectionId, ConnectionOperationId)>, TenancyFailure> {
    let lock = i64::from_be_bytes(input.key_hash[..8].try_into().map_err(internal)?);
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
        .bind(lock)
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    sqlx::query("DELETE FROM linex.github_connection_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND operation=$3 AND key_hash=$4 AND expires_at<=clock_timestamp()")
        .bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(kind).bind(input.key_hash.as_slice()).execute(&mut **tx).await.map_err(unavailable)?;
    let row=sqlx::query("SELECT fingerprint,connection_id,operation_id FROM linex.github_connection_idempotency WHERE organization_id=$1 AND actor_user_id=$2 AND operation=$3 AND key_hash=$4")
        .bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(kind).bind(input.key_hash.as_slice()).fetch_optional(&mut **tx).await.map_err(unavailable)?;
    row.map(|row| {
        if row.try_get::<Vec<u8>, _>("fingerprint").map_err(internal)? != input.request_fingerprint
        {
            return Err(TenancyFailure::IdempotencyKeyReused);
        }
        Ok((
            ProviderConnectionId::from_uuid(row.try_get("connection_id").map_err(internal)?)
                .map_err(internal)?,
            ConnectionOperationId::from_uuid(row.try_get("operation_id").map_err(internal)?)
                .map_err(internal)?,
        ))
    })
    .transpose()
}
pub(super) async fn store_idempotency(
    tx: &mut Tx<'_>,
    a: &ConnectionAuthority,
    kind: &str,
    input: IdempotencyInput,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<(), TenancyFailure> {
    sqlx::query("INSERT INTO linex.github_connection_idempotency (organization_id,actor_user_id,operation,key_hash,fingerprint,connection_id,operation_id,expires_at) VALUES ($1,$2,$3,$4,$5,$6,$7,clock_timestamp()+interval '24 hours')")
        .bind(a.organization_id()?.as_uuid()).bind(a.actor().as_uuid()).bind(kind).bind(input.key_hash.as_slice()).bind(input.request_fingerprint.as_slice()).bind(c.as_uuid()).bind(id.as_uuid()).execute(&mut **tx).await.map_err(unavailable)?;
    Ok(())
}
pub(super) async fn start(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    command: CreateGitAuthorization,
) -> Result<(GitConnectionRecord, GitOperationRecord), TenancyFailure> {
    validate_authorization_request(&command)?;
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    if let Some((c, id)) = idempotent(&mut tx, &a, "github.authorize", command.idempotency).await? {
        let record = connection(&load_connection(&mut tx, org, c).await?)?;
        let op = operation(&load_operation(&mut tx, org, c, id).await?)?;
        tx.commit().await.map_err(unavailable)?;
        return Ok((record, op));
    }
    let c = match command.mode {
        GitAuthorizationMode::Connect {
            id,
            installation_id,
            display_name,
        } => {
            let exists=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.github_connections WHERE organization_id=$1 AND app_id=$2 AND installation_id=$3 AND removed_at IS NULL)").bind(org.as_uuid()).bind(command.app_id).bind(installation_id).fetch_one(&mut *tx).await.map_err(unavailable)?;
            if exists {
                return Err(TenancyFailure::InvalidTransition);
            }
            sqlx::query("INSERT INTO linex.github_connections (id,organization_id,app_id,installation_id,display_name,state,revision,generation,check_sequence,created_at) VALUES ($1,$2,$3,$4,$5,'pending',1,0,0,clock_timestamp())")
                .bind(id.as_uuid()).bind(org.as_uuid()).bind(command.app_id).bind(installation_id).bind(display_name).execute(&mut *tx).await.map_err(unavailable)?;
            id
        }
        GitAuthorizationMode::Refresh { id, expected } => {
            let parent = load_connection(&mut tx, org, id).await?;
            if parent.try_get::<i64, _>("revision").map_err(internal)? != expected.get() {
                return Err(TenancyFailure::RevisionConflict);
            }
            if parent.try_get::<i64, _>("app_id").map_err(internal)? != command.app_id {
                return Err(TenancyFailure::InvalidTransition);
            }
            id
        }
    };
    super::checks::reclaim(&mut tx, &a, c).await?;
    let pending=sqlx::query_scalar::<_,i64>("SELECT count(*) FROM (SELECT id FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND state IN ('pending','running') LIMIT $3) bounded")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(MAX_PENDING_GIT_OPERATIONS).fetch_one(&mut *tx).await.map_err(unavailable)?;
    admit_operation(pending)?;
    let github_user_id = sqlx::query_scalar::<_, i64>(
        "SELECT github_user_id FROM linex.github_identities WHERE user_id=$1",
    )
    .bind(a.actor().as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .ok_or(TenancyFailure::Forbidden)?;
    let (revision,generation,sequence):(i64,i64,i64)=sqlx::query_as("UPDATE linex.github_connections SET check_sequence=check_sequence+1 WHERE organization_id=$1 AND id=$2 RETURNING revision,generation,check_sequence")
        .bind(org.as_uuid()).bind(c.as_uuid()).fetch_one(&mut *tx).await.map_err(unavailable)?;
    sqlx::query("INSERT INTO linex.credential_key_references (key_version) VALUES ($1) ON CONFLICT DO NOTHING").bind(&command.envelope.key_version).execute(&mut *tx).await.map_err(unavailable)?;
    let observed = now(&mut tx).await?;
    let expires = authorization_expiry(observed)?;
    sqlx::query("INSERT INTO linex.github_connection_operations (id,organization_id,connection_id,kind,connection_revision,connection_generation,sequence,actor_user_id,github_user_id,administrative,state,health,fence,attempts,created_at,expires_at,material_id,state_hash,browser_binding_hash,algorithm,key_version,nonce,ciphertext) VALUES ($1,$2,$3,'authorize',$4,$5,$6,$7,$8,$9,'pending','unchecked',0,0,$10,$11,$12,$13,$14,$15,$16,$17,$18)")
        .bind(command.id.as_uuid()).bind(org.as_uuid()).bind(c.as_uuid()).bind(revision).bind(generation).bind(sequence).bind(a.actor().as_uuid()).bind(github_user_id).bind(matches!(a,ConnectionAuthority::Administrator{..}))
        .bind(observed.as_offset_datetime()).bind(expires.as_offset_datetime()).bind(command.verifier_version.as_uuid()).bind(command.hashes.state.as_slice()).bind(command.hashes.browser_binding.as_slice()).bind(command.envelope.algorithm).bind(command.envelope.key_version).bind(command.envelope.nonce).bind(command.envelope.ciphertext).execute(&mut *tx).await.map_err(unavailable)?;
    sqlx::query("INSERT INTO linex.github_app_user_budgets (app_id,github_user_id,remaining,resets_at,blocked_until,generation) VALUES ($1,$2,0,clock_timestamp(),clock_timestamp(),0) ON CONFLICT DO NOTHING")
        .bind(command.app_id).bind(github_user_id).execute(&mut *tx).await.map_err(unavailable)?;
    store_idempotency(
        &mut tx,
        &a,
        "github.authorize",
        command.idempotency,
        c,
        command.id,
    )
    .await?;
    audit(&mut tx, &a, "github.connection.authorization_requested", c).await?;
    let parent = connection(&load_connection(&mut tx, org, c).await?)?;
    let op = operation(&load_operation(&mut tx, org, c, command.id).await?)?;
    tx.commit().await.map_err(unavailable)?;
    Ok((parent, op))
}
fn require_actor(
    row: &sqlx::postgres::PgRow,
    a: &ConnectionAuthority,
) -> Result<(), TenancyFailure> {
    if row
        .try_get::<uuid::Uuid, _>("actor_user_id")
        .map_err(internal)?
        != a.actor().as_uuid()
        || row.try_get::<bool, _>("administrative").map_err(internal)?
            != matches!(a, ConnectionAuthority::Administrator { .. })
    {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}
pub(super) async fn read_material(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
) -> Result<(CredentialBinding, EncryptedCredential), TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    let parent = load_connection(&mut tx, org, c).await?;
    let row = load_operation(&mut tx, org, c, id).await?;
    require_actor(&row, &a)?;
    let observed = now(&mut tx).await?;
    if row.try_get::<&str, _>("kind").map_err(internal)? != "authorize"
        || row.try_get::<&str, _>("state").map_err(internal)? != "pending"
        || optional_ts(&row, "expires_at")?.is_none_or(|t| t <= observed)
        || row
            .try_get::<i64, _>("connection_revision")
            .map_err(internal)?
            != parent.try_get::<i64, _>("revision").map_err(internal)?
        || row
            .try_get::<i64, _>("connection_generation")
            .map_err(internal)?
            != parent.try_get::<i64, _>("generation").map_err(internal)?
    {
        return Err(TenancyFailure::InvalidTransition);
    }
    let material = material(&row, org, c)?;
    audit(&mut tx, &a, "github.connection.authorization_resume", c).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(material)
}

pub(super) async fn claim(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
    hashes: GitProtocolHashes,
) -> Result<GitAuthorizationClaim, TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    let parent = load_connection(&mut tx, org, c).await?;
    let row = load_operation(&mut tx, org, c, id).await?;
    require_actor(&row, &a)?;
    let observed = now(&mut tx).await?;
    if row.try_get::<&str, _>("kind").map_err(internal)? != "authorize"
        || operation(&row)?.state != ConnectionOperationState::Pending
        || optional_ts(&row, "expires_at")?.is_none_or(|t| t <= observed)
        || row.try_get::<Vec<u8>, _>("state_hash").map_err(internal)? != hashes.state
        || row
            .try_get::<Vec<u8>, _>("browser_binding_hash")
            .map_err(internal)?
            != hashes.browser_binding
        || row
            .try_get::<i64, _>("connection_revision")
            .map_err(internal)?
            != parent.try_get::<i64, _>("revision").map_err(internal)?
        || row
            .try_get::<i64, _>("connection_generation")
            .map_err(internal)?
            != parent.try_get::<i64, _>("generation").map_err(internal)?
    {
        return Err(TenancyFailure::Forbidden);
    }
    let (binding, envelope) = material(&row, org, c)?;
    sqlx::query("UPDATE linex.github_connection_operations SET state='running',fence=fence+1,attempts=1,lease_until=clock_timestamp()+interval '90 seconds',algorithm=NULL,key_version=NULL,nonce=NULL,ciphertext=NULL WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).execute(&mut *tx).await.map_err(unavailable)?;
    let row = load_operation(&mut tx, org, c, id).await?;
    let claim = GitAuthorizationClaim {
        lease: lease(&row, &parent)?,
        binding,
        envelope,
        github_user_id: GitHubUserId::new(row.try_get("github_user_id").map_err(internal)?)
            .map_err(internal)?,
        expected_account_id: parent.try_get("account_id").map_err(internal)?,
    };
    audit(&mut tx, &a, "github.connection.authorization_claimed", c).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(claim)
}

pub(super) async fn append_observation(
    tx: &mut Tx<'_>,
    org: OrganizationId,
    c: ProviderConnectionId,
    id: ConnectionOperationId,
    permissions: &[PermissionRequirement],
    missing: &[PermissionRequirement],
) -> Result<(), TenancyFailure> {
    sqlx::query("INSERT INTO linex.github_connection_observations (organization_id,connection_id,operation_id,repository_id,health,observed_at,retry_at) SELECT organization_id,connection_id,id,repository_id,health,clock_timestamp(),retry_at FROM linex.github_connection_operations WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).execute(&mut **tx).await.map_err(unavailable)?;
    for (requirements, is_missing) in [(permissions, false), (missing, true)] {
        for requirement in requirements {
            let level = match requirement.level {
                linex_application::git_connections::PermissionLevel::Read => "read",
                linex_application::git_connections::PermissionLevel::Write => "write",
            };
            sqlx::query("INSERT INTO linex.github_permission_observations (organization_id,connection_id,operation_id,permission,level,missing) VALUES ($1,$2,$3,$4,$5,$6)")
                .bind(org.as_uuid()).bind(c.as_uuid()).bind(id.as_uuid()).bind(requirement.permission.as_str()).bind(level).bind(is_missing).execute(&mut **tx).await.map_err(unavailable)?;
        }
    }
    Ok(())
}

pub(super) async fn finish(
    p: &PostgresPersistence,
    a: ConnectionAuthority,
    l: GitLease,
    outcome: GitAuthorizationOutcome,
) -> Result<(), TenancyFailure> {
    let mut tx = begin(p, &a).await?;
    let org = a.organization_id()?;
    validate_lease(&mut tx, &a, &l).await?;
    let (state, health, permissions) = match outcome {
        GitAuthorizationOutcome::Failed(code) => ("failed", code, Vec::new()),
        GitAuthorizationOutcome::Verified(snapshot) => {
            let parent = load_connection(&mut tx, org, l.connection_id).await?;
            if parent
                .try_get::<Option<i64>, _>("account_id")
                .map_err(internal)?
                .is_some_and(|id| id != snapshot.account_id())
            {
                return Err(TenancyFailure::Forbidden);
            }
            let repositories = snapshot.repositories();
            let ids: Vec<_> = repositories
                .iter()
                .map(|r| r.resource.id.as_str().parse::<i64>().map_err(internal))
                .collect::<Result<_, _>>()?;
            let names: Vec<_> = repositories
                .iter()
                .map(|r| r.display_name.as_str().to_owned())
                .collect();
            let branches: Vec<_> = repositories
                .iter()
                .map(|r| r.default_ref.as_ref().map(|v| v.as_str().to_owned()))
                .collect();
            let archived: Vec<_> = repositories.iter().map(|r| r.archived).collect();
            let disabled: Vec<_> = repositories.iter().map(|r| r.disabled).collect();
            sqlx::query("UPDATE linex.github_repositories SET health='removed',invalidated_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2 AND NOT (external_id=ANY($3))")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(&ids).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO linex.github_repositories (organization_id,connection_id,external_id,display_name,default_branch,archived,disabled,health,verified_operation_id) SELECT $1,$2,x.id,x.name,x.branch,x.archived,x.disabled,'unchecked',$3 FROM UNNEST($4::bigint[],$5::text[],$6::text[],$7::boolean[],$8::boolean[]) AS x(id,name,branch,archived,disabled) ON CONFLICT (organization_id,connection_id,external_id) DO UPDATE SET display_name=EXCLUDED.display_name,default_branch=EXCLUDED.default_branch,archived=EXCLUDED.archived,disabled=EXCLUDED.disabled,health='unchecked',verified_operation_id=EXCLUDED.verified_operation_id,latest_operation_id=NULL,checked_at=NULL,invalidated_at=NULL")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(&ids).bind(&names).bind(&branches).bind(&archived).bind(&disabled).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO linex.github_repository_selections (organization_id,connection_id,operation_id,repository_id,display_name,default_branch,archived,disabled) SELECT $1,$2,$3,x.id,x.name,x.branch,x.archived,x.disabled FROM UNNEST($4::bigint[],$5::text[],$6::text[],$7::boolean[],$8::boolean[]) AS x(id,name,branch,archived,disabled)")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(&ids).bind(&names).bind(&branches).bind(&archived).bind(&disabled).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("UPDATE linex.github_connections SET state='active',revision=revision+1,generation=generation+1,account_id=$3,account_name=$4,verified_at=clock_timestamp() WHERE organization_id=$1 AND id=$2")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(snapshot.account_id()).bind(snapshot.account_name()).execute(&mut *tx).await.map_err(unavailable)?;
            super::invalidate_task_git_bindings(&mut tx, org, l.connection_id, None).await?;
            sqlx::query("INSERT INTO linex.github_installation_routes (organization_id,connection_id,app_id,installation_id) VALUES ($1,$2,$3,$4) ON CONFLICT DO NOTHING")
                .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(l.app_id).bind(l.installation_id).execute(&mut *tx).await.map_err(unavailable)?;
            sqlx::query("INSERT INTO linex.github_installation_budgets (app_id,installation_id,remaining,resets_at,blocked_until,generation) VALUES ($1,$2,0,clock_timestamp(),clock_timestamp(),0) ON CONFLICT DO NOTHING")
                .bind(l.app_id).bind(l.installation_id).execute(&mut *tx).await.map_err(unavailable)?;
            super::checks::cancel_other_operations(
                &mut tx,
                &a,
                l.connection_id,
                Some(l.operation_id),
                GitHealthCode::VerificationRequired,
            )
            .await?;
            (
                "succeeded",
                GitHealthCode::Unchecked,
                snapshot.permissions().to_vec(),
            )
        }
    };
    sqlx::query("UPDATE linex.github_connection_operations SET state=$4,health=$5,lease_until=NULL,retry_at=NULL,finished_at=clock_timestamp() WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
        .bind(org.as_uuid()).bind(l.connection_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(state).bind(health.as_str()).execute(&mut *tx).await.map_err(unavailable)?;
    append_observation(
        &mut tx,
        org,
        l.connection_id,
        l.operation_id,
        &permissions,
        &[],
    )
    .await?;
    audit(
        &mut tx,
        &a,
        "github.connection.authorization_completed",
        l.connection_id,
    )
    .await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(())
}
