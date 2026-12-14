//! Transaction-local installation of already-authorized application contexts.

use linex_application::{
    AuthenticatedUserContext, OrganizationMemberContext, PlatformAdminContext, PlatformScope,
    TenantContext,
};
use linex_domain::{Actor, CorrelationId, OrganizationId, SystemActor, UserId, UserState};
use sqlx::{PgPool, Postgres, Transaction};

#[cfg(test)]
use std::sync::{Arc, Mutex, OnceLock};

#[cfg(test)]
use tokio::sync::Barrier;

use crate::{PersistenceError, PersistenceErrorKind};

const INSTALL_CONTEXT: &str = "SELECT \
    pg_catalog.set_config('linex.context_mode', $1, true), \
    pg_catalog.set_config('linex.organization_id', $2, true), \
    pg_catalog.set_config('linex.user_id', $3, true), \
    pg_catalog.set_config('linex.system_actor', $4, true), \
    pg_catalog.set_config('linex.platform_admin_id', $5, true), \
    pg_catalog.set_config('linex.correlation_id', $6, true), \
    pg_catalog.set_config('linex.bootstrap_operation', $7, true), \
    pg_catalog.set_config('linex.eligible_email', $8, true), \
    pg_catalog.set_config('linex.project_recovery_id', '', true), \
    pg_catalog.set_config('linex.project_configuration_id', '', true), \
    pg_catalog.set_config('linex.project_role_maintenance', '', true), \
    pg_catalog.set_config('linex.project_setup_operation_id', '', true), \
    pg_catalog.set_config('linex.plane_callback_hash', '', true), \
    pg_catalog.set_config('linex.plane_callback_project', '', true), \
    pg_catalog.set_config('linex.plane_callback_secret', '', true), \
    pg_catalog.set_config('linex.workflow_project', '', true), \
    pg_catalog.set_config('linex.merge_settings_task', '', true), \
    pg_catalog.set_config('linex.task_job_id', '', true), \
    pg_catalog.set_config('linex.task_job_enqueue', '', true), \
    pg_catalog.set_config('linex.provider_effect_enqueue', '', true), \
    pg_catalog.set_config('linex.provider_effect_id', '', true), \
    pg_catalog.set_config('linex.provider_checkpoint_id', '', true), \
    pg_catalog.set_config('linex.credential_rotation', '', true), \
    pg_catalog.set_config('linex.codex_cleanup_attempt', '', true), \
    pg_catalog.set_config('linex.codex_use_version', '', true), \
    pg_catalog.set_config('linex.codex_use_execution', '', true), \
    pg_catalog.set_config('linex.codex_cleanup_owner', '', true)";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum IdentityOperation {
    OauthProtocol,
    IdentityRefresh,
    SessionProtocol,
    RateLimit,
}

impl IdentityOperation {
    const fn as_str(self) -> &'static str {
        match self {
            Self::OauthProtocol => "oauth_protocol",
            Self::IdentityRefresh => "identity_refresh",
            Self::SessionProtocol => "session_protocol",
            Self::RateLimit => "rate_limit",
        }
    }
}

