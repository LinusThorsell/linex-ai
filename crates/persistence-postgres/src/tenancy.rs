//! RLS-bound organization, membership, audit, idempotency, and suspension operations.

use linex_application::{
    AddMembershipCommand, AuthenticatedUserContext, BoxFuture, CleanupBatchSize,
    CreateOrganizationCommand, CurrentOrganizationRecord, EligibleUserFacts, IdempotencyOperation,
    MembershipAuthorization, MembershipCreation, MembershipMutationPlan, MembershipPagePosition,
    MembershipRecord, OrganizationCreation, OrganizationMemberContext, OrganizationOwnerContext,
    OrganizationPagePosition, OrganizationRecord, Page, PlatformAdminContext,
    PlatformGlobalAdministrationRepository, PlatformOrganizationAdministrationRepository,
    PlatformScope, TenancyFailure, TenantOrganizationRepository, UserRecord,
    UserSelfTenancyRepository, decide_email_admission, decide_email_admission_cardinality,
    decide_membership_mutation, plan_membership_mutation,
};
use linex_domain::{
    AdministrativeReason, AuditEventId, MembershipId, OrganizationId, OrganizationName,
    OrganizationRole, OrganizationState, ProjectId, ProjectRoleAssignmentId, Revision, UserId,
    UserState, UtcTimestamp,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sqlx::{Postgres, Row, Transaction};

use crate::{
    PostgresPersistence,
    authorization::increment_generation,
    context::{begin_member, begin_platform, begin_user_self, lock_user_state},
    session::revoke_all_for_user_in_transaction,
};

const EMAIL_LOCK_SEED: i64 = 5_497_007_652_289_077_581;
const ADMIN_STATE_LOCK: i64 = 5_497_007_652_289_077_582;
const PAGE_EXTRA: u16 = 1;

fn unavailable() -> TenancyFailure {
    TenancyFailure::Unavailable
}

fn timestamp(row: &sqlx::postgres::PgRow, name: &str) -> Result<UtcTimestamp, TenancyFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(name).map_err(|_| TenancyFailure::Internal)?)
        .map_err(|_| TenancyFailure::Internal)
}

fn revision(value: i64) -> Result<Revision, TenancyFailure> {
    Revision::new(value).map_err(|_| TenancyFailure::Internal)
}

fn organization_state(value: &str) -> Result<OrganizationState, TenancyFailure> {
    match value {
        "active" => Ok(OrganizationState::Active),
        "suspended" => Ok(OrganizationState::Suspended),
        _ => Err(TenancyFailure::Internal),
    }
}

fn user_state(value: &str) -> Result<UserState, TenancyFailure> {
    match value {
        "active" => Ok(UserState::Active),
        "suspended" => Ok(UserState::Suspended),
        _ => Err(TenancyFailure::Internal),
    }
}

fn role(value: &str) -> Result<OrganizationRole, TenancyFailure> {
    match value {
        "owner" => Ok(OrganizationRole::Owner),
        "member" => Ok(OrganizationRole::Member),
        _ => Err(TenancyFailure::Internal),
    }
}

