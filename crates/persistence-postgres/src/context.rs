//! Transaction-local installation of already-authorized application contexts.

use linex_application::{
    AuthenticatedUserContext, OrganizationMemberContext, PlatformAdminContext, PlatformScope,
    TenantContext,
};
use linex_domain::UserId;
use linex_domain::{Actor, SystemActor};
use sqlx::{PgPool, Postgres, Transaction};

use crate::{PersistenceError, PersistenceErrorKind};

const INSTALL_CONTEXT: &str = "SELECT \
    pg_catalog.set_config('linex.context_mode', $1, true), \
    pg_catalog.set_config('linex.organization_id', $2, true), \
    pg_catalog.set_config('linex.user_id', $3, true), \
    pg_catalog.set_config('linex.system_actor', $4, true), \
    pg_catalog.set_config('linex.platform_admin_id', $5, true), \
    pg_catalog.set_config('linex.correlation_id', $6, true)";

struct ContextValues {
    mode: &'static str,
    organization_id: String,
    user_id: String,
    system_actor: &'static str,
    platform_admin_id: String,
    correlation_id: String,
}

impl ContextValues {
    fn user_self(context: AuthenticatedUserContext) -> Self {
        Self {
            mode: "user_self",
            organization_id: String::new(),
            user_id: context.user_id().to_string(),
            system_actor: "",
            platform_admin_id: String::new(),
            correlation_id: context.correlation_id().to_string(),
        }
    }

    fn tenant(context: TenantContext) -> Self {
        let (user_id, system_actor) = match context.actor() {
            Actor::User(user_id) => (user_id.to_string(), ""),
            Actor::System(SystemActor::Manager) => (String::new(), "manager"),
        };
        Self {
            mode: "tenant",
            organization_id: context.organization_id().to_string(),
            user_id,
            system_actor,
            platform_admin_id: String::new(),
            correlation_id: context.correlation_id().to_string(),
        }
    }

    fn platform(context: PlatformAdminContext) -> Self {
        let (mode, organization_id) = match context.scope() {
            PlatformScope::Global => ("platform_global", String::new()),
            PlatformScope::Organization(organization_id) => {
                ("platform_organization", organization_id.to_string())
            }
        };
        Self {
            mode,
            organization_id,
            user_id: String::new(),
            system_actor: "",
            platform_admin_id: context.administrator_id().to_string(),
            correlation_id: context.correlation_id().to_string(),
        }
    }
}

async fn begin_with_context(
    pool: &PgPool,
    context: ContextValues,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut transaction = pool
        .begin()
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    sqlx::query(INSTALL_CONTEXT)
        .bind(context.mode)
        .bind(context.organization_id)
        .bind(context.user_id)
        .bind(context.system_actor)
        .bind(context.platform_admin_id)
        .bind(context.correlation_id)
        .execute(&mut *transaction)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    Ok(transaction)
}

async fn require_active_user(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(), PersistenceError> {
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state = 'active' FROM linex.users WHERE id = $1 FOR SHARE",
    )
    .bind(user_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?
    .unwrap_or(false);
    if !active {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    Ok(())
}

/// Adapter-internal tenant transaction entry point. Repository modules may use
/// the returned transaction only after this function has installed context.
#[allow(dead_code, reason = "M2.5 repository methods will consume this seam")]
pub(crate) async fn begin_tenant(
    pool: &PgPool,
    context: TenantContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    begin_with_context(pool, ContextValues::tenant(context)).await
}

pub(crate) async fn begin_user_self(
    pool: &PgPool,
    context: AuthenticatedUserContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut transaction = begin_with_context(pool, ContextValues::user_self(context)).await?;
    require_active_user(&mut transaction, context.user_id()).await?;
    Ok(transaction)
}

pub(crate) async fn begin_member(
    pool: &PgPool,
    context: OrganizationMemberContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut transaction =
        begin_with_context(pool, ContextValues::tenant(context.tenant_context())).await?;
    require_active_user(&mut transaction, context.user_id()).await?;
    Ok(transaction)
}

/// Adapter-internal platform transaction entry point with an explicit typed scope.
#[allow(
    dead_code,
    reason = "M2.3/M2.5 platform repositories will consume this seam"
)]
pub(crate) async fn begin_platform(
    pool: &PgPool,
    context: PlatformAdminContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut transaction = begin_with_context(pool, ContextValues::platform(context)).await?;
    require_active_user(&mut transaction, context.administrator_id()).await?;
    Ok(transaction)
}

#[cfg(test)]
pub(crate) async fn begin_test_context<'a>(
    pool: &'a PgPool,
    mode: &'static str,
    organization_id: String,
    user_id: String,
    system_actor: &'static str,
    platform_admin_id: String,
    correlation_id: String,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    begin_with_context(
        pool,
        ContextValues {
            mode,
            organization_id,
            user_id,
            system_actor,
            platform_admin_id,
            correlation_id,
        },
    )
    .await
}