struct ContextValues {
    mode: &'static str,
    organization_id: String,
    user_id: String,
    system_actor: &'static str,
    platform_admin_id: String,
    correlation_id: String,
    bootstrap_operation: &'static str,
    eligible_email: &'static str,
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
            bootstrap_operation: "",
            eligible_email: "",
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
            bootstrap_operation: "",
            eligible_email: "",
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
            bootstrap_operation: "",
            eligible_email: "",
        }
    }

    fn identity(operation: IdentityOperation) -> Self {
        Self {
            mode: "identity_bootstrap",
            organization_id: String::new(),
            user_id: String::new(),
            system_actor: "",
            platform_admin_id: String::new(),
            correlation_id: CorrelationId::generate().to_string(),
            bootstrap_operation: operation.as_str(),
            eligible_email: "",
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
    install_context(&mut transaction, context).await?;
    Ok(transaction)
}

async fn install_context(
    transaction: &mut Transaction<'_, Postgres>,
    context: ContextValues,
) -> Result<(), PersistenceError> {
    sqlx::query(INSTALL_CONTEXT)
        .bind(context.mode)
        .bind(context.organization_id)
        .bind(context.user_id)
        .bind(context.system_actor)
        .bind(context.platform_admin_id)
        .bind(context.correlation_id)
        .bind(context.bootstrap_operation)
        .bind(context.eligible_email)
        .execute(&mut **transaction)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    Ok(())
}

/// The stream holds current actor and tenant locks before its final session
/// check. The session protocol is the last operation in this transaction.
pub(crate) async fn enter_session_check(
    transaction: &mut Transaction<'_, Postgres>,
) -> Result<(), PersistenceError> {
    install_context(
        transaction,
        ContextValues::identity(IdentityOperation::SessionProtocol),
    )
    .await
}

/// Restores the scope of an already authorized project transaction after its
/// session check. Locks acquired in either scope remain held until commit.
pub(crate) async fn restore_project_context<C: linex_application::Capability>(
    transaction: &mut Transaction<'_, Postgres>,
    grant: linex_application::AuthorizationGrant<C>,
) -> Result<(), PersistenceError> {
    if grant.scope().project_id().is_none() {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    let context = match grant.platform_context() {
        Some(admin) => ContextValues::platform(admin),
        None => ContextValues::tenant(grant.tenant_context()),
    };
    install_context(transaction, context).await
}

/// Reads the pinned settings after the workflow has locked and authorized the
/// tenant and project. The caller restores its authority before any writes.
pub(crate) async fn enter_merge_settings_read(
    transaction: &mut Transaction<'_, Postgres>,
    organization: OrganizationId,
    correlation: CorrelationId,
) -> Result<(), PersistenceError> {
    install_context(
        transaction,
        ContextValues {
            mode: "tenant",
            organization_id: organization.to_string(),
            user_id: String::new(),
            system_actor: "manager",
            platform_admin_id: String::new(),
            correlation_id: correlation.to_string(),
            bootstrap_operation: "",
            eligible_email: "",
        },
    )
    .await
}

pub(crate) async fn begin_plane_setup_route<'a>(
    pool: &'a PgPool,
    locator_hash: &str,
    correlation: CorrelationId,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "plane_setup_route";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    values.correlation_id = correlation.to_string();
    let mut tx = begin_with_context(pool, values).await?;
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_callback_hash',$1,true)")
        .bind(locator_hash)
        .execute(&mut *tx)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(tx)
}
pub(crate) enum PlaneSetupCallbackMode {
    Read,
    Verified,
}

pub(crate) async fn begin_plane_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "plane_ingestion_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    values.correlation_id = CorrelationId::generate().to_string();
    begin_with_context(pool, values).await
}

pub(crate) async fn begin_task_job_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "task_job_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    begin_with_context(pool, values).await
}

/// Retained job obligations are accessible without opening the ordinary tenant
/// transaction. No workflow queries run from this entry point.
pub(crate) async fn begin_task_job(
    pool: &PgPool,
    context: TenantContext,
    route: linex_application::workflow::jobs::JobRoute,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    begin_with_context(pool, task_job_values(context, route)?).await
}

/// Switch only after all authorized workflow writes have been staged. The
/// final job write uses the same narrow context as a claim or renewal.
pub(crate) async fn enter_task_job_completion(
    tx: &mut Transaction<'_, Postgres>,
    context: TenantContext,
    route: linex_application::workflow::jobs::JobRoute,
) -> Result<(), PersistenceError> {
    install_context(tx, task_job_values(context, route)?).await
}

