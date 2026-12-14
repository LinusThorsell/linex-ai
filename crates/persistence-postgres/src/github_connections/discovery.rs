//! Durable App-consent discovery. Discovery records have no repository grant.
use super::{
    Admission, ConnectionAuthority, ConnectionOperationId, ConnectionOperationState,
    CredentialBinding, CredentialVersionId, EncryptedCredential, GitHealthCode, GitHubUserId,
    GitProtocolHashes, PostgresPersistence, RateObservation, RatePolicy, Reservation,
    TenancyFailure, Tx, begin,
    budget::{self, BudgetScope},
    health, internal, now, operation_state, optional_ts, ts, unavailable,
};
use linex_application::{
    BoxFuture,
    connections::limiter::{self, RequestPriority},
    git_connections::{
        discovery::{
            DiscoveryCandidate, GitDiscoveryClaim, GitDiscoveryLease, GitDiscoveryOutcome,
            GitDiscoveryRecord, GitDiscoveryRepository, GitDiscoveryService, StartGitDiscovery,
        },
        state::{MAX_PENDING_GIT_OPERATIONS, admit_operation, authorization_expiry},
    },
    ports::providers::InstallationDiscoveryScope,
};
use sqlx::{Row, postgres::PgRow};

fn admin(authority: &ConnectionAuthority) -> bool {
    matches!(authority, ConnectionAuthority::Administrator { .. })
}

async fn audit_discovery(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    activity: &'static str,
    id: ConnectionOperationId,
) -> Result<(), TenancyFailure> {
    crate::tenancy::append_audit(
        tx,
        authority.actor(),
        if admin(authority) {
            "platform_organization"
        } else {
            "organization"
        },
        Some(authority.organization_id()?),
        activity,
        "github_installation_discovery",
        Some(id.as_uuid()),
        None,
        None,
        match authority {
            ConnectionAuthority::Owner(_) => None,
            ConnectionAuthority::Administrator { reason, .. } => Some(reason),
        },
        authority.correlation_id(),
    )
    .await
}

async fn load(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    id: ConnectionOperationId,
) -> Result<PgRow, TenancyFailure> {
    sqlx::query("SELECT id,app_id,github_user_id,state,health,expires_at,lease_until,fence,
                   material_version,algorithm,key_version,nonce,ciphertext,state_hash,browser_binding_hash
                 FROM linex.github_installation_discoveries
                 WHERE organization_id=$1 AND id=$2 AND actor_user_id=$3 AND administrative=$4 FOR UPDATE")
        .bind(authority.organization_id()?.as_uuid())
        .bind(id.as_uuid())
        .bind(authority.actor().as_uuid())
        .bind(admin(authority))
        .fetch_optional(&mut **tx)
        .await
        .map_err(unavailable)?
        .ok_or(TenancyFailure::NotFound)
}

fn material(
    row: &PgRow,
    authority: &ConnectionAuthority,
    id: ConnectionOperationId,
) -> Result<(CredentialBinding, EncryptedCredential), TenancyFailure> {
    let version =
        CredentialVersionId::from_uuid(row.try_get("material_version").map_err(internal)?)
            .map_err(internal)?;
    Ok((
        GitDiscoveryService::binding(authority, id, version)?,
        EncryptedCredential {
            algorithm: row.try_get("algorithm").map_err(internal)?,
            key_version: row.try_get("key_version").map_err(internal)?,
            nonce: row.try_get("nonce").map_err(internal)?,
            ciphertext: row.try_get("ciphertext").map_err(internal)?,
        },
    ))
}

fn scope(
    row: &PgRow,
    authority: &ConnectionAuthority,
    id: ConnectionOperationId,
) -> Result<InstallationDiscoveryScope, TenancyFailure> {
    Ok(InstallationDiscoveryScope {
        organization_id: authority.organization_id()?,
        attempt_id: id,
        app_id: u64::try_from(row.try_get::<i64, _>("app_id").map_err(internal)?)
            .map_err(internal)?,
        actor: GitHubUserId::new(row.try_get("github_user_id").map_err(internal)?)
            .map_err(internal)?,
    })
}

async fn candidates(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    id: ConnectionOperationId,
) -> Result<Vec<DiscoveryCandidate>, TenancyFailure> {
    sqlx::query_as::<_, (i64, String)>(
        "SELECT installation_id,account_name FROM linex.github_installation_candidates
         WHERE organization_id=$1 AND discovery_id=$2 ORDER BY installation_id LIMIT 1000",
    )
    .bind(authority.organization_id()?.as_uuid())
    .bind(id.as_uuid())
    .fetch_all(&mut **tx)
    .await
    .map(|rows| {
        rows.into_iter()
            .map(|(installation_id, account_name)| DiscoveryCandidate {
                installation_id,
                account_name,
            })
            .collect()
    })
    .map_err(unavailable)
}

async fn record(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    id: ConnectionOperationId,
) -> Result<GitDiscoveryRecord, TenancyFailure> {
    let row = load(tx, authority, id).await?;
    let expires_at = ts(&row, "expires_at")?;
    let observed = now(tx).await?;
    let state = operation_state(row.try_get("state").map_err(internal)?)?;
    let expired = observed >= expires_at
        || (state == ConnectionOperationState::Running
            && optional_ts(&row, "lease_until")?.is_none_or(|lease| observed >= lease));
    let (state, health) = if expired {
        (
            ConnectionOperationState::Failed,
            GitHealthCode::VerificationRequired,
        )
    } else {
        (state, health(row.try_get("health").map_err(internal)?)?)
    };
    Ok(GitDiscoveryRecord {
        id,
        state,
        health,
        expires_at,
        candidates: if state == ConnectionOperationState::Succeeded {
            candidates(tx, authority, id).await?
        } else {
            Vec::new()
        },
    })
}

async fn cleanup_and_admit(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
) -> Result<(), TenancyFailure> {
    let organization = authority.organization_id()?;
    sqlx::query(
        "DELETE FROM linex.github_installation_discoveries WHERE organization_id=$1
         AND actor_user_id=$2 AND id IN (
             SELECT id FROM linex.github_installation_discoveries
             WHERE organization_id=$1 AND actor_user_id=$2 AND expires_at<=clock_timestamp()
             ORDER BY expires_at LIMIT 64
         )",
    )
    .bind(organization.as_uuid())
    .bind(authority.actor().as_uuid())
    .execute(&mut **tx)
    .await
    .map_err(unavailable)?;
    let live: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM (SELECT id FROM linex.github_installation_discoveries
         WHERE organization_id=$1 AND actor_user_id=$2 AND expires_at>clock_timestamp() AND state IN ('pending','running') LIMIT $3) visible",
    ).bind(organization.as_uuid()).bind(authority.actor().as_uuid()).bind(MAX_PENDING_GIT_OPERATIONS)
        .fetch_one(&mut **tx).await.map_err(unavailable)?;
    admit_operation(live)
}