fn organization_from_row(
    row: &sqlx::postgres::PgRow,
) -> Result<OrganizationRecord, TenancyFailure> {
    Ok(OrganizationRecord {
        id: OrganizationId::from_uuid(row.try_get("id").map_err(|_| TenancyFailure::Internal)?)
            .map_err(|_| TenancyFailure::Internal)?,
        display_name: row
            .try_get("display_name")
            .map_err(|_| TenancyFailure::Internal)?,
        state: organization_state(
            row.try_get("lifecycle_state")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        revision: revision(
            row.try_get("revision")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
        created_by: UserId::from_uuid(
            row.try_get("created_by_user_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        suspended_at: row
            .try_get::<Option<time::OffsetDateTime>, _>("suspended_at")
            .map_err(|_| TenancyFailure::Internal)?
            .map(UtcTimestamp::from_offset_datetime)
            .transpose()
            .map_err(|_| TenancyFailure::Internal)?,
    })
}

fn membership_from_row(row: &sqlx::postgres::PgRow) -> Result<MembershipRecord, TenancyFailure> {
    Ok(MembershipRecord {
        id: MembershipId::from_uuid(row.try_get("id").map_err(|_| TenancyFailure::Internal)?)
            .map_err(|_| TenancyFailure::Internal)?,
        organization_id: OrganizationId::from_uuid(
            row.try_get("organization_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        user_id: UserId::from_uuid(
            row.try_get("user_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        github_login: row.try_get("login").map_err(|_| TenancyFailure::Internal)?,
        display_name: row
            .try_get("display_name")
            .map_err(|_| TenancyFailure::Internal)?,
        role: role(row.try_get("role").map_err(|_| TenancyFailure::Internal)?)?,
        revision: revision(
            row.try_get("revision")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        created_at: timestamp(row, "created_at")?,
        user_state: user_state(
            row.try_get("user_state")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
    })
}

fn user_from_row(row: &sqlx::postgres::PgRow) -> Result<UserRecord, TenancyFailure> {
    Ok(UserRecord {
        id: UserId::from_uuid(row.try_get("id").map_err(|_| TenancyFailure::Internal)?)
            .map_err(|_| TenancyFailure::Internal)?,
        github_login: row.try_get("login").map_err(|_| TenancyFailure::Internal)?,
        display_name: row
            .try_get("display_name")
            .map_err(|_| TenancyFailure::Internal)?,
        state: user_state(
            row.try_get("lifecycle_state")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        revision: revision(
            row.try_get("revision")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
        suspended_at: row
            .try_get::<Option<time::OffsetDateTime>, _>("suspended_at")
            .map_err(|_| TenancyFailure::Internal)?
            .map(UtcTimestamp::from_offset_datetime)
            .transpose()
            .map_err(|_| TenancyFailure::Internal)?,
    })
}

async fn lock_email(
    transaction: &mut Transaction<'_, Postgres>,
    normalized_email: &str,
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "SELECT pg_catalog.pg_advisory_xact_lock(\
            pg_catalog.hashtextextended($1, $2))",
    )
    .bind(normalized_email)
    .bind(EMAIL_LOCK_SEED)
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(())
}

pub(crate) async fn lock_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    hash: &[u8; 32],
) -> Result<(), TenancyFailure> {
    let key = i64::from_be_bytes(hash[..8].try_into().map_err(|_| TenancyFailure::Internal)?);
    sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
        .bind(key)
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    Ok(())
}

async fn delete_expired_platform_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    actor: UserId,
    key_hash: &[u8; 32],
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "DELETE FROM linex.platform_idempotency_records \
         WHERE actor_user_id = $1 AND operation = $2 AND key_hash = $3 \
           AND expires_at <= transaction_timestamp()",
    )
    .bind(actor.as_uuid())
    .bind(IdempotencyOperation::OrganizationCreate.as_str())
    .bind(key_hash.as_slice())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(())
}

pub(crate) async fn delete_expired_organization_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    actor: UserId,
    operation: IdempotencyOperation,
    key_hash: &[u8; 32],
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "DELETE FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = $3 AND key_hash = $4 \
           AND expires_at <= transaction_timestamp()",
    )
    .bind(organization_id.as_uuid())
    .bind(actor.as_uuid())
    .bind(operation.as_str())
    .bind(key_hash.as_slice())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(())
}

pub(crate) async fn purge_expired_platform_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    batch_size: CleanupBatchSize,
) -> Result<u64, TenancyFailure> {
    let result = sqlx::query(
        "WITH expired AS (\
            SELECT id FROM linex.platform_idempotency_records \
            WHERE $1::integer BETWEEN 1 AND 1000 \
              AND expires_at <= transaction_timestamp() \
            ORDER BY expires_at, id LIMIT $1 FOR UPDATE SKIP LOCKED\
         ) \
         DELETE FROM linex.platform_idempotency_records AS record \
         USING expired WHERE record.id = expired.id",
    )
    .bind(batch_size.get())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(result.rows_affected())
}

pub(crate) async fn purge_expired_organization_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    batch_size: CleanupBatchSize,
) -> Result<u64, TenancyFailure> {
    let result = sqlx::query(
        "WITH expired AS (\
            SELECT id FROM linex.organization_idempotency_records \
            WHERE $1::integer BETWEEN 1 AND 1000 \
              AND expires_at <= transaction_timestamp() \
            ORDER BY expires_at, id LIMIT $1 FOR UPDATE SKIP LOCKED\
         ) \
         DELETE FROM linex.organization_idempotency_records AS record \
         USING expired WHERE record.id = expired.id",
    )
    .bind(batch_size.get())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(result.rows_affected())
}

async fn eligible_user_rows(
    transaction: &mut Transaction<'_, Postgres>,
    normalized_email: &str,
) -> Result<Vec<EligibleUserFacts>, TenancyFailure> {
    sqlx::query(
        "SELECT account.id, account.lifecycle_state, identity.login, identity.display_name \
         FROM linex.github_verified_emails email \
         JOIN linex.users account ON account.id = email.user_id \
         JOIN linex.github_identities identity ON identity.user_id = account.id \
         WHERE email.normalized_email = $1 ORDER BY account.id LIMIT 2",
    )
    .bind(normalized_email)
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .into_iter()
    .map(|row| {
        Ok(EligibleUserFacts {
            id: UserId::from_uuid(row.try_get("id").map_err(|_| TenancyFailure::Internal)?)
                .map_err(|_| TenancyFailure::Internal)?,
            github_login: row.try_get("login").map_err(|_| TenancyFailure::Internal)?,
            display_name: row
                .try_get("display_name")
                .map_err(|_| TenancyFailure::Internal)?,
            state: user_state(
                row.try_get("lifecycle_state")
                    .map_err(|_| TenancyFailure::Internal)?,
            )?,
        })
    })
    .collect()
}

async fn eligible_user(
    transaction: &mut Transaction<'_, Postgres>,
    normalized_email: &str,
) -> Result<(UserId, String, Option<String>), TenancyFailure> {
    lock_email(transaction, normalized_email).await?;
    sqlx::query("SELECT pg_catalog.set_config('linex.eligible_email', $1, true)")
        .bind(normalized_email)
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    let result = async {
        let initial = eligible_user_rows(transaction, normalized_email).await?;
        let candidate = decide_email_admission_cardinality(&initial)?.user_id();
        let locked_state = lock_user_state(transaction, candidate)
            .await
            .map_err(|_| unavailable())?;
        let confirmed = eligible_user_rows(transaction, normalized_email).await?;
        let admitted = decide_email_admission(&initial, locked_state, &confirmed)?;
        Ok((admitted.id, admitted.github_login, admitted.display_name))
    }
    .await;
    let cleared = sqlx::query("SELECT pg_catalog.set_config('linex.eligible_email', '', true)")
        .execute(&mut **transaction)
        .await;
    let result = result?;
    cleared.map_err(|_| unavailable())?;
    Ok(result)
}

pub(crate) async fn require_member(
    transaction: &mut Transaction<'_, Postgres>,
    context: OrganizationMemberContext,
) -> Result<(), TenancyFailure> {
    let organization = sqlx::query_scalar::<_, uuid::Uuid>(
        "SELECT id FROM linex.organizations \
         WHERE id = $1 AND lifecycle_state = 'active' FOR KEY SHARE",
    )
    .bind(context.organization_id().as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    if organization.is_none() {
        return Err(TenancyFailure::NotFound);
    }
    let current = sqlx::query_scalar::<_, String>(
        "SELECT role FROM linex.organization_memberships \
         WHERE id = $1 AND organization_id = $2 AND user_id = $3",
    )
    .bind(context.membership_id().as_uuid())
    .bind(context.organization_id().as_uuid())
    .bind(context.user_id().as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    if role(&current)? != context.role() {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

pub(crate) async fn require_owner_for_update(
    transaction: &mut Transaction<'_, Postgres>,
    context: OrganizationOwnerContext,
) -> Result<(), TenancyFailure> {
    let state = sqlx::query_scalar::<_, String>(
        "SELECT lifecycle_state FROM linex.organizations WHERE id = $1 FOR UPDATE",
    )
    .bind(context.organization_id().as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    if state != "active" {
        return Err(TenancyFailure::OrganizationSuspended);
    }
    let current_role = sqlx::query_scalar::<_, String>(
        "SELECT role FROM linex.organization_memberships \
         WHERE id = $1 AND organization_id = $2 AND user_id = $3",
    )
    .bind(context.membership_id().as_uuid())
    .bind(context.organization_id().as_uuid())
    .bind(context.user_id().as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    if role(&current_role)? != OrganizationRole::Owner {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(())
}

fn scoped_organization(context: PlatformAdminContext) -> Result<OrganizationId, TenancyFailure> {
    match context.scope() {
        PlatformScope::Organization(id) => Ok(id),
        PlatformScope::Global => Err(TenancyFailure::Internal),
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "the final audit tuple keeps every security-relevant field explicit at each call site"
)]
pub(crate) async fn append_audit(
    transaction: &mut Transaction<'_, Postgres>,
    actor: UserId,
    effective_scope: &'static str,
    organization_id: Option<OrganizationId>,
    action: &'static str,
    target_type: &'static str,
    target_id: Option<uuid::Uuid>,
    before: Option<Value>,
    after: Option<Value>,
    reason: Option<&AdministrativeReason>,
    correlation_id: linex_domain::CorrelationId,
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "INSERT INTO linex.audit_events (\
            id, actor_type, actor_user_id, effective_scope, organization_id, action, \
            target_type, target_id, before_state, after_state, reason, correlation_id, occurred_at\
         ) VALUES (\
            $1, 'authenticated_user', $2, $3, $4, $5, $6, $7, \
            $8::jsonb, $9::jsonb, $10, $11, transaction_timestamp()\
         )",
    )
    .bind(AuditEventId::generate().as_uuid())
    .bind(actor.as_uuid())
    .bind(effective_scope)
    .bind(organization_id.map(OrganizationId::as_uuid))
    .bind(action)
    .bind(target_type)
    .bind(target_id)
    .bind(before.map(|value| value.to_string()))
    .bind(after.map(|value| value.to_string()))
    .bind(reason.map(AdministrativeReason::as_str))
    .bind(correlation_id.as_uuid())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct StoredOrganization {
    id: String,
    display_name: String,
    state: String,
    revision: i64,
    created_at: String,
    updated_at: String,
    created_by: String,
    suspended_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct StoredMembership {
    id: String,
    organization_id: String,
    user_id: String,
    github_login: String,
    display_name: Option<String>,
    role: String,
    revision: i64,
    created_at: String,
    user_state: String,
}

#[derive(Serialize, Deserialize)]
struct StoredOrganizationCreation {
    organization: StoredOrganization,
    first_owner: StoredMembership,
}

fn store_organization(value: &OrganizationRecord) -> StoredOrganization {
    StoredOrganization {
        id: value.id.to_string(),
        display_name: value.display_name.clone(),
        state: value.state.as_str().to_owned(),
        revision: value.revision.get(),
        created_at: value.created_at.to_string(),
        updated_at: value.updated_at.to_string(),
        created_by: value.created_by.to_string(),
        suspended_at: value.suspended_at.map(|value| value.to_string()),
    }
}

fn store_membership(value: &MembershipRecord) -> StoredMembership {
    StoredMembership {
        id: value.id.to_string(),
        organization_id: value.organization_id.to_string(),
        user_id: value.user_id.to_string(),
        github_login: value.github_login.clone(),
        display_name: value.display_name.clone(),
        role: value.role.as_str().to_owned(),
        revision: value.revision.get(),
        created_at: value.created_at.to_string(),
        user_state: value.user_state.as_str().to_owned(),
    }
}

fn restore_organization(value: StoredOrganization) -> Result<OrganizationRecord, TenancyFailure> {
    Ok(OrganizationRecord {
        id: value.id.parse().map_err(|_| TenancyFailure::Internal)?,
        display_name: value.display_name,
        state: organization_state(&value.state)?,
        revision: revision(value.revision)?,
        created_at: value
            .created_at
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        updated_at: value
            .updated_at
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        created_by: value
            .created_by
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        suspended_at: value
            .suspended_at
            .map(|value| value.parse().map_err(|_| TenancyFailure::Internal))
            .transpose()?,
    })
}

fn restore_membership(value: StoredMembership) -> Result<MembershipRecord, TenancyFailure> {
    Ok(MembershipRecord {
        id: value.id.parse().map_err(|_| TenancyFailure::Internal)?,
        organization_id: value
            .organization_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        user_id: value
            .user_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        github_login: value.github_login,
        display_name: value.display_name,
        role: role(&value.role)?,
        revision: revision(value.revision)?,
        created_at: value
            .created_at
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        user_state: user_state(&value.user_state)?,
    })
}

async fn organization_by_id(
    transaction: &mut Transaction<'_, Postgres>,
    id: OrganizationId,
) -> Result<OrganizationRecord, TenancyFailure> {
    let row = sqlx::query(
        "SELECT id, display_name, lifecycle_state, revision, created_at, updated_at, \
            created_by_user_id, suspended_at FROM linex.organizations WHERE id = $1",
    )
    .bind(id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    organization_from_row(&row)
}

async fn membership_by_id(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    id: MembershipId,
) -> Result<MembershipRecord, TenancyFailure> {
    let row = sqlx::query(
        "SELECT membership.id, membership.organization_id, membership.user_id, \
            identity.login, identity.display_name, membership.role, membership.revision, \
            membership.created_at, user_account.lifecycle_state AS user_state \
         FROM linex.organization_memberships membership \
         JOIN linex.users user_account ON user_account.id = membership.user_id \
         JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
         WHERE membership.organization_id = $1 AND membership.id = $2",
    )
    .bind(organization_id.as_uuid())
    .bind(id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    membership_from_row(&row)
}

async fn mutate_organization_name(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    expected: Revision,
    display_name: &OrganizationName,
) -> Result<(OrganizationRecord, Value), TenancyFailure> {
    let current = organization_by_id(transaction, organization_id).await?;
    if current.state != OrganizationState::Active {
        return Err(TenancyFailure::InvalidTransition);
    }
    if current.revision != expected {
        return Err(TenancyFailure::RevisionConflict);
    }
    let before = json!({"revision": current.revision.get()});
    let row = sqlx::query(
        "UPDATE linex.organizations SET display_name = $2, revision = revision + 1, \
            updated_at = transaction_timestamp() WHERE id = $1 AND revision = $3 \
         RETURNING id, display_name, lifecycle_state, revision, created_at, updated_at, \
            created_by_user_id, suspended_at",
    )
    .bind(organization_id.as_uuid())
    .bind(display_name.as_str())
    .bind(expected.get())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::RevisionConflict)?;
    Ok((organization_from_row(&row)?, before))
}

async fn add_membership(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    command: &AddMembershipCommand,
) -> Result<MembershipRecord, TenancyFailure> {
    let state = sqlx::query_scalar::<_, String>(
        "SELECT lifecycle_state FROM linex.organizations WHERE id = $1 FOR UPDATE",
    )
    .bind(organization_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    if state != "active" {
        return Err(TenancyFailure::InvalidTransition);
    }
    let (user_id, login, display_name) = eligible_user(transaction, command.email.as_str()).await?;
    let exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM linex.organization_memberships \
         WHERE organization_id = $1 AND user_id = $2)",
    )
    .bind(organization_id.as_uuid())
    .bind(user_id.as_uuid())
    .fetch_one(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    if exists {
        return Err(TenancyFailure::MembershipExists);
    }
    let row = sqlx::query(
        "INSERT INTO linex.organization_memberships (\
            id, organization_id, user_id, role, revision, created_at, updated_at\
         ) VALUES ($1, $2, $3, $4, 1, transaction_timestamp(), transaction_timestamp()) \
         RETURNING created_at",
    )
    .bind(command.membership_id.as_uuid())
    .bind(organization_id.as_uuid())
    .bind(user_id.as_uuid())
    .bind(command.role.as_str())
    .fetch_one(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(MembershipRecord {
        id: command.membership_id,
        organization_id,
        user_id,
        github_login: login,
        display_name,
        role: command.role,
        revision: Revision::new(1).map_err(|_| TenancyFailure::Internal)?,
        created_at: timestamp(&row, "created_at")?,
        user_state: UserState::Active,
    })
}

#[allow(
    clippy::too_many_arguments,
    reason = "the atomic membership mutation must carry explicit actor, scope, reason, and correlation audit context"
)]
async fn mutate_membership(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    membership_id: MembershipId,
    expected: Revision,
    next_role: Option<OrganizationRole>,
    actor: UserId,
    effective_scope: &'static str,
    reason: Option<&AdministrativeReason>,
    correlation_id: linex_domain::CorrelationId,
) -> Result<(MembershipRecord, Option<MembershipRecord>), TenancyFailure> {
    let state = sqlx::query_scalar::<_, String>(
        "SELECT lifecycle_state FROM linex.organizations WHERE id = $1 FOR UPDATE",
    )
    .bind(organization_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    #[cfg(test)]
    crate::context::pause_after_organization_lock(organization_id).await;
    if state != "active" {
        return Err(TenancyFailure::InvalidTransition);
    }
    let row = sqlx::query(
        "SELECT membership.id, membership.organization_id, membership.user_id, \
            identity.login, identity.display_name, membership.role, membership.revision, \
            membership.created_at, user_account.lifecycle_state AS user_state \
         FROM linex.organization_memberships membership \
         JOIN linex.users user_account ON user_account.id = membership.user_id \
         JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
         WHERE membership.organization_id = $1 AND membership.id = $2 FOR UPDATE OF membership",
    )
    .bind(organization_id.as_uuid())
    .bind(membership_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    let before = membership_from_row(&row)?;
    if before.revision != expected {
        return Err(TenancyFailure::RevisionConflict);
    }
    let decision = match plan_membership_mutation(before.role, next_role)? {
        MembershipMutationPlan::Apply(decision) => decision,
        MembershipMutationPlan::RequireOwnerCount(requirement) => {
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM linex.organization_memberships \
             WHERE organization_id = $1 AND role = 'owner'",
            )
            .bind(organization_id.as_uuid())
            .fetch_one(&mut **transaction)
            .await
            .map_err(|_| unavailable())?;
            decide_membership_mutation(
                requirement,
                u64::try_from(count).map_err(|_| TenancyFailure::Internal)?,
            )?
        }
    };
    if decision.revoke_project_assignments {
        revoke_project_assignments_for_membership(
            transaction,
            organization_id,
            membership_id,
            actor,
            effective_scope,
            reason,
            correlation_id,
        )
        .await?;
    }
    let after = if let Some(next_role) = next_role {
        sqlx::query(
            "UPDATE linex.organization_memberships SET role = $3, revision = revision + 1, \
                updated_at = transaction_timestamp() \
             WHERE organization_id = $1 AND id = $2 AND revision = $4",
        )
        .bind(organization_id.as_uuid())
        .bind(membership_id.as_uuid())
        .bind(next_role.as_str())
        .bind(expected.get())
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
        Some(membership_by_id(transaction, organization_id, membership_id).await?)
    } else {
        let affected = sqlx::query(
            "DELETE FROM linex.organization_memberships \
             WHERE organization_id = $1 AND id = $2 AND revision = $3",
        )
        .bind(organization_id.as_uuid())
        .bind(membership_id.as_uuid())
        .bind(expected.get())
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .rows_affected();
        if affected != 1 {
            return Err(TenancyFailure::RevisionConflict);
        }
        None
    };
    increment_generation(transaction, organization_id).await?;
    Ok((before, after))
}

#[allow(clippy::too_many_arguments)]
async fn revoke_project_assignments_for_membership(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    membership_id: MembershipId,
    actor: UserId,
    effective_scope: &'static str,
    reason: Option<&AdministrativeReason>,
    correlation_id: linex_domain::CorrelationId,
) -> Result<(), TenancyFailure> {
    sqlx::query("SELECT pg_catalog.set_config('linex.project_role_maintenance', 'revoke', true)")
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    let rows = sqlx::query(
        "SELECT id, project_id, role, revision \
         FROM linex.project_role_assignments \
         WHERE organization_id = $1 AND organization_membership_id = $2 \
         ORDER BY project_id, id FOR UPDATE",
    )
    .bind(organization_id.as_uuid())
    .bind(membership_id.as_uuid())
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    for row in &rows {
        let assignment_id = ProjectRoleAssignmentId::from_uuid(
            row.try_get("id").map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?;
        let project_id = ProjectId::from_uuid(
            row.try_get("project_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?;
        let role: String = row.try_get("role").map_err(|_| TenancyFailure::Internal)?;
        let revision: i64 = row
            .try_get("revision")
            .map_err(|_| TenancyFailure::Internal)?;
        sqlx::query(
            "INSERT INTO linex.audit_events (id, actor_type, actor_user_id, effective_scope, \
                organization_id, project_id, action, target_type, target_id, before_state, \
                after_state, reason, correlation_id, occurred_at) \
             VALUES ($1, 'authenticated_user', $2, $3, $4, $5, \
                'project_role.implicit_revoke', 'project_role_assignment', $6, $7::jsonb, \
                NULL, $8, $9, transaction_timestamp())",
        )
        .bind(AuditEventId::generate().as_uuid())
        .bind(actor.as_uuid())
        .bind(effective_scope)
        .bind(organization_id.as_uuid())
        .bind(project_id.as_uuid())
        .bind(assignment_id.as_uuid())
        .bind(json!({"role": role, "revision": revision}).to_string())
        .bind(reason.map(AdministrativeReason::as_str))
        .bind(correlation_id.as_uuid())
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    }
    if !rows.is_empty() {
        sqlx::query(
            "DELETE FROM linex.project_role_assignments \
             WHERE organization_id = $1 AND organization_membership_id = $2",
        )
        .bind(organization_id.as_uuid())
        .bind(membership_id.as_uuid())
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    }
    sqlx::query("SELECT pg_catalog.set_config('linex.project_role_maintenance', '', true)")
        .execute(&mut **transaction)
        .await
        .map_err(|_| unavailable())?;
    Ok(())
}

impl PostgresPersistence {
    pub(crate) fn membership_authorization(
        &self,
        authenticated: AuthenticatedUserContext,
        organization_id: OrganizationId,
    ) -> BoxFuture<'_, Result<MembershipAuthorization, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_user_self(&self.pool, authenticated)
                .await
                .map_err(|_| unavailable())?;
            let row = sqlx::query(
                "SELECT membership.id, membership.role, organization.lifecycle_state \
                 FROM linex.organization_memberships membership \
                 JOIN linex.organizations organization ON organization.id = membership.organization_id \
                 WHERE membership.organization_id = $1 AND membership.user_id = $2",
            )
            .bind(organization_id.as_uuid())
            .bind(authenticated.user_id().as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(TenancyFailure::NotFound)?;
            let result = MembershipAuthorization {
                user_id: authenticated.user_id(),
                organization_id,
                membership_id: MembershipId::from_uuid(
                    row.try_get("id").map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                role: role(row.try_get("role").map_err(|_| TenancyFailure::Internal)?)?,
                organization_state: organization_state(
                    row.try_get("lifecycle_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
            };
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn list_current_organizations(
        &self,
        authenticated: AuthenticatedUserContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<CurrentOrganizationRecord>, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_user_self(&self.pool, authenticated)
                .await
                .map_err(|_| unavailable())?;
            let (after_time, after_id) = after.map_or((None, None), |position| {
                (
                    Some(position.created_at.as_offset_datetime()),
                    Some(position.id.as_uuid()),
                )
            });
            let rows = sqlx::query(
                "SELECT organization.id, organization.display_name, organization.lifecycle_state, \
                    organization.revision, organization.created_at, organization.updated_at, \
                    organization.created_by_user_id, organization.suspended_at, \
                    membership.id AS membership_id, membership.role AS membership_role, \
                    membership.revision AS membership_revision, \
                    membership.created_at AS membership_created_at \
                 FROM linex.organization_memberships membership \
                 JOIN linex.organizations organization ON organization.id = membership.organization_id \
                 WHERE membership.user_id = $1 \
                   AND ($2::timestamptz IS NULL OR (organization.created_at, organization.id) > ($2, $3)) \
                 ORDER BY organization.created_at, organization.id LIMIT $4",
            )
            .bind(authenticated.user_id().as_uuid())
            .bind(after_time)
            .bind(after_id)
            .bind(i64::from(limit + PAGE_EXTRA))
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let has_more = rows.len() > usize::from(limit);
            let items = rows
                .iter()
                .take(usize::from(limit))
                .map(|row| {
                    Ok(CurrentOrganizationRecord {
                        organization: organization_from_row(row)?,
                        membership_id: MembershipId::from_uuid(
                            row.try_get("membership_id")
                                .map_err(|_| TenancyFailure::Internal)?,
                        )
                        .map_err(|_| TenancyFailure::Internal)?,
                        role: role(
                            row.try_get("membership_role")
                                .map_err(|_| TenancyFailure::Internal)?,
                        )?,
                        membership_revision: revision(
                            row.try_get("membership_revision")
                                .map_err(|_| TenancyFailure::Internal)?,
                        )?,
                        membership_created_at: timestamp(row, "membership_created_at")?,
                    })
                })
                .collect::<Result<Vec<_>, TenancyFailure>>()?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(Page { items, has_more })
        })
    }

    pub(crate) fn get_organization(
        &self,
        member: OrganizationMemberContext,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, member)
                .await
                .map_err(|_| unavailable())?;
            require_member(&mut transaction, member).await?;
            let result = organization_by_id(&mut transaction, member.organization_id()).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn list_members(
        &self,
        member: OrganizationMemberContext,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, member)
                .await
                .map_err(|_| unavailable())?;
            require_member(&mut transaction, member).await?;
            let result =
                list_members_inner(&mut transaction, member.organization_id(), after, limit)
                    .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn rename_organization_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, owner.member())
                .await
                .map_err(|_| unavailable())?;
            require_owner_for_update(&mut transaction, owner).await?;
            let (result, before) = mutate_organization_name(
                &mut transaction,
                owner.organization_id(),
                expected,
                &display_name,
            )
            .await?;
            append_audit(
                &mut transaction,
                owner.user_id(),
                "organization",
                Some(owner.organization_id()),
                "organization.rename",
                "organization",
                Some(owner.organization_id().as_uuid()),
                Some(before),
                Some(json!({"revision": result.revision.get()})),
                None,
                owner.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn add_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, owner.member())
                .await
                .map_err(|_| unavailable())?;
            require_owner_for_update(&mut transaction, owner).await?;
            lock_idempotency(&mut transaction, &command.idempotency.key_hash).await?;
            delete_expired_organization_idempotency(
                &mut transaction,
                owner.organization_id(),
                owner.user_id(),
                IdempotencyOperation::MembershipAdd,
                &command.idempotency.key_hash,
            )
            .await?;
            purge_expired_organization_idempotency(&mut transaction, CleanupBatchSize::STANDARD)
                .await?;
            if let Some(replay) = replay_membership(
                &mut transaction,
                false,
                owner.organization_id(),
                owner.user_id(),
                &command,
            )
            .await?
            {
                transaction.commit().await.map_err(|_| unavailable())?;
                return Ok(replay);
            }
            let membership =
                add_membership(&mut transaction, owner.organization_id(), &command).await?;
            increment_generation(&mut transaction, owner.organization_id()).await?;
            append_membership_audit(
                &mut transaction,
                owner.user_id(),
                "organization",
                owner.organization_id(),
                "membership.add",
                &membership,
                None,
                None,
                owner.correlation_id(),
            )
            .await?;
            store_membership_idempotency(
                &mut transaction,
                false,
                owner.organization_id(),
                owner.user_id(),
                &command,
                &membership,
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(MembershipCreation {
                membership,
                replayed: false,
            })
        })
    }

    pub(crate) fn change_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, owner.member())
                .await
                .map_err(|_| unavailable())?;
            require_owner_for_update(&mut transaction, owner).await?;
            let (before, after) = mutate_membership(
                &mut transaction,
                owner.organization_id(),
                membership_id,
                expected,
                Some(role),
                owner.user_id(),
                "organization",
                None,
                owner.correlation_id(),
            )
            .await?;
            let after = after.ok_or(TenancyFailure::Internal)?;
            append_membership_audit(
                &mut transaction,
                owner.user_id(),
                "organization",
                owner.organization_id(),
                "membership.role_change",
                &after,
                Some(&before),
                None,
                owner.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(after)
        })
    }

    pub(crate) fn remove_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let mut transaction = begin_member(&self.pool, owner.member())
                .await
                .map_err(|_| unavailable())?;
            require_owner_for_update(&mut transaction, owner).await?;
            let (before, _) = mutate_membership(
                &mut transaction,
                owner.organization_id(),
                membership_id,
                expected,
                None,
                owner.user_id(),
                "organization",
                None,
                owner.correlation_id(),
            )
            .await?;
            append_membership_audit(
                &mut transaction,
                owner.user_id(),
                "organization",
                owner.organization_id(),
                "membership.remove",
                &before,
                Some(&before),
                None,
                owner.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }

    pub(crate) fn audit_configuration_read(
        &self,
        admin: PlatformAdminContext,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            if admin.scope() != PlatformScope::Global {
                return Err(TenancyFailure::Internal);
            }
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            append_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_global",
                None,
                "platform.configuration.read",
                "configuration_collection",
                None,
                None,
                None,
                None,
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())
        })
    }

    pub(crate) fn list_admin_organizations(
        &self,
        admin: PlatformAdminContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<OrganizationRecord>, TenancyFailure>> {
        Box::pin(async move {
            if admin.scope() != PlatformScope::Global {
                return Err(TenancyFailure::Internal);
            }
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let (after_time, after_id) = after.map_or((None, None), |position| {
                (
                    Some(position.created_at.as_offset_datetime()),
                    Some(position.id.as_uuid()),
                )
            });
            let rows = sqlx::query(
                "SELECT id, display_name, lifecycle_state, revision, created_at, updated_at, \
                    created_by_user_id, suspended_at FROM linex.organizations \
                 WHERE ($1::timestamptz IS NULL OR (created_at, id) > ($1, $2)) \
                 ORDER BY created_at, id LIMIT $3",
            )
            .bind(after_time)
            .bind(after_id)
            .bind(i64::from(limit + PAGE_EXTRA))
            .fetch_all(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            let has_more = rows.len() > usize::from(limit);
            let items = rows
                .iter()
                .take(usize::from(limit))
                .map(organization_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            append_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_global",
                None,
                "platform.organizations.list",
                "organization_collection",
                None,
                None,
                Some(json!({"result_count": items.len()})),
                None,
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(Page { items, has_more })
        })
    }

    #[allow(
        clippy::too_many_lines,
        reason = "organization, first Owner, two audits, and replay record share one transaction"
    )]
    pub(crate) fn create_organization(
        &self,
        admin: PlatformAdminContext,
        command: CreateOrganizationCommand,
    ) -> BoxFuture<'_, Result<OrganizationCreation, TenancyFailure>> {
        Box::pin(async move {
            if admin.scope() != PlatformScope::Global {
                return Err(TenancyFailure::Internal);
            }
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            lock_idempotency(&mut transaction, &command.idempotency.key_hash).await?;
            delete_expired_platform_idempotency(
                &mut transaction,
                admin.administrator_id(),
                &command.idempotency.key_hash,
            )
            .await?;
            purge_expired_platform_idempotency(&mut transaction, CleanupBatchSize::STANDARD)
                .await?;
            if let Some(row) = sqlx::query(
                "SELECT request_fingerprint, response_body::text AS response_body \
                 FROM linex.platform_idempotency_records \
                 WHERE actor_user_id = $1 AND operation = 'organization.create' AND key_hash = $2 \
                   AND expires_at > transaction_timestamp()",
            )
            .bind(admin.administrator_id().as_uuid())
            .bind(command.idempotency.key_hash.as_slice())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            {
                let fingerprint: Vec<u8> = row
                    .try_get("request_fingerprint")
                    .map_err(|_| TenancyFailure::Internal)?;
                if fingerprint.as_slice() != command.idempotency.request_fingerprint {
                    return Err(TenancyFailure::IdempotencyKeyReused);
                }
                let stored: StoredOrganizationCreation = serde_json::from_str(
                    row.try_get::<String, _>("response_body")
                        .map_err(|_| TenancyFailure::Internal)?
                        .as_str(),
                )
                .map_err(|_| TenancyFailure::Internal)?;
                let result = OrganizationCreation {
                    organization: restore_organization(stored.organization)?,
                    first_owner: restore_membership(stored.first_owner)?,
                    replayed: true,
                };
                transaction.commit().await.map_err(|_| unavailable())?;
                return Ok(result);
            }
            let (owner_user_id, login, display_name) =
                eligible_user(&mut transaction, command.first_owner_email.as_str()).await?;
            let organization_row = sqlx::query(
                "INSERT INTO linex.organizations (\
                    id, created_at, display_name, lifecycle_state, revision, updated_at, \
                    created_by_user_id, authorization_generation\
                 ) VALUES ($1, transaction_timestamp(), $2, 'active', 1, transaction_timestamp(), $3, 1) \
                 RETURNING id, display_name, lifecycle_state, revision, created_at, updated_at, \
                    created_by_user_id, suspended_at",
            )
            .bind(command.organization_id.as_uuid())
            .bind(command.display_name.as_str())
            .bind(admin.administrator_id().as_uuid())
            .fetch_one(&mut *transaction).await.map_err(|_| unavailable())?;
            let organization = organization_from_row(&organization_row)?;
            let membership_row = sqlx::query(
                "INSERT INTO linex.organization_memberships (\
                    id, organization_id, user_id, role, revision, created_at, updated_at\
                 ) VALUES ($1, $2, $3, 'owner', 1, transaction_timestamp(), transaction_timestamp()) \
                 RETURNING created_at",
            )
            .bind(command.first_membership_id.as_uuid())
            .bind(command.organization_id.as_uuid())
            .bind(owner_user_id.as_uuid())
            .fetch_one(&mut *transaction).await.map_err(|_| unavailable())?;
            let first_owner = MembershipRecord {
                id: command.first_membership_id,
                organization_id: command.organization_id,
                user_id: owner_user_id,
                github_login: login,
                display_name,
                role: OrganizationRole::Owner,
                revision: Revision::new(1).map_err(|_| TenancyFailure::Internal)?,
                created_at: timestamp(&membership_row, "created_at")?,
                user_state: UserState::Active,
            };
            append_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_global",
                None,
                "organization.create",
                "organization",
                Some(organization.id.as_uuid()),
                None,
                Some(json!({"lifecycle_state":"active","revision":1})),
                None,
                admin.correlation_id(),
            )
            .await?;
            append_membership_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_global",
                organization.id,
                "membership.add",
                &first_owner,
                None,
                None,
                admin.correlation_id(),
            )
            .await?;
            let stored = StoredOrganizationCreation {
                organization: store_organization(&organization),
                first_owner: store_membership(&first_owner),
            };
            let body = serde_json::to_string(&stored).map_err(|_| TenancyFailure::Internal)?;
            sqlx::query(
                "INSERT INTO linex.platform_idempotency_records (\
                    id, actor_user_id, operation, key_hash, request_fingerprint, response_status, \
                    response_body, response_etag, response_location, created_at, expires_at\
                 ) VALUES ($1, $2, 'organization.create', $3, $4, 201, $5::jsonb, $6, $7, \
                    transaction_timestamp(), transaction_timestamp() + interval '24 hours')",
            )
            .bind(linex_domain::IdempotencyRecordId::generate().as_uuid())
            .bind(admin.administrator_id().as_uuid())
            .bind(command.idempotency.key_hash.as_slice())
            .bind(command.idempotency.request_fingerprint.as_slice())
            .bind(body)
            .bind(format!("\"rev-{}\"", organization.revision.get()))
            .bind(format!("/api/v1/admin/organizations/{}", organization.id))
            .execute(&mut *transaction)
            .await
            .map_err(|_| unavailable())?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(OrganizationCreation {
                organization,
                first_owner,
                replayed: false,
            })
        })
    }

    pub(crate) fn get_admin_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let result = organization_by_id(&mut transaction, organization_id).await?;
            append_audit(
                &mut transaction, admin.administrator_id(), "platform_organization", Some(organization_id),
                "organization.read_as_admin", "organization", Some(organization_id.as_uuid()),
                None, Some(json!({"lifecycle_state":result.state.as_str(),"revision":result.revision.get()})),
                Some(&reason), admin.correlation_id(),
            ).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn rename_organization_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            sqlx::query("SELECT id FROM linex.organizations WHERE id = $1 FOR UPDATE")
                .bind(organization_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            let (result, before) = mutate_organization_name(
                &mut transaction,
                organization_id,
                expected,
                &display_name,
            )
            .await?;
            append_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_organization",
                Some(organization_id),
                "organization.rename",
                "organization",
                Some(organization_id.as_uuid()),
                Some(before),
                Some(json!({"revision":result.revision.get()})),
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn transition_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        state: OrganizationState,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let row = sqlx::query(
                "SELECT id, display_name, lifecycle_state, revision, created_at, updated_at, \
                    created_by_user_id, suspended_at FROM linex.organizations \
                 WHERE id = $1 FOR UPDATE",
            )
            .bind(organization_id.as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(TenancyFailure::NotFound)?;
            let before = organization_from_row(&row)?;
            if before.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            if before.state == state {
                return Err(TenancyFailure::InvalidTransition);
            }
            if state == OrganizationState::Suspended {
                crate::workflow::suspend_organization(
                    &mut transaction,
                    organization_id,
                    admin,
                    &reason,
                )
                .await?;
            }
            let row = sqlx::query(
                "UPDATE linex.organizations SET lifecycle_state = $2, revision = revision + 1, \
                    authorization_generation = authorization_generation + 1, \
                    updated_at = transaction_timestamp(), \
                    suspended_at = CASE WHEN $2 = 'suspended' THEN transaction_timestamp() ELSE NULL END \
                 WHERE id = $1 AND revision = $3 \
                 RETURNING id, display_name, lifecycle_state, revision, created_at, updated_at, \
                    created_by_user_id, suspended_at",
            ).bind(organization_id.as_uuid()).bind(state.as_str()).bind(expected.get())
                .fetch_optional(&mut *transaction).await.map_err(|_| unavailable())?
                .ok_or(TenancyFailure::RevisionConflict)?;
            let result = organization_from_row(&row)?;
            let action = if state == OrganizationState::Suspended {
                "organization.suspend"
            } else {
                "organization.reactivate"
            };
            append_audit(
                &mut transaction, admin.administrator_id(), "platform_organization", Some(organization_id),
                action, "organization", Some(organization_id.as_uuid()),
                Some(json!({"lifecycle_state":before.state.as_str(),"revision":before.revision.get()})),
                Some(json!({"lifecycle_state":result.state.as_str(),"revision":result.revision.get()})),
                Some(&reason), admin.correlation_id(),
            ).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn list_admin_members(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            organization_by_id(&mut transaction, organization_id).await?;
            let result =
                list_members_inner(&mut transaction, organization_id, after, limit).await?;
            append_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_organization",
                Some(organization_id),
                "organization.members.list_as_admin",
                "membership_collection",
                None,
                None,
                Some(json!({"result_count":result.items.len()})),
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn add_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let state = sqlx::query_scalar::<_, String>(
                "SELECT lifecycle_state FROM linex.organizations WHERE id = $1 FOR UPDATE",
            )
            .bind(organization_id.as_uuid())
            .fetch_optional(&mut *transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(TenancyFailure::NotFound)?;
            if state != "active" {
                return Err(TenancyFailure::InvalidTransition);
            }
            lock_idempotency(&mut transaction, &command.idempotency.key_hash).await?;
            delete_expired_organization_idempotency(
                &mut transaction,
                organization_id,
                admin.administrator_id(),
                IdempotencyOperation::MembershipAdd,
                &command.idempotency.key_hash,
            )
            .await?;
            purge_expired_organization_idempotency(&mut transaction, CleanupBatchSize::STANDARD)
                .await?;
            if let Some(replay) = replay_membership(
                &mut transaction,
                true,
                organization_id,
                admin.administrator_id(),
                &command,
            )
            .await?
            {
                transaction.commit().await.map_err(|_| unavailable())?;
                return Ok(replay);
            }
            let membership = add_membership(&mut transaction, organization_id, &command).await?;
            increment_generation(&mut transaction, organization_id).await?;
            append_membership_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_organization",
                organization_id,
                "membership.add",
                &membership,
                None,
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            store_membership_idempotency(
                &mut transaction,
                true,
                organization_id,
                admin.administrator_id(),
                &command,
                &membership,
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(MembershipCreation {
                membership,
                replayed: false,
            })
        })
    }

    pub(crate) fn change_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let (before, after) = mutate_membership(
                &mut transaction,
                organization_id,
                membership_id,
                expected,
                Some(role),
                admin.administrator_id(),
                "platform_organization",
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            let after = after.ok_or(TenancyFailure::Internal)?;
            append_membership_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_organization",
                organization_id,
                "membership.role_change",
                &after,
                Some(&before),
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(after)
        })
    }

    pub(crate) fn remove_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            let organization_id = scoped_organization(admin)?;
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let (before, _) = mutate_membership(
                &mut transaction,
                organization_id,
                membership_id,
                expected,
                None,
                admin.administrator_id(),
                "platform_organization",
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            append_membership_audit(
                &mut transaction,
                admin.administrator_id(),
                "platform_organization",
                organization_id,
                "membership.remove",
                &before,
                Some(&before),
                Some(&reason),
                admin.correlation_id(),
            )
            .await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }

    pub(crate) fn get_admin_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>> {
        let reason = reason.clone();
        Box::pin(async move {
            if admin.scope() != PlatformScope::Global {
                return Err(TenancyFailure::Internal);
            }
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            let result = get_user_inner(&mut transaction, user_id).await?;
            append_audit(
                &mut transaction, admin.administrator_id(), "platform_global", None,
                "user.read_as_admin", "user", Some(user_id.as_uuid()), None,
                Some(json!({"lifecycle_state":result.state.as_str(),"revision":result.revision.get()})),
                Some(&reason), admin.correlation_id(),
            ).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }

    pub(crate) fn transition_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
        expected: Revision,
        state: UserState,
        configured_admin_ids: &[i64],
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>> {
        let reason = reason.clone();
        let configured_admin_ids = configured_admin_ids.to_vec();
        Box::pin(async move {
            if admin.scope() != PlatformScope::Global {
                return Err(TenancyFailure::Internal);
            }
            if state == UserState::Suspended && user_id == admin.administrator_id() {
                return Err(TenancyFailure::AdministratorLockoutPrevented);
            }
            let mut transaction = begin_platform(&self.pool, admin)
                .await
                .map_err(|_| unavailable())?;
            sqlx::query("SELECT pg_catalog.pg_advisory_xact_lock($1)")
                .bind(ADMIN_STATE_LOCK)
                .execute(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
            if lock_user_state(&mut transaction, user_id)
                .await
                .map_err(|_| unavailable())?
                .is_none()
            {
                return Err(TenancyFailure::NotFound);
            }
            let before = get_user_inner(&mut transaction, user_id).await?;
            if before.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            if before.state == state {
                return Err(TenancyFailure::InvalidTransition);
            }
            if state == UserState::Suspended {
                let usable: i64 = sqlx::query_scalar(
                    "SELECT count(*) FROM linex.users user_account \
                     JOIN linex.github_identities identity ON identity.user_id = user_account.id \
                     WHERE user_account.lifecycle_state = 'active' AND user_account.id <> $1 \
                       AND identity.github_user_id = ANY($2)",
                )
                .bind(user_id.as_uuid())
                .bind(&configured_admin_ids)
                .fetch_one(&mut *transaction)
                .await
                .map_err(|_| unavailable())?;
                if usable == 0 {
                    return Err(TenancyFailure::AdministratorLockoutPrevented);
                }
            }
            let _row = sqlx::query(
                "UPDATE linex.users SET lifecycle_state = $2, revision = revision + 1, \
                    updated_at = transaction_timestamp(), \
                    suspended_at = CASE WHEN $2 = 'suspended' THEN transaction_timestamp() ELSE NULL END \
                 WHERE id = $1 AND revision = $3 RETURNING id",
            ).bind(user_id.as_uuid()).bind(state.as_str()).bind(expected.get())
                .fetch_optional(&mut *transaction).await.map_err(|_| unavailable())?
                .ok_or(TenancyFailure::RevisionConflict)?;
            if state == UserState::Suspended {
                revoke_all_for_user_in_transaction(
                    &mut transaction,
                    user_id,
                    linex_application::SessionRevocationReason::UserWide,
                )
                .await
                .map_err(|failure| match failure {
                    linex_application::SessionFailure::Unavailable => TenancyFailure::Unavailable,
                    _ => TenancyFailure::Internal,
                })?;
            }
            let result = get_user_inner(&mut transaction, user_id).await?;
            let action = if state == UserState::Suspended {
                "user.suspend"
            } else {
                "user.reactivate"
            };
            append_audit(
                &mut transaction, admin.administrator_id(), "platform_global", None,
                action, "user", Some(user_id.as_uuid()),
                Some(json!({"lifecycle_state":before.state.as_str(),"revision":before.revision.get()})),
                Some(json!({"lifecycle_state":result.state.as_str(),"revision":result.revision.get()})),
                Some(&reason), admin.correlation_id(),
            ).await?;
            transaction.commit().await.map_err(|_| unavailable())?;
            Ok(result)
        })
    }
}

impl UserSelfTenancyRepository for PostgresPersistence {
    fn membership_authorization(
        &self,
        authenticated: AuthenticatedUserContext,
        organization_id: OrganizationId,
    ) -> BoxFuture<'_, Result<MembershipAuthorization, TenancyFailure>> {
        PostgresPersistence::membership_authorization(self, authenticated, organization_id)
    }

    fn list_current_organizations(
        &self,
        authenticated: AuthenticatedUserContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<CurrentOrganizationRecord>, TenancyFailure>> {
        PostgresPersistence::list_current_organizations(self, authenticated, after, limit)
    }
}

impl TenantOrganizationRepository for PostgresPersistence {
    fn get_organization(
        &self,
        member: OrganizationMemberContext,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        PostgresPersistence::get_organization(self, member)
    }

    fn list_members(
        &self,
        member: OrganizationMemberContext,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>> {
        PostgresPersistence::list_members(self, member, after, limit)
    }

    fn rename_organization_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        PostgresPersistence::rename_organization_as_owner(self, owner, expected, display_name)
    }

    fn add_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>> {
        PostgresPersistence::add_membership_as_owner(self, owner, command)
    }

    fn change_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>> {
        PostgresPersistence::change_membership_as_owner(self, owner, membership_id, expected, role)
    }

    fn remove_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        PostgresPersistence::remove_membership_as_owner(self, owner, membership_id, expected)
    }
}

impl PlatformGlobalAdministrationRepository for PostgresPersistence {
    fn audit_configuration_read(
        &self,
        admin: PlatformAdminContext,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        PostgresPersistence::audit_configuration_read(self, admin)
    }

    fn list_admin_organizations(
        &self,
        admin: PlatformAdminContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<OrganizationRecord>, TenancyFailure>> {
        PostgresPersistence::list_admin_organizations(self, admin, after, limit)
    }

    fn create_organization(
        &self,
        admin: PlatformAdminContext,
        command: CreateOrganizationCommand,
    ) -> BoxFuture<'_, Result<OrganizationCreation, TenancyFailure>> {
        PostgresPersistence::create_organization(self, admin, command)
    }

    fn get_admin_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>> {
        PostgresPersistence::get_admin_user(self, admin, reason, user_id)
    }

    fn transition_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
        expected: Revision,
        state: UserState,
        configured_admin_ids: &[i64],
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>> {
        PostgresPersistence::transition_user(
            self,
            admin,
            reason,
            user_id,
            expected,
            state,
            configured_admin_ids,
        )
    }
}

impl PlatformOrganizationAdministrationRepository for PostgresPersistence {
    fn get_admin_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        PostgresPersistence::get_admin_organization(self, admin, reason)
    }

    fn rename_organization_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        PostgresPersistence::rename_organization_as_admin(
            self,
            admin,
            reason,
            expected,
            display_name,
        )
    }

    fn transition_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        state: OrganizationState,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>> {
        PostgresPersistence::transition_organization(self, admin, reason, expected, state)
    }

    fn list_admin_members(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>> {
        PostgresPersistence::list_admin_members(self, admin, reason, after, limit)
    }

    fn add_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>> {
        PostgresPersistence::add_membership_as_admin(self, admin, reason, command)
    }

    fn change_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>> {
        PostgresPersistence::change_membership_as_admin(
            self,
            admin,
            reason,
            membership_id,
            expected,
            role,
        )
    }

    fn remove_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        PostgresPersistence::remove_membership_as_admin(
            self,
            admin,
            reason,
            membership_id,
            expected,
        )
    }
}

async fn list_members_inner(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    after: Option<MembershipPagePosition>,
    limit: u16,
) -> Result<Page<MembershipRecord>, TenancyFailure> {
    let (after_time, after_id) = after.map_or((None, None), |position| {
        (
            Some(position.created_at.as_offset_datetime()),
            Some(position.id.as_uuid()),
        )
    });
    let rows = sqlx::query(
        "SELECT membership.id, membership.organization_id, membership.user_id, \
            identity.login, identity.display_name, membership.role, membership.revision, \
            membership.created_at, user_account.lifecycle_state AS user_state \
         FROM linex.organization_memberships membership \
         JOIN linex.users user_account ON user_account.id = membership.user_id \
         JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
         WHERE membership.organization_id = $1 \
           AND ($2::timestamptz IS NULL OR (membership.created_at, membership.id) > ($2, $3)) \
         ORDER BY membership.created_at, membership.id LIMIT $4",
    )
    .bind(organization_id.as_uuid())
    .bind(after_time)
    .bind(after_id)
    .bind(i64::from(limit + PAGE_EXTRA))
    .fetch_all(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    let has_more = rows.len() > usize::from(limit);
    let items = rows
        .iter()
        .take(usize::from(limit))
        .map(membership_from_row)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Page { items, has_more })
}

#[allow(
    clippy::too_many_arguments,
    reason = "membership audit scope, subject, state, reason, and correlation stay explicit"
)]
async fn append_membership_audit(
    transaction: &mut Transaction<'_, Postgres>,
    actor: UserId,
    scope: &'static str,
    organization_id: OrganizationId,
    action: &'static str,
    membership: &MembershipRecord,
    before: Option<&MembershipRecord>,
    reason: Option<&AdministrativeReason>,
    correlation_id: linex_domain::CorrelationId,
) -> Result<(), TenancyFailure> {
    append_audit(
        transaction,
        actor,
        scope,
        (scope != "platform_global").then_some(organization_id),
        action,
        "membership",
        Some(membership.id.as_uuid()),
        before.map(|value| json!({"role":value.role.as_str(),"revision":value.revision.get()})),
        (action != "membership.remove")
            .then(|| json!({"role":membership.role.as_str(),"revision":membership.revision.get()})),
        reason,
        correlation_id,
    )
    .await
}

async fn replay_membership(
    transaction: &mut Transaction<'_, Postgres>,
    _admin: bool,
    organization_id: OrganizationId,
    actor: UserId,
    command: &AddMembershipCommand,
) -> Result<Option<MembershipCreation>, TenancyFailure> {
    let row = sqlx::query(
        "SELECT request_fingerprint, response_body::text AS response_body \
         FROM linex.organization_idempotency_records \
         WHERE organization_id = $1 AND actor_user_id = $2 \
           AND operation = 'membership.add' AND key_hash = $3 \
           AND expires_at > transaction_timestamp()",
    )
    .bind(organization_id.as_uuid())
    .bind(actor.as_uuid())
    .bind(command.idempotency.key_hash.as_slice())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    let Some(row) = row else {
        return Ok(None);
    };
    let fingerprint: Vec<u8> = row
        .try_get("request_fingerprint")
        .map_err(|_| TenancyFailure::Internal)?;
    if fingerprint.as_slice() != command.idempotency.request_fingerprint {
        return Err(TenancyFailure::IdempotencyKeyReused);
    }
    let stored: StoredMembership = serde_json::from_str(
        row.try_get::<String, _>("response_body")
            .map_err(|_| TenancyFailure::Internal)?
            .as_str(),
    )
    .map_err(|_| TenancyFailure::Internal)?;
    Ok(Some(MembershipCreation {
        membership: restore_membership(stored)?,
        replayed: true,
    }))
}

async fn store_membership_idempotency(
    transaction: &mut Transaction<'_, Postgres>,
    admin: bool,
    organization_id: OrganizationId,
    actor: UserId,
    command: &AddMembershipCommand,
    membership: &MembershipRecord,
) -> Result<(), TenancyFailure> {
    let body = serde_json::to_string(&store_membership(membership))
        .map_err(|_| TenancyFailure::Internal)?;
    let location = if admin {
        format!(
            "/api/v1/admin/organizations/{organization_id}/members/{}",
            membership.id
        )
    } else {
        format!(
            "/api/v1/organizations/{organization_id}/members/{}",
            membership.id
        )
    };
    sqlx::query(
        "INSERT INTO linex.organization_idempotency_records (\
            id, organization_id, actor_user_id, operation, key_hash, request_fingerprint, \
            response_status, response_body, response_etag, response_location, created_at, expires_at\
         ) VALUES ($1, $2, $3, 'membership.add', $4, $5, 201, $6::jsonb, $7, $8, \
            transaction_timestamp(), transaction_timestamp() + interval '24 hours')",
    ).bind(linex_domain::IdempotencyRecordId::generate().as_uuid())
        .bind(organization_id.as_uuid()).bind(actor.as_uuid())
        .bind(command.idempotency.key_hash.as_slice())
        .bind(command.idempotency.request_fingerprint.as_slice()).bind(body)
        .bind(format!("\"rev-{}\"", membership.revision.get()))
        .bind(location)
        .execute(&mut **transaction).await.map_err(|_| unavailable())?;
    Ok(())
}

async fn get_user_inner(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<UserRecord, TenancyFailure> {
    let row = sqlx::query(
        "SELECT user_account.id, identity.login, identity.display_name, \
            user_account.lifecycle_state, user_account.revision, user_account.created_at, \
            user_account.updated_at, user_account.suspended_at \
         FROM linex.users user_account \
         JOIN linex.github_identities identity ON identity.user_id = user_account.id \
         WHERE user_account.id = $1",
    )
    .bind(user_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .ok_or(TenancyFailure::NotFound)?;
    user_from_row(&row)
}