fn task_job_values(
    context: TenantContext,
    route: linex_application::workflow::jobs::JobRoute,
) -> Result<ContextValues, PersistenceError> {
    if context.actor() != Actor::System(SystemActor::Manager)
        || context.organization_id() != route.organization
    {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    let mut values = ContextValues::tenant(context);
    values.mode = "task_job_work";
    Ok(values)
}

pub(crate) async fn begin_plane_work(
    pool: &PgPool,
    context: TenantContext,
    route: linex_application::plane_ingestion::PlaneWorkRoute,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    if context.actor() != Actor::System(SystemActor::Manager)
        || context.organization_id() != route.organization
    {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    let mut tx = begin_with_context(pool, ContextValues::tenant(context)).await?;
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_job_project',$1,true),pg_catalog.set_config('linex.plane_job_delivery',$2,true),pg_catalog.set_config('linex.plane_job_kind',$3,true)")
        .bind(route.project.to_string()).bind(route.delivery.to_string()).bind(route.kind.as_str())
        .execute(&mut *tx).await.map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(tx)
}
pub(crate) struct PlaneSetupCallbackContext<'a> {
    pub(crate) locator_hash: &'a str,
    pub(crate) organization: linex_domain::OrganizationId,
    pub(crate) project: linex_domain::ProjectId,
    pub(crate) secret: Option<linex_domain::CredentialVersionId>,
    pub(crate) correlation: CorrelationId,
    pub(crate) mode: PlaneSetupCallbackMode,
}
pub(crate) async fn begin_plane_setup_callback<'a>(
    pool: &'a PgPool,
    context: PlaneSetupCallbackContext<'_>,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = match context.mode {
        PlaneSetupCallbackMode::Read => "plane_setup_callback",
        PlaneSetupCallbackMode::Verified => "plane_setup_verified",
    };
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    values.organization_id = context.organization.to_string();
    values.correlation_id = context.correlation.to_string();
    let mut tx = begin_with_context(pool, values).await?;
    sqlx::query("SELECT pg_catalog.set_config('linex.plane_callback_hash',$1,true),pg_catalog.set_config('linex.plane_callback_project',$2,true),pg_catalog.set_config('linex.plane_callback_secret',$3,true)")
        .bind(context.locator_hash).bind(context.project.to_string()).bind(context.secret.map(|id|id.to_string()).unwrap_or_default()).execute(&mut *tx).await.map_err(|_|PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(tx)
}

/// A signature-verified observation can inspect only its installation locators.
pub(crate) async fn begin_github_routes<'a>(
    pool: &'a PgPool,
    observation: &linex_application::git_connections::lifecycle::VerifiedGitLifecycle,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "github_installation_route";
    values.bootstrap_operation = "";
    values.correlation_id = observation.correlation_id().to_string();
    let mut tx = begin_with_context(pool, values).await?;
    install_github_scope(&mut tx, observation, "").await?;
    Ok(tx)
}

pub(crate) async fn begin_github_lifecycle<'a>(
    pool: &'a PgPool,
    scope: &linex_application::git_connections::lifecycle::GitLifecycleScope,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    let mut values = ContextValues::tenant(scope.context());
    values.mode = "github_lifecycle_tenant";
    let mut tx = begin_with_context(pool, values).await?;
    install_github_scope(
        &mut tx,
        scope.observation(),
        &scope.route().connection_id.to_string(),
    )
    .await?;
    Ok(tx)
}

async fn install_github_scope(
    tx: &mut Transaction<'_, Postgres>,
    observation: &linex_application::git_connections::lifecycle::VerifiedGitLifecycle,
    connection: &str,
) -> Result<(), PersistenceError> {
    sqlx::query("SELECT pg_catalog.set_config('linex.github_app_id',$1,true), pg_catalog.set_config('linex.github_installation_id',$2,true), pg_catalog.set_config('linex.github_connection_id',$3,true)")
        .bind(observation.app_id().to_string()).bind(observation.installation_id().to_string()).bind(connection)
        .execute(&mut **tx).await.map_err(|_| PersistenceError::new(PersistenceErrorKind::InvalidSession))?;
    Ok(())
}

pub(crate) async fn begin_identity(
    pool: &PgPool,
    operation: IdentityOperation,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    begin_with_context(pool, ContextValues::identity(operation)).await
}