async fn start(
    persistence: &PostgresPersistence,
    authority: ConnectionAuthority,
    command: StartGitDiscovery,
) -> Result<GitDiscoveryRecord, TenancyFailure> {
    if command.envelope.algorithm != "AES-256-GCM"
        || command.envelope.nonce.len() != 12
        || command.envelope.ciphertext.len() != 146
    {
        return Err(TenancyFailure::InvalidInput);
    }
    let app = i64::try_from(command.app_id).map_err(internal)?;
    if app <= 0 {
        return Err(TenancyFailure::InvalidInput);
    }
    let organization = authority.organization_id()?;
    let mut tx = begin(persistence, &authority).await?;
    let input = command.idempotency;
    let lock = i64::from_be_bytes(input.key_hash[..8].try_into().map_err(internal)?);
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
        .bind(lock)
        .execute(&mut *tx)
        .await
        .map_err(unavailable)?;
    // Replace the exact expired key under the lock, irrespective of backlog cleanup.
    sqlx::query(
        "DELETE FROM linex.github_installation_discoveries WHERE organization_id=$1
        AND actor_user_id=$2 AND key_hash=$3 AND expires_at<=clock_timestamp()",
    )
    .bind(organization.as_uuid())
    .bind(authority.actor().as_uuid())
    .bind(input.key_hash.as_slice())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    if let Some((id, fingerprint)) = sqlx::query_as::<_, (uuid::Uuid, Vec<u8>)>(
        "SELECT id,fingerprint FROM linex.github_installation_discoveries
         WHERE organization_id=$1 AND actor_user_id=$2 AND key_hash=$3",
    )
    .bind(organization.as_uuid())
    .bind(authority.actor().as_uuid())
    .bind(input.key_hash.as_slice())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    {
        if fingerprint != input.request_fingerprint {
            return Err(TenancyFailure::IdempotencyKeyReused);
        }
        let existing = record(
            &mut tx,
            &authority,
            ConnectionOperationId::from_uuid(id).map_err(internal)?,
        )
        .await?;
        tx.commit().await.map_err(unavailable)?;
        return Ok(existing);
    }
    cleanup_and_admit(&mut tx, &authority).await?;
    let actor: i64 =
        sqlx::query_scalar("SELECT github_user_id FROM linex.github_identities WHERE user_id=$1")
            .bind(authority.actor().as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(unavailable)?
            .ok_or(TenancyFailure::Forbidden)?;
    crate::key_lifecycle::admit_credential_write(&mut tx, &command.envelope.key_version).await?;
    let observed = now(&mut tx).await?;
    let expires = authorization_expiry(observed)?;
    sqlx::query("INSERT INTO linex.github_installation_discoveries
        (id,organization_id,actor_user_id,github_user_id,app_id,administrative,state,health,
         created_at,expires_at,fence,material_version,state_hash,browser_binding_hash,
         algorithm,key_version,nonce,ciphertext,key_hash,fingerprint)
         VALUES ($1,$2,$3,$4,$5,$6,'pending','unchecked',$7,$8,0,$9,$10,$11,$12,$13,$14,$15,$16,$17)")
        .bind(command.id.as_uuid()).bind(organization.as_uuid()).bind(authority.actor().as_uuid())
        .bind(actor).bind(app).bind(admin(&authority))
        .bind(observed.as_offset_datetime()).bind(expires.as_offset_datetime()).bind(command.material_version.as_uuid())
        .bind(command.hashes.state.as_slice()).bind(command.hashes.browser_binding.as_slice())
        .bind(command.envelope.algorithm).bind(command.envelope.key_version)
        .bind(command.envelope.nonce).bind(command.envelope.ciphertext)
        .bind(input.key_hash.as_slice()).bind(input.request_fingerprint.as_slice())
        .execute(&mut *tx).await.map_err(unavailable)?;
    sqlx::query(
        "INSERT INTO linex.github_app_user_budgets
        (app_id,github_user_id,remaining,resets_at,blocked_until,generation)
        VALUES ($1,$2,0,clock_timestamp(),clock_timestamp(),0) ON CONFLICT DO NOTHING",
    )
    .bind(app)
    .bind(actor)
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    audit_discovery(
        &mut tx,
        &authority,
        "github.discovery.requested",
        command.id,
    )
    .await?;
    let result = record(&mut tx, &authority, command.id).await?;
    tx.commit().await.map_err(unavailable)?;
    Ok(result)
}

async fn claim(
    persistence: &PostgresPersistence,
    authority: ConnectionAuthority,
    id: ConnectionOperationId,
    hashes: GitProtocolHashes,
) -> Result<GitDiscoveryClaim, TenancyFailure> {
    let mut tx = begin(persistence, &authority).await?;
    let row = load(&mut tx, &authority, id).await?;
    if operation_state(row.try_get("state").map_err(internal)?)?
        != ConnectionOperationState::Pending
        || ts(&row, "expires_at")? <= now(&mut tx).await?
        || row.try_get::<Vec<u8>, _>("state_hash").map_err(internal)? != hashes.state
        || row
            .try_get::<Vec<u8>, _>("browser_binding_hash")
            .map_err(internal)?
            != hashes.browser_binding
    {
        return Err(TenancyFailure::Forbidden);
    }
    let scope = scope(&row, &authority, id)?;
    let (binding, envelope) = material(&row, &authority, id)?;
    let fence = sqlx::query_scalar(
        "UPDATE linex.github_installation_discoveries
        SET state='running',fence=fence+1,lease_until=clock_timestamp()+interval '90 seconds',
            state_hash=NULL,browser_binding_hash=NULL,algorithm=NULL,key_version=NULL,nonce=NULL,ciphertext=NULL
        WHERE organization_id=$1 AND id=$2 RETURNING fence",
    )
    .bind(scope.organization_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_one(&mut *tx)
    .await
    .map_err(unavailable)?;
    tx.commit().await.map_err(unavailable)?;
    Ok(GitDiscoveryClaim {
        lease: GitDiscoveryLease { scope, fence },
        binding,
        envelope,
    })
}

async fn require_lease(
    tx: &mut Tx<'_>,
    authority: &ConnectionAuthority,
    lease: GitDiscoveryLease,
) -> Result<(), TenancyFailure> {
    let id = lease.scope.attempt_id;
    let row = load(tx, authority, id).await?;
    let observed = now(tx).await?;
    if scope(&row, authority, id)? != lease.scope
        || row.try_get::<i64, _>("fence").map_err(internal)? != lease.fence
        || operation_state(row.try_get("state").map_err(internal)?)?
            != ConnectionOperationState::Running
        || ts(&row, "expires_at")? <= observed
        || optional_ts(&row, "lease_until")?.is_none_or(|until| until <= observed)
    {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

impl GitDiscoveryRepository for PostgresPersistence {
    fn start(
        &self,
        authority: ConnectionAuthority,
        command: StartGitDiscovery,
    ) -> BoxFuture<'_, Result<GitDiscoveryRecord, TenancyFailure>> {
        Box::pin(start(self, authority, command))
    }
    fn material(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<(CredentialBinding, EncryptedCredential), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            let row = load(&mut tx, &authority, id).await?;
            if operation_state(row.try_get("state").map_err(internal)?)?
                != ConnectionOperationState::Pending
                || ts(&row, "expires_at")? <= now(&mut tx).await?
            {
                return Err(TenancyFailure::InvalidTransition);
            }
            let original = material(&row, &authority, id)?;
            tx.commit().await.map_err(unavailable)?;
            Ok(original)
        })
    }
    fn read(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<GitDiscoveryRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            let result = record(&mut tx, &authority, id).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(result)
        })
    }
    fn claim(
        &self,
        authority: ConnectionAuthority,
        id: ConnectionOperationId,
        hashes: GitProtocolHashes,
    ) -> BoxFuture<'_, Result<GitDiscoveryClaim, TenancyFailure>> {
        Box::pin(claim(self, authority, id, hashes))
    }
    fn finish(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        outcome: GitDiscoveryOutcome,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            require_lease(&mut tx, &authority, lease).await?;
            let scope = lease.scope;
            let (state, health) = match outcome {
                GitDiscoveryOutcome::Verified(candidates) => {
                    let (ids, names): (Vec<_>, Vec<_>) = candidates
                        .into_iter()
                        .map(|candidate| (candidate.installation_id, candidate.account_name))
                        .unzip();
                    sqlx::query("INSERT INTO linex.github_installation_candidates
                         (organization_id,discovery_id,installation_id,account_name)
                         SELECT $1,$2,installation_id,account_name
                         FROM unnest($3::bigint[],$4::text[]) AS candidate(installation_id,account_name)")
                        .bind(scope.organization_id.as_uuid()).bind(scope.attempt_id.as_uuid())
                        .bind(ids).bind(names).execute(&mut *tx).await.map_err(unavailable)?;
                    (ConnectionOperationState::Succeeded, GitHealthCode::Ready)
                }
                GitDiscoveryOutcome::Failed(health) => (ConnectionOperationState::Failed, health),
            };
            sqlx::query(
                "UPDATE linex.github_installation_discoveries
                SET state=$3,health=$4,lease_until=NULL WHERE organization_id=$1 AND id=$2",
            )
            .bind(scope.organization_id.as_uuid())
            .bind(scope.attempt_id.as_uuid())
            .bind(state.as_str())
            .bind(health.as_str())
            .execute(&mut *tx)
            .await
            .map_err(unavailable)?;
            audit_discovery(
                &mut tx,
                &authority,
                "github.discovery.completed",
                scope.attempt_id,
            )
            .await?;
            tx.commit().await.map_err(unavailable)
        })
    }
    fn admit(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<Admission, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            require_lease(&mut tx, &authority, lease).await?;
            let budget = BudgetScope::AppUser {
                app: i64::try_from(lease.scope.app_id).map_err(internal)?,
                user: lease.scope.actor.get(),
            };
            let (mut current, observed) = budget::load(&mut tx, budget).await?;
            let admission =
                limiter::reserve(&mut current, policy, observed, RequestPriority::Routine)?;
            budget::save(&mut tx, budget, current).await?;
            tx.commit().await.map_err(unavailable)?;
            Ok(admission)
        })
    }
    fn recheck(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            require_lease(&mut tx, &authority, lease).await?;
            tx.commit().await.map_err(unavailable)
        })
    }
    fn observe(
        &self,
        authority: ConnectionAuthority,
        lease: GitDiscoveryLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin(self, &authority).await?;
            require_lease(&mut tx, &authority, lease).await?;
            let budget = BudgetScope::AppUser {
                app: i64::try_from(lease.scope.app_id).map_err(internal)?,
                user: lease.scope.actor.get(),
            };
            let (mut current, observed) = budget::load(&mut tx, budget).await?;
            limiter::observe(&mut current, reservation, &rate, throttled, observed)?;
            budget::save(&mut tx, budget, current).await?;
            tx.commit().await.map_err(unavailable)
        })
    }
}
