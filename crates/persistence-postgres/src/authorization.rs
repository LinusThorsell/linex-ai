//! PostgreSQL-backed project authorization and role administration.

use linex_application::{
    AddProjectRoleCommand, AdminProjectAuthorityFacts, AuthenticatedUserContext,
    AuthorizationBasis, AuthorizationGrant, BoxFuture, DeveloperProjectProjection,
    IdempotencyOperation, ListProjectRoleAssignments, ManageProjectRoleAssignments, Page,
    PlatformProjectAuthorizationRepository, PlatformProjectRoleRepository, ProjectAuthorityFacts,
    ProjectAuthorityFactsFactory, ProjectAuthorizationRepository, ProjectProjectionRepository,
    ProjectRoleAssignmentRecord, ProjectRoleCreation, ProjectRolePagePosition,
    ProjectRoleRepository, TenancyFailure, ViewProjectOperationalStatus, ViewProjectSourceContent,
    ViewerProjectProjection, decide_project_role_assignment_target,
};
use linex_domain::{
    AdministrativeReason, AuditEventId, IdempotencyRecordId, MembershipId, OrganizationId,
    OrganizationRole, OrganizationState, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision,
    UserId, UserState, UtcTimestamp,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sqlx::{PgPool, Postgres, Row, Transaction};

use crate::{
    PersistenceError, PersistenceErrorKind, PostgresPersistence,
    context::{begin_active_tenant, begin_platform, begin_user_self, lock_user_state},
    tenancy::delete_expired_organization_idempotency,
};

const PAGE_EXTRA: u16 = 1;

fn unavailable() -> TenancyFailure {
    TenancyFailure::Unavailable
}

fn context_failure(error: PersistenceError) -> TenancyFailure {
    if error.kind() == PersistenceErrorKind::InvalidSession {
        TenancyFailure::Forbidden
    } else {
        TenancyFailure::Unavailable
    }
}

fn revision(value: i64) -> Result<Revision, TenancyFailure> {
    Revision::new(value).map_err(|_| TenancyFailure::Internal)
}

fn timestamp(row: &sqlx::postgres::PgRow, name: &str) -> Result<UtcTimestamp, TenancyFailure> {
    UtcTimestamp::from_offset_datetime(row.try_get(name).map_err(|_| TenancyFailure::Internal)?)
        .map_err(|_| TenancyFailure::Internal)
}

fn organization_state(value: &str) -> Result<OrganizationState, TenancyFailure> {
    match value {
        "active" => Ok(OrganizationState::Active),
        "suspended" => Ok(OrganizationState::Suspended),
        _ => Err(TenancyFailure::Internal),
    }
}

pub(crate) fn organization_role(value: &str) -> Result<OrganizationRole, TenancyFailure> {
    match value {
        "owner" => Ok(OrganizationRole::Owner),
        "member" => Ok(OrganizationRole::Member),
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

pub(crate) fn project_role(value: &str) -> Result<ProjectRole, TenancyFailure> {
    match value {
        "operator" => Ok(ProjectRole::Operator),
        "developer" => Ok(ProjectRole::Developer),
        "viewer" => Ok(ProjectRole::Viewer),
        _ => Err(TenancyFailure::Internal),
    }
}

fn assignment_from_row(
    row: &sqlx::postgres::PgRow,
) -> Result<ProjectRoleAssignmentRecord, TenancyFailure> {
    Ok(ProjectRoleAssignmentRecord {
        id: ProjectRoleAssignmentId::from_uuid(
            row.try_get("id").map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        organization_id: OrganizationId::from_uuid(
            row.try_get("organization_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        project_id: ProjectId::from_uuid(
            row.try_get("project_id")
                .map_err(|_| TenancyFailure::Internal)?,
        )
        .map_err(|_| TenancyFailure::Internal)?,
        organization_membership_id: MembershipId::from_uuid(
            row.try_get("organization_membership_id")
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
        role: project_role(row.try_get("role").map_err(|_| TenancyFailure::Internal)?)?,
        revision: revision(
            row.try_get("revision")
                .map_err(|_| TenancyFailure::Internal)?,
        )?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

const CURRENT_ROLE_ADMIN_FOR_UPDATE: &str = "SELECT organization.lifecycle_state, \
    organization.authorization_generation, project.id AS project_id, \
    account.lifecycle_state AS user_state, account.revision AS user_revision \
 FROM linex.organizations organization \
 JOIN linex.projects project ON project.organization_id = organization.id AND project.id = $2 \
 JOIN linex.users account ON account.id = $3 \
 WHERE organization.id = $1 FOR UPDATE OF organization";

const CURRENT_ROLE_ADMIN_FOR_KEY_SHARE: &str = "SELECT organization.lifecycle_state, \
    organization.authorization_generation, project.id AS project_id, \
    account.lifecycle_state AS user_state, account.revision AS user_revision \
 FROM linex.organizations organization \
 JOIN linex.projects project ON project.organization_id = organization.id AND project.id = $2 \
 JOIN linex.users account ON account.id = $3 \
 WHERE organization.id = $1 FOR KEY SHARE OF organization";

const ASSIGNMENT_BY_ID: &str = "SELECT assignment.id, assignment.organization_id, \
    assignment.project_id, assignment.organization_membership_id, membership.user_id, \
    identity.login, identity.display_name, assignment.role, assignment.revision, \
    assignment.created_at, assignment.updated_at \
 FROM linex.project_role_assignments assignment \
 JOIN linex.organization_memberships membership \
   ON membership.id = assignment.organization_membership_id \
  AND membership.organization_id = assignment.organization_id \
 JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
 WHERE assignment.organization_id = $1 AND assignment.project_id = $2 AND assignment.id = $3";

const ASSIGNMENT_PAGE: &str = "SELECT assignment.id, assignment.organization_id, \
    assignment.project_id, assignment.organization_membership_id, membership.user_id, \
    identity.login, identity.display_name, assignment.role, assignment.revision, \
    assignment.created_at, assignment.updated_at \
 FROM linex.project_role_assignments assignment \
 JOIN linex.organization_memberships membership \
   ON membership.id = assignment.organization_membership_id \
  AND membership.organization_id = assignment.organization_id \
 JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
 WHERE assignment.organization_id = $1 AND assignment.project_id = $2 \
   AND ($3::timestamptz IS NULL OR (assignment.created_at, assignment.id) > ($3, $4)) \
 ORDER BY assignment.created_at, assignment.id LIMIT $5";

async fn begin_for_grant<C: linex_application::Capability>(
    pool: &PgPool,
    grant: AuthorizationGrant<C>,
) -> Result<Transaction<'_, Postgres>, TenancyFailure> {
    if let Some(admin) = grant.platform_context() {
        begin_platform(pool, admin).await.map_err(context_failure)
    } else {
        begin_active_tenant(pool, grant.tenant_context())
            .await
            .map_err(context_failure)
    }
}

async fn lock_user(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(), TenancyFailure> {
    if lock_user_state(transaction, user_id)
        .await
        .map_err(|_| unavailable())?
        .is_none()
    {
        return Err(TenancyFailure::NotFound);
    }
    Ok(())
}

fn project_scope<C: linex_application::Capability>(
    grant: AuthorizationGrant<C>,
) -> Result<(OrganizationId, ProjectId), TenancyFailure> {
    match grant.scope() {
        linex_application::AuthorizationScope::Project {
            organization_id,
            project_id,
        } => Ok((organization_id, project_id)),
        linex_application::AuthorizationScope::Organization(_) => Err(TenancyFailure::Internal),
    }
}

fn validate_reason<C: linex_application::Capability>(
    grant: AuthorizationGrant<C>,
    reason: Option<&AdministrativeReason>,
) -> Result<(), TenancyFailure> {
    match (grant.basis(), reason) {
        (AuthorizationBasis::PlatformAdministrator, Some(_))
        | (AuthorizationBasis::OrganizationOwner { .. }, None) => Ok(()),
        _ => Err(TenancyFailure::Internal),
    }
}

async fn require_current_role_admin<C: linex_application::Capability>(
    transaction: &mut Transaction<'_, Postgres>,
    grant: AuthorizationGrant<C>,
    lock_for_update: bool,
) -> Result<(OrganizationId, ProjectId), TenancyFailure> {
    let (organization_id, project_id) = project_scope(grant)?;
    let query = if lock_for_update {
        sqlx::query(CURRENT_ROLE_ADMIN_FOR_UPDATE)
    } else {
        sqlx::query(CURRENT_ROLE_ADMIN_FOR_KEY_SHARE)
    };
    let row = query
        .bind(organization_id.as_uuid())
        .bind(project_id.as_uuid())
        .bind(grant.actor_user_id().as_uuid())
        .fetch_optional(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .ok_or(TenancyFailure::NotFound)?;
    #[cfg(test)]
    if lock_for_update {
        crate::context::pause_after_organization_lock(organization_id).await;
    }
    if row
        .try_get::<String, _>("user_state")
        .map_err(|_| TenancyFailure::Internal)?
        != "active"
    {
        return Err(TenancyFailure::Forbidden);
    }
    match grant.basis() {
        AuthorizationBasis::PlatformAdministrator => {}
        AuthorizationBasis::OrganizationOwner { membership_id, .. } => {
            if row
                .try_get::<String, _>("lifecycle_state")
                .map_err(|_| TenancyFailure::Internal)?
                != "active"
            {
                return Err(TenancyFailure::OrganizationSuspended);
            }
            let current = sqlx::query_scalar::<_, String>(
                "SELECT role FROM linex.organization_memberships \
                 WHERE id = $1 AND organization_id = $2 AND user_id = $3 FOR KEY SHARE",
            )
            .bind(membership_id.as_uuid())
            .bind(organization_id.as_uuid())
            .bind(grant.actor_user_id().as_uuid())
            .fetch_optional(&mut **transaction)
            .await
            .map_err(|_| unavailable())?
            .ok_or(TenancyFailure::NotFound)?;
            if current != "owner" {
                return Err(TenancyFailure::Forbidden);
            }
        }
        AuthorizationBasis::ProjectRoleAssignment { .. } => return Err(TenancyFailure::Forbidden),
    }
    Ok((organization_id, project_id))
}

pub(crate) async fn increment_generation(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
) -> Result<(), TenancyFailure> {
    let changed = sqlx::query(
        "UPDATE linex.organizations \
         SET authorization_generation = authorization_generation + 1 \
         WHERE id = $1 AND authorization_generation < 9223372036854775807",
    )
    .bind(organization_id.as_uuid())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?
    .rows_affected();
    if changed != 1 {
        return Err(TenancyFailure::Internal);
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
async fn append_project_audit(
    transaction: &mut Transaction<'_, Postgres>,
    actor: UserId,
    platform: bool,
    organization_id: OrganizationId,
    project_id: ProjectId,
    action: &'static str,
    target_id: Option<ProjectRoleAssignmentId>,
    before: Option<serde_json::Value>,
    after: Option<serde_json::Value>,
    reason: Option<&AdministrativeReason>,
    correlation_id: linex_domain::CorrelationId,
) -> Result<(), TenancyFailure> {
    sqlx::query(
        "INSERT INTO linex.audit_events (id, actor_type, actor_user_id, effective_scope, \
            organization_id, project_id, action, target_type, target_id, before_state, \
            after_state, reason, correlation_id, occurred_at) \
         VALUES ($1, 'authenticated_user', $2, $3, $4, $5, $6, $7, $8, $9::jsonb, \
            $10::jsonb, $11, $12, transaction_timestamp())",
    )
    .bind(AuditEventId::generate().as_uuid())
    .bind(actor.as_uuid())
    .bind(if platform {
        "platform_organization"
    } else {
        "organization"
    })
    .bind(organization_id.as_uuid())
    .bind(project_id.as_uuid())
    .bind(action)
    .bind(if target_id.is_some() {
        "project_role_assignment"
    } else {
        "project_role_assignment_collection"
    })
    .bind(target_id.map(ProjectRoleAssignmentId::as_uuid))
    .bind(before.map(|v| v.to_string()))
    .bind(after.map(|v| v.to_string()))
    .bind(reason.map(AdministrativeReason::as_str))
    .bind(correlation_id.as_uuid())
    .execute(&mut **transaction)
    .await
    .map_err(|_| unavailable())?;
    Ok(())
}

async fn assignment_by_id(
    transaction: &mut Transaction<'_, Postgres>,
    organization_id: OrganizationId,
    project_id: ProjectId,
    assignment_id: ProjectRoleAssignmentId,
) -> Result<ProjectRoleAssignmentRecord, TenancyFailure> {
    let row = sqlx::query(ASSIGNMENT_BY_ID)
        .bind(organization_id.as_uuid())
        .bind(project_id.as_uuid())
        .bind(assignment_id.as_uuid())
        .fetch_optional(&mut **transaction)
        .await
        .map_err(|_| unavailable())?
        .ok_or(TenancyFailure::NotFound)?;
    assignment_from_row(&row)
}

async fn lock_idempotency(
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

#[derive(Serialize, Deserialize)]
struct StoredAssignment {
    id: String,
    organization_id: String,
    project_id: String,
    membership_id: String,
    user_id: String,
    github_login: String,
    display_name: Option<String>,
    role: String,
    revision: i64,
    created_at: String,
    updated_at: String,
}

fn stored(value: &ProjectRoleAssignmentRecord) -> StoredAssignment {
    StoredAssignment {
        id: value.id.to_string(),
        organization_id: value.organization_id.to_string(),
        project_id: value.project_id.to_string(),
        membership_id: value.organization_membership_id.to_string(),
        user_id: value.user_id.to_string(),
        github_login: value.github_login.clone(),
        display_name: value.display_name.clone(),
        role: value.role.as_str().to_owned(),
        revision: value.revision.get(),
        created_at: value.created_at.to_string(),
        updated_at: value.updated_at.to_string(),
    }
}

fn restored(value: StoredAssignment) -> Result<ProjectRoleAssignmentRecord, TenancyFailure> {
    Ok(ProjectRoleAssignmentRecord {
        id: value.id.parse().map_err(|_| TenancyFailure::Internal)?,
        organization_id: value
            .organization_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        project_id: value
            .project_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        organization_membership_id: value
            .membership_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        user_id: value
            .user_id
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        github_login: value.github_login,
        display_name: value.display_name,
        role: project_role(&value.role)?,
        revision: revision(value.revision)?,
        created_at: value
            .created_at
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
        updated_at: value
            .updated_at
            .parse()
            .map_err(|_| TenancyFailure::Internal)?,
    })
}

impl PostgresPersistence {
    pub(crate) fn project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        Box::pin(async move {
            let mut tx = begin_user_self(&self.pool, authenticated)
                .await
                .map_err(context_failure)?;
            let row = sqlx::query(
                "SELECT account.lifecycle_state AS user_state, account.revision AS user_revision, organization.id AS organization_id, \
                    organization.lifecycle_state, organization.authorization_generation, \
                    membership.id AS membership_id, membership.role AS membership_role, \
                    membership.revision AS membership_revision, project.id AS project_id, \
                    assignment.id AS assignment_id, assignment.role AS assignment_role, \
                    assignment.revision AS assignment_revision, transaction_timestamp() AS checked_at \
                 FROM linex.projects project \
                 JOIN linex.organizations organization ON organization.id = project.organization_id \
                 JOIN linex.organization_memberships membership \
                   ON membership.organization_id = organization.id AND membership.user_id = $1 \
                 JOIN linex.users account ON account.id = membership.user_id \
                 LEFT JOIN linex.project_role_assignments assignment \
                   ON assignment.project_id = project.id \
                  AND assignment.organization_membership_id = membership.id \
                 WHERE project.id = $2",
            ).bind(authenticated.user_id().as_uuid()).bind(project_id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(|_| unavailable())?
                .ok_or(TenancyFailure::NotFound)?;
            let assignment_id: Option<uuid::Uuid> = row
                .try_get("assignment_id")
                .map_err(|_| TenancyFailure::Internal)?;
            let assignment = assignment_id
                .map(|id| {
                    Ok((
                        ProjectRoleAssignmentId::from_uuid(id)
                            .map_err(|_| TenancyFailure::Internal)?,
                        project_role(
                            row.try_get("assignment_role")
                                .map_err(|_| TenancyFailure::Internal)?,
                        )?,
                        revision(
                            row.try_get("assignment_revision")
                                .map_err(|_| TenancyFailure::Internal)?,
                        )?,
                    ))
                })
                .transpose()?;
            let facts = factory.project(
                authenticated.user_id(),
                user_state(
                    row.try_get("user_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                revision(
                    row.try_get("user_revision")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                OrganizationId::from_uuid(
                    row.try_get("organization_id")
                        .map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                organization_state(
                    row.try_get("lifecycle_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                revision(
                    row.try_get("authorization_generation")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                MembershipId::from_uuid(
                    row.try_get("membership_id")
                        .map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                organization_role(
                    row.try_get("membership_role")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                revision(
                    row.try_get("membership_revision")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                project_id,
                assignment,
                timestamp(&row, "checked_at")?,
            );
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(facts)
        })
    }

    pub(crate) fn recheck_project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        self.project_authority(authenticated, project_id, factory)
    }

    pub(crate) fn admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        Box::pin(async move {
            let organization_id = match admin.scope() {
                linex_application::PlatformScope::Organization(id) => id,
                linex_application::PlatformScope::Global => return Err(TenancyFailure::Internal),
            };
            let mut tx = begin_platform(&self.pool, admin)
                .await
                .map_err(context_failure)?;
            let row = sqlx::query(
                "SELECT account.lifecycle_state AS user_state, account.revision AS user_revision, organization.lifecycle_state, \
                    organization.authorization_generation, transaction_timestamp() AS checked_at \
                 FROM linex.projects project \
                 JOIN linex.organizations organization ON organization.id = project.organization_id \
                 JOIN linex.users account ON account.id = $3 \
                 WHERE project.id = $1 AND project.organization_id = $2",
            ).bind(project_id.as_uuid()).bind(organization_id.as_uuid())
                .bind(admin.administrator_id().as_uuid()).fetch_optional(&mut *tx).await
                .map_err(|_| unavailable())?.ok_or(TenancyFailure::NotFound)?;
            let facts = factory.administrator(
                admin.administrator_id(),
                user_state(
                    row.try_get("user_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                revision(
                    row.try_get("user_revision")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                organization_id,
                organization_state(
                    row.try_get("lifecycle_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                revision(
                    row.try_get("authorization_generation")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                project_id,
                timestamp(&row, "checked_at")?,
            );
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(facts)
        })
    }

    pub(crate) fn recheck_admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        self.admin_project_authority(admin, project_id, factory)
    }

    pub(crate) fn list_project_roles(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        reason: Option<&AdministrativeReason>,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>> {
        let reason = reason.cloned();
        Box::pin(async move {
            validate_reason(grant, reason.as_ref())?;
            let platform = matches!(grant.basis(), AuthorizationBasis::PlatformAdministrator);
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let (organization_id, project_id) =
                require_current_role_admin(&mut tx, grant, false).await?;
            let (after_time, after_id) = after.map_or((None, None), |p| {
                (
                    Some(p.created_at.as_offset_datetime()),
                    Some(p.id.as_uuid()),
                )
            });
            let rows = sqlx::query(ASSIGNMENT_PAGE)
                .bind(organization_id.as_uuid())
                .bind(project_id.as_uuid())
                .bind(after_time)
                .bind(after_id)
                .bind(i64::from(limit + PAGE_EXTRA))
                .fetch_all(&mut *tx)
                .await
                .map_err(|_| unavailable())?;
            let has_more = rows.len() > usize::from(limit);
            let items = rows
                .iter()
                .take(usize::from(limit))
                .map(assignment_from_row)
                .collect::<Result<Vec<_>, _>>()?;
            if platform {
                append_project_audit(
                    &mut tx,
                    grant.actor_user_id(),
                    true,
                    organization_id,
                    project_id,
                    "project_roles.list_as_admin",
                    None,
                    None,
                    Some(json!({"result_count": items.len()})),
                    reason.as_ref(),
                    grant.correlation_id(),
                )
                .await?;
            }
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(Page { items, has_more })
        })
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one transaction keeps idempotency, authority, mutation, generation, and audit atomic"
    )]
    pub(crate) fn add_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: Option<&AdministrativeReason>,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>> {
        let reason = reason.cloned();
        Box::pin(async move {
            validate_reason(grant, reason.as_ref())?;
            let platform = matches!(grant.basis(), AuthorizationBasis::PlatformAdministrator);
            let operation = if platform {
                IdempotencyOperation::ProjectRoleAddAdministrator
            } else {
                IdempotencyOperation::ProjectRoleAddOwner
            };
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let (organization_id, project_id) =
                require_current_role_admin(&mut tx, grant, true).await?;
            lock_idempotency(&mut tx, &command.idempotency.key_hash).await?;
            delete_expired_organization_idempotency(
                &mut tx,
                organization_id,
                grant.actor_user_id(),
                operation,
                &command.idempotency.key_hash,
            )
            .await?;
            let replay = sqlx::query("SELECT request_fingerprint, response_body::text AS response_body FROM linex.organization_idempotency_records WHERE organization_id = $1 AND actor_user_id = $2 AND operation = $3 AND key_hash = $4")
                .bind(organization_id.as_uuid()).bind(grant.actor_user_id().as_uuid()).bind(operation.as_str())
                .bind(command.idempotency.key_hash.as_slice()).fetch_optional(&mut *tx).await.map_err(|_| unavailable())?;
            if let Some(row) = replay {
                let fingerprint: Vec<u8> = row
                    .try_get("request_fingerprint")
                    .map_err(|_| TenancyFailure::Internal)?;
                if fingerprint.as_slice() != command.idempotency.request_fingerprint {
                    return Err(TenancyFailure::IdempotencyKeyReused);
                }
                let value: StoredAssignment = serde_json::from_str(
                    row.try_get::<String, _>("response_body")
                        .map_err(|_| TenancyFailure::Internal)?
                        .as_str(),
                )
                .map_err(|_| TenancyFailure::Internal)?;
                tx.commit().await.map_err(|_| unavailable())?;
                return Ok(ProjectRoleCreation {
                    assignment: restored(value)?,
                    replayed: true,
                });
            }
            let target_user_id = sqlx::query_scalar::<_, uuid::Uuid>(
                "SELECT user_id FROM linex.organization_memberships \
                 WHERE id = $1 AND organization_id = $2",
            )
            .bind(command.membership_id.as_uuid())
            .bind(organization_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(|_| unavailable())?
            .ok_or(TenancyFailure::NotFound)?;
            let target_user_id =
                UserId::from_uuid(target_user_id).map_err(|_| TenancyFailure::Internal)?;
            lock_user(&mut tx, target_user_id).await?;
            let target = sqlx::query(
                "SELECT membership.user_id, membership.role, account.lifecycle_state, identity.login, identity.display_name \
                 FROM linex.organization_memberships membership \
                 JOIN linex.users account ON account.id = membership.user_id \
                 JOIN linex.github_identities identity ON identity.user_id = membership.user_id \
                 WHERE membership.id = $1 AND membership.organization_id = $2 \
                   AND membership.user_id = $3 FOR UPDATE OF membership",
            ).bind(command.membership_id.as_uuid()).bind(organization_id.as_uuid()).bind(target_user_id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(|_| unavailable())?.ok_or(TenancyFailure::NotFound)?;
            decide_project_role_assignment_target(
                organization_role(
                    target
                        .try_get("role")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                user_state(
                    target
                        .try_get("lifecycle_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
            )?;
            let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM linex.project_role_assignments WHERE project_id = $1 AND organization_membership_id = $2)")
                .bind(project_id.as_uuid()).bind(command.membership_id.as_uuid()).fetch_one(&mut *tx).await.map_err(|_| unavailable())?;
            if exists {
                return Err(TenancyFailure::ProjectRoleAssignmentExists);
            }
            let inserted = sqlx::query("INSERT INTO linex.project_role_assignments (id, organization_id, project_id, organization_membership_id, membership_role, role, revision, created_at, updated_at) VALUES ($1, $2, $3, $4, 'member', $5, 1, transaction_timestamp(), transaction_timestamp()) RETURNING created_at, updated_at")
                .bind(command.assignment_id.as_uuid()).bind(organization_id.as_uuid()).bind(project_id.as_uuid())
                .bind(command.membership_id.as_uuid()).bind(command.role.as_str()).fetch_one(&mut *tx).await.map_err(|_| unavailable())?;
            let assignment = ProjectRoleAssignmentRecord {
                id: command.assignment_id,
                organization_id,
                project_id,
                organization_membership_id: command.membership_id,
                user_id: UserId::from_uuid(
                    target
                        .try_get("user_id")
                        .map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                github_login: target
                    .try_get("login")
                    .map_err(|_| TenancyFailure::Internal)?,
                display_name: target
                    .try_get("display_name")
                    .map_err(|_| TenancyFailure::Internal)?,
                role: command.role,
                revision: Revision::new(1).map_err(|_| TenancyFailure::Internal)?,
                created_at: timestamp(&inserted, "created_at")?,
                updated_at: timestamp(&inserted, "updated_at")?,
            };
            increment_generation(&mut tx, organization_id).await?;
            append_project_audit(&mut tx, grant.actor_user_id(), platform, organization_id, project_id,
                "project_role.add", Some(assignment.id), None,
                Some(json!({"role": assignment.role.as_str(), "revision": assignment.revision.get()})), reason.as_ref(), grant.correlation_id()).await?;
            let body = serde_json::to_string(&stored(&assignment))
                .map_err(|_| TenancyFailure::Internal)?;
            let location = if platform {
                format!(
                    "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{}",
                    assignment.id
                )
            } else {
                format!("/api/v1/projects/{project_id}/roles/{}", assignment.id)
            };
            sqlx::query("INSERT INTO linex.organization_idempotency_records (id, organization_id, actor_user_id, operation, key_hash, request_fingerprint, response_status, response_body, response_etag, response_location, created_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, 201, $7::jsonb, $8, $9, transaction_timestamp(), transaction_timestamp() + interval '24 hours')")
                .bind(IdempotencyRecordId::generate().as_uuid()).bind(organization_id.as_uuid()).bind(grant.actor_user_id().as_uuid())
                .bind(operation.as_str()).bind(command.idempotency.key_hash.as_slice()).bind(command.idempotency.request_fingerprint.as_slice())
                .bind(body).bind(format!("\"rev-{}\"", assignment.revision.get())).bind(location)
                .execute(&mut *tx).await.map_err(|_| unavailable())?;
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(ProjectRoleCreation {
                assignment,
                replayed: false,
            })
        })
    }

    pub(crate) fn change_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: Option<&AdministrativeReason>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>> {
        let reason = reason.cloned();
        Box::pin(async move {
            validate_reason(grant, reason.as_ref())?;
            let platform = matches!(grant.basis(), AuthorizationBasis::PlatformAdministrator);
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let (organization_id, project_id) =
                require_current_role_admin(&mut tx, grant, true).await?;
            let before =
                assignment_by_id(&mut tx, organization_id, project_id, assignment_id).await?;
            if before.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            if before.role == role {
                return Err(TenancyFailure::InvalidTransition);
            }
            lock_user(&mut tx, before.user_id).await?;
            let target = sqlx::query("SELECT membership.role, account.lifecycle_state FROM linex.organization_memberships membership JOIN linex.users account ON account.id = membership.user_id WHERE membership.id = $1 AND membership.organization_id = $2 AND membership.user_id = $3 FOR UPDATE OF membership")
                .bind(before.organization_membership_id.as_uuid()).bind(organization_id.as_uuid()).bind(before.user_id.as_uuid())
                .fetch_optional(&mut *tx).await.map_err(|_| unavailable())?.ok_or(TenancyFailure::NotFound)?;
            decide_project_role_assignment_target(
                organization_role(
                    target
                        .try_get("role")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                user_state(
                    target
                        .try_get("lifecycle_state")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
            )?;
            let changed = sqlx::query("UPDATE linex.project_role_assignments SET role = $4, revision = revision + 1, updated_at = transaction_timestamp() WHERE id = $1 AND organization_id = $2 AND project_id = $3 AND revision = $5")
                .bind(assignment_id.as_uuid()).bind(organization_id.as_uuid()).bind(project_id.as_uuid()).bind(role.as_str()).bind(expected.get())
                .execute(&mut *tx).await.map_err(|_| unavailable())?.rows_affected();
            if changed != 1 {
                return Err(TenancyFailure::RevisionConflict);
            }
            let after =
                assignment_by_id(&mut tx, organization_id, project_id, assignment_id).await?;
            increment_generation(&mut tx, organization_id).await?;
            append_project_audit(
                &mut tx,
                grant.actor_user_id(),
                platform,
                organization_id,
                project_id,
                "project_role.change",
                Some(assignment_id),
                Some(json!({"role": before.role.as_str(), "revision": before.revision.get()})),
                Some(json!({"role": after.role.as_str(), "revision": after.revision.get()})),
                reason.as_ref(),
                grant.correlation_id(),
            )
            .await?;
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(after)
        })
    }

    pub(crate) fn remove_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: Option<&AdministrativeReason>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        let reason = reason.cloned();
        Box::pin(async move {
            validate_reason(grant, reason.as_ref())?;
            let platform = matches!(grant.basis(), AuthorizationBasis::PlatformAdministrator);
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let (organization_id, project_id) =
                require_current_role_admin(&mut tx, grant, true).await?;
            let before =
                assignment_by_id(&mut tx, organization_id, project_id, assignment_id).await?;
            if before.revision != expected {
                return Err(TenancyFailure::RevisionConflict);
            }
            let changed = sqlx::query("DELETE FROM linex.project_role_assignments WHERE id = $1 AND organization_id = $2 AND project_id = $3 AND revision = $4")
                .bind(assignment_id.as_uuid()).bind(organization_id.as_uuid()).bind(project_id.as_uuid()).bind(expected.get())
                .execute(&mut *tx).await.map_err(|_| unavailable())?.rows_affected();
            if changed != 1 {
                return Err(TenancyFailure::RevisionConflict);
            }
            increment_generation(&mut tx, organization_id).await?;
            append_project_audit(
                &mut tx,
                grant.actor_user_id(),
                platform,
                organization_id,
                project_id,
                "project_role.remove",
                Some(assignment_id),
                Some(json!({"role": before.role.as_str(), "revision": before.revision.get()})),
                None,
                reason.as_ref(),
                grant.correlation_id(),
            )
            .await?;
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(())
        })
    }
}

impl ProjectAuthorizationRepository for PostgresPersistence {
    fn project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        PostgresPersistence::project_authority(self, authenticated, project_id, factory)
    }

    fn recheck_project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
        PostgresPersistence::recheck_project_authority(self, authenticated, project_id, factory)
    }
}

impl PlatformProjectAuthorizationRepository for PostgresPersistence {
    fn admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        PostgresPersistence::admin_project_authority(self, admin, project_id, factory)
    }

    fn recheck_admin_project_authority<'a>(
        &'a self,
        admin: linex_application::PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
        PostgresPersistence::recheck_admin_project_authority(self, admin, project_id, factory)
    }
}

impl ProjectRoleRepository for PostgresPersistence {
    fn list_project_roles(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>> {
        PostgresPersistence::list_project_roles(self, grant, None, after, limit)
    }

    fn add_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>> {
        PostgresPersistence::add_project_role(self, grant, None, command)
    }

    fn change_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>> {
        PostgresPersistence::change_project_role(self, grant, None, assignment_id, expected, role)
    }

    fn remove_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        PostgresPersistence::remove_project_role(self, grant, None, assignment_id, expected)
    }
}

impl PlatformProjectRoleRepository for PostgresPersistence {
    fn list_project_roles_as_admin(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        reason: &AdministrativeReason,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>> {
        PostgresPersistence::list_project_roles(self, grant, Some(reason), after, limit)
    }

    fn add_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>> {
        PostgresPersistence::add_project_role(self, grant, Some(reason), command)
    }

    fn change_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>> {
        PostgresPersistence::change_project_role(
            self,
            grant,
            Some(reason),
            assignment_id,
            expected,
            role,
        )
    }

    fn remove_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        PostgresPersistence::remove_project_role(self, grant, Some(reason), assignment_id, expected)
    }
}

impl ProjectProjectionRepository for PostgresPersistence {
    fn viewer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
    ) -> BoxFuture<'_, Result<ViewerProjectProjection, TenancyFailure>> {
        Box::pin(async move {
            let project_id = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let row = sqlx::query("SELECT id, display_name, lifecycle_state, revision, created_at FROM linex.projects WHERE id = $1 AND lifecycle_state <> 'deleting'")
                .bind(project_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| unavailable())?
                .ok_or(TenancyFailure::NotFound)?;
            let projection = ViewerProjectProjection {
                name: linex_domain::ProjectName::new(
                    row.try_get("display_name")
                        .map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                lifecycle: match row
                    .try_get::<&str, _>("lifecycle_state")
                    .map_err(|_| TenancyFailure::Internal)?
                {
                    "draft" => linex_domain::ProjectLifecycle::Draft,
                    "enabled" => linex_domain::ProjectLifecycle::Enabled,
                    "disabled" => linex_domain::ProjectLifecycle::Disabled,
                    _ => return Err(TenancyFailure::NotFound),
                },
                revision: revision(
                    row.try_get("revision")
                        .map_err(|_| TenancyFailure::Internal)?,
                )?,
                project_id: ProjectId::from_uuid(
                    row.try_get("id").map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                created_at: timestamp(&row, "created_at")?,
            };
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(projection)
        })
    }

    fn developer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
    ) -> BoxFuture<'_, Result<DeveloperProjectProjection, TenancyFailure>> {
        Box::pin(async move {
            let project_id = grant
                .scope()
                .project_id()
                .ok_or(TenancyFailure::Forbidden)?;
            let mut tx = begin_for_grant(&self.pool, grant).await?;
            let row = sqlx::query("SELECT id, created_at FROM linex.projects WHERE id = $1")
                .bind(project_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(|_| unavailable())?
                .ok_or(TenancyFailure::NotFound)?;
            let projection = DeveloperProjectProjection {
                project_id: ProjectId::from_uuid(
                    row.try_get("id").map_err(|_| TenancyFailure::Internal)?,
                )
                .map_err(|_| TenancyFailure::Internal)?,
                created_at: timestamp(&row, "created_at")?,
            };
            tx.commit().await.map_err(|_| unavailable())?;
            Ok(projection)
        })
    }
}