pub(crate) async fn lock_user_state(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<Option<UserState>, PersistenceError> {
    let state = sqlx::query_scalar::<_, String>(
        "SELECT lifecycle_state FROM linex.users WHERE id = $1 FOR UPDATE",
    )
    .bind(user_id.as_uuid())
    .fetch_optional(&mut **transaction)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    let state = state
        .map(|state| match state.as_str() {
            "active" => Ok(UserState::Active),
            "suspended" => Ok(UserState::Suspended),
            _ => Err(PersistenceError::new(PersistenceErrorKind::Unavailable)),
        })
        .transpose()?;
    #[cfg(test)]
    if state.is_some() {
        pause_after_user_lock(user_id).await;
    }
    Ok(state)
}

#[cfg(test)]
struct UserLockBarrier {
    user_id: UserId,
    entered: Arc<Barrier>,
    release: Arc<Barrier>,
}

#[cfg(test)]
fn user_lock_barrier() -> &'static Mutex<Option<UserLockBarrier>> {
    static BARRIER: OnceLock<Mutex<Option<UserLockBarrier>>> = OnceLock::new();
    BARRIER.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn install_user_lock_barrier(user_id: UserId) -> (Arc<Barrier>, Arc<Barrier>) {
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let mut slot = user_lock_barrier()
        .lock()
        .expect("user-lock test barrier must remain usable");
    assert!(
        slot.is_none(),
        "only one user-lock barrier may be installed"
    );
    *slot = Some(UserLockBarrier {
        user_id,
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
    });
    (entered, release)
}

#[cfg(test)]
async fn pause_after_user_lock(user_id: UserId) {
    let barrier = {
        let mut slot = user_lock_barrier()
            .lock()
            .expect("user-lock test barrier must remain usable");
        if slot
            .as_ref()
            .is_some_and(|barrier| barrier.user_id == user_id)
        {
            slot.take()
        } else {
            None
        }
    };
    if let Some(barrier) = barrier {
        barrier.entered.wait().await;
        barrier.release.wait().await;
    }
}

#[cfg(test)]
struct OrganizationLockBarrier {
    organization_id: OrganizationId,
    entered: Arc<Barrier>,
    release: Arc<Barrier>,
}

#[cfg(test)]
fn organization_lock_barrier() -> &'static Mutex<Option<OrganizationLockBarrier>> {
    static BARRIER: OnceLock<Mutex<Option<OrganizationLockBarrier>>> = OnceLock::new();
    BARRIER.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn install_organization_lock_barrier(
    organization_id: OrganizationId,
) -> (Arc<Barrier>, Arc<Barrier>) {
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let mut slot = organization_lock_barrier()
        .lock()
        .expect("organization-lock test barrier must remain usable");
    assert!(
        slot.is_none(),
        "only one organization-lock barrier may be installed"
    );
    *slot = Some(OrganizationLockBarrier {
        organization_id,
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
    });
    (entered, release)
}

#[cfg(test)]
pub(crate) async fn pause_after_organization_lock(organization_id: OrganizationId) {
    let barrier = {
        let mut slot = organization_lock_barrier()
            .lock()
            .expect("organization-lock test barrier must remain usable");
        if slot
            .as_ref()
            .is_some_and(|barrier| barrier.organization_id == organization_id)
        {
            slot.take()
        } else {
            None
        }
    };
    if let Some(barrier) = barrier {
        barrier.entered.wait().await;
        barrier.release.wait().await;
    }
}

async fn require_active_user(
    transaction: &mut Transaction<'_, Postgres>,
    user_id: UserId,
) -> Result<(), PersistenceError> {
    if lock_user_state(transaction, user_id).await? != Some(UserState::Active) {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    Ok(())
}

#[cfg(test)]
struct ActiveTenantBarrier {
    actor: UserId,
    entered: Arc<Barrier>,
    release: Arc<Barrier>,
}

#[cfg(test)]
fn active_tenant_barrier() -> &'static Mutex<Option<ActiveTenantBarrier>> {
    static BARRIER: OnceLock<Mutex<Option<ActiveTenantBarrier>>> = OnceLock::new();
    BARRIER.get_or_init(|| Mutex::new(None))
}

#[cfg(test)]
pub(crate) fn install_active_tenant_barrier(actor: UserId) -> (Arc<Barrier>, Arc<Barrier>) {
    let entered = Arc::new(Barrier::new(2));
    let release = Arc::new(Barrier::new(2));
    let mut slot = active_tenant_barrier()
        .lock()
        .expect("active-tenant test barrier lock must remain usable");
    assert!(
        slot.is_none(),
        "only one active-tenant barrier may be installed"
    );
    *slot = Some(ActiveTenantBarrier {
        actor,
        entered: Arc::clone(&entered),
        release: Arc::clone(&release),
    });
    (entered, release)
}

#[cfg(test)]
async fn pause_after_active_user_lock(actor: UserId) {
    let barrier = {
        let mut slot = active_tenant_barrier()
            .lock()
            .expect("active-tenant test barrier lock must remain usable");
        if slot.as_ref().is_some_and(|barrier| barrier.actor == actor) {
            slot.take()
        } else {
            None
        }
    };
    if let Some(barrier) = barrier {
        barrier.entered.wait().await;
        barrier.release.wait().await;
    }
}

/// Adapter-internal trusted-Manager tenant transaction entry point.
///
/// Human operations must use the narrower member/active-user entry points.
/// The organization is rechecked active while the transaction is current.
#[allow(dead_code, reason = "future tenant-job repositories consume this seam")]
pub(crate) async fn begin_tenant(
    pool: &PgPool,
    context: TenantContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    if context.actor() != Actor::System(SystemActor::Manager) {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    let mut transaction = begin_with_context(pool, ContextValues::tenant(context)).await?;
    let active = sqlx::query_scalar::<_, bool>(
        "SELECT lifecycle_state = 'active' FROM linex.organizations WHERE id = $1 FOR SHARE",
    )
    .bind(context.organization_id().as_uuid())
    .fetch_optional(&mut *transaction)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?
    .unwrap_or(false);
    if !active {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    }
    Ok(transaction)
}

/// Starts an ordinary user transaction by locking and rechecking the actor
/// before any organization or project row can be locked.
pub(crate) async fn begin_codex_use(
    pool: &PgPool,
    scope: linex_application::codex_credentials::execution::ExecutionCredentialScope,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    begin_with_context(pool, ContextValues::tenant(scope.tenant_context())).await
}

pub(crate) async fn begin_active_tenant(
    pool: &PgPool,
    context: TenantContext,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let Actor::User(user_id) = context.actor() else {
        return Err(PersistenceError::new(PersistenceErrorKind::InvalidSession));
    };
    let mut transaction = begin_with_context(pool, ContextValues::tenant(context)).await?;
    require_active_user(&mut transaction, user_id).await?;
    #[cfg(test)]
    pause_after_active_user_lock(user_id).await;
    Ok(transaction)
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

pub(crate) async fn enter_key_lifecycle(
    transaction: &mut Transaction<'_, Postgres>,
    scope: PlatformAdminContext,
) -> Result<(), PersistenceError> {
    install_context(transaction, ContextValues::platform(scope)).await?;
    if matches!(scope.scope(), PlatformScope::Organization(_)) {
        sqlx::query("SELECT pg_catalog.set_config('linex.credential_rotation','on',true)")
            .execute(&mut **transaction)
            .await
            .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    }
    Ok(())
}

pub(crate) async fn begin_key_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "credential_key_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    begin_with_context(pool, values).await
}

pub(crate) async fn begin_codex_device_cleanup(
    pool: &PgPool,
    organization: OrganizationId,
    actor: UserId,
    correlation: CorrelationId,
    lease: linex_application::codex_credentials::DeviceLease,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "codex_device_cleanup";
    values.system_actor = "manager";
    values.organization_id = organization.to_string();
    values.user_id = actor.to_string();
    values.correlation_id = correlation.to_string();
    values.bootstrap_operation = "";
    let mut tx = begin_with_context(pool, values).await?;
    sqlx::query(
        "SELECT pg_catalog.set_config('linex.codex_cleanup_attempt',$1,true),
        pg_catalog.set_config('linex.codex_cleanup_owner',$2,true)",
    )
    .bind(lease.attempt.to_string())
    .bind(lease.owner.to_string())
    .execute(&mut *tx)
    .await
    .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(tx)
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
            bootstrap_operation: "",
            eligible_email: "",
        },
    )
    .await
}

#[cfg(test)]
pub(crate) async fn begin_test_identity_context<'a>(
    pool: &'a PgPool,
    operation: &'static str,
) -> Result<Transaction<'a, Postgres>, PersistenceError> {
    begin_with_context(
        pool,
        ContextValues {
            mode: "identity_bootstrap",
            organization_id: String::new(),
            user_id: String::new(),
            system_actor: "",
            platform_admin_id: String::new(),
            correlation_id: CorrelationId::generate().to_string(),
            bootstrap_operation: operation,
            eligible_email: "",
        },
    )
    .await
}

pub(crate) async fn begin_provider_effect_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "provider_effect_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    begin_with_context(pool, values).await
}

pub(crate) async fn enter_provider_effect_work(
    tx: &mut Transaction<'_, Postgres>,
    route: linex_application::workflow::outbox::EffectRoute,
) -> Result<(), PersistenceError> {
    let mut values = ContextValues::tenant(route.manager_context());
    values.mode = "provider_effect_work";
    install_context(tx, values).await?;
    scope_provider_effect(tx, route).await
}

pub(crate) async fn begin_provider_effect(
    pool: &PgPool,
    route: linex_application::workflow::outbox::EffectRoute,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    enter_provider_effect_work(&mut tx, route).await?;
    Ok(tx)
}

pub(crate) async fn scope_provider_effect(
    tx: &mut Transaction<'_, Postgres>,
    route: linex_application::workflow::outbox::EffectRoute,
) -> Result<(), PersistenceError> {
    sqlx::query("SELECT pg_catalog.set_config('linex.provider_effect_id',$1,true)")
        .bind(route.id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(())
}

pub(crate) async fn begin_reconciliation_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "provider_reconciliation_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    begin_with_context(pool, values).await
}

pub(crate) async fn enter_reconciliation(
    tx: &mut Transaction<'_, Postgres>,
    route: linex_application::workflow::reconciliation::CheckpointRoute,
) -> Result<(), PersistenceError> {
    let mut values = ContextValues::tenant(route.manager_context());
    values.mode = "provider_reconciliation_work";
    install_context(tx, values).await?;
    sqlx::query("SELECT pg_catalog.set_config('linex.provider_checkpoint_id',$1,true)")
        .bind(route.id.to_string())
        .execute(&mut **tx)
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    Ok(())
}

pub(crate) async fn begin_reconciliation(
    pool: &PgPool,
    route: linex_application::workflow::reconciliation::CheckpointRoute,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut tx = pool
        .begin()
        .await
        .map_err(|_| PersistenceError::new(PersistenceErrorKind::Unavailable))?;
    enter_reconciliation(&mut tx, route).await?;
    Ok(tx)
}

pub(crate) async fn begin_codex_queue_dispatch(
    pool: &PgPool,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    let mut values = ContextValues::identity(IdentityOperation::SessionProtocol);
    values.mode = "codex_queue_dispatch";
    values.bootstrap_operation = "";
    values.system_actor = "manager";
    begin_with_context(pool, values).await
}

pub(crate) async fn begin_codex_queue_tenant(
    pool: &PgPool,
    organization: OrganizationId,
    correlation: CorrelationId,
) -> Result<Transaction<'_, Postgres>, PersistenceError> {
    begin_with_context(
        pool,
        ContextValues {
            mode: "tenant",
            organization_id: organization.to_string(),
            user_id: String::new(),
            system_actor: "manager",
            platform_admin_id: String::new(),
            correlation_id: correlation.to_string(),
            bootstrap_operation: "",
            eligible_email: "",
        },
    )
    .await
}
