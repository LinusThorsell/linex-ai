//! Authorization contracts for future object and SSE resource consumers.

use core::marker::PhantomData;

use linex_domain::{ProjectId, UserId};

use crate::{
    AdminProjectAuthorityFacts, AuthenticatedUserContext, AuthorizationGrant, BoxFuture,
    PlatformAdminContext, ProjectAuthorityFacts, ProjectAuthorityFactsFactory, ProjectCapability,
    TenancyFailure, ViewProjectOperationalStatus, ViewProjectSourceContent,
};

/// Persistence resolver that derives a resource's project from authoritative
/// state. The caller supplies no organization or project identifier.
pub trait ResourceAuthorizationRepository<R>: Send + Sync {
    fn resource_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        resource_id: R,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>>;

    fn recheck_resource_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        resource_id: R,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>>;
}

/// Explicit scoped-administrator counterpart. Global platform context is
/// rejected by the application evaluator.
pub trait PlatformResourceAuthorizationRepository<R>: Send + Sync {
    fn resource_authority_as_admin<'a>(
        &'a self,
        admin: PlatformAdminContext,
        resource_id: R,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>>;

    fn recheck_resource_authority_as_admin<'a>(
        &'a self,
        admin: PlatformAdminContext,
        resource_id: R,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>>;
}

/// Accepted authorization for an opaque persisted resource and exact
/// capability. Construction remains inside application operations.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ResourceAuthorization<R: Copy, C: ProjectCapability> {
    resource_id: R,
    grant: AuthorizationGrant<C>,
}

impl<R: Copy, C: ProjectCapability> ResourceAuthorization<R, C> {
    #[must_use]
    pub const fn resource_id(self) -> R {
        self.resource_id
    }

    #[must_use]
    pub const fn project_id(self) -> ProjectId {
        match self.grant.scope().project_id() {
            Some(id) => id,
            None => unreachable!(),
        }
    }

    #[must_use]
    pub const fn actor_user_id(self) -> UserId {
        self.grant.actor_user_id()
    }
}

/// Accepted subscription authorization. An event delivery loop must replace
/// this with a freshly rechecked value after an authority revision changes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SubscriptionAuthorization<R: Copy, C: ProjectCapability> {
    resource: ResourceAuthorization<R, C>,
    marker: PhantomData<C>,
}

impl<R: Copy, C: ProjectCapability> SubscriptionAuthorization<R, C> {
    #[must_use]
    pub const fn resource_id(self) -> R {
        self.resource.resource_id()
    }

    #[must_use]
    pub const fn project_id(self) -> ProjectId {
        self.resource.project_id()
    }

    #[must_use]
    pub const fn actor_user_id(self) -> UserId {
        self.resource.actor_user_id()
    }
}

/// Authorizes one operational object from current persistence facts.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when the resource is hidden, current
/// Viewer authority is absent, or persistence cannot verify it.
pub async fn authorize_operational_object<R: Copy>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    authenticated: AuthenticatedUserContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, ViewProjectOperationalStatus>, TenancyFailure> {
    authorize_resource(repository, authenticated, resource_id).await
}

/// Authorizes one source-bearing object from current persistence facts.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when the resource is hidden, current
/// Developer authority is absent, or persistence cannot verify it.
pub async fn authorize_source_object<R: Copy>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    authenticated: AuthenticatedUserContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, ViewProjectSourceContent>, TenancyFailure> {
    authorize_resource(repository, authenticated, resource_id).await
}

/// Authorizes operational object access for an exact scoped administrator.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure for global/wrong scope, hidden
/// resources, suspended authority, or persistence failure.
pub async fn authorize_operational_object_as_admin<R: Copy>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    admin: PlatformAdminContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, ViewProjectOperationalStatus>, TenancyFailure> {
    authorize_resource_as_admin(repository, admin, resource_id).await
}

/// Authorizes source object access for an exact scoped administrator.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure for global/wrong scope, hidden
/// resources, suspended authority, or persistence failure.
pub async fn authorize_source_object_as_admin<R: Copy>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    admin: PlatformAdminContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, ViewProjectSourceContent>, TenancyFailure> {
    authorize_resource_as_admin(repository, admin, resource_id).await
}

/// Accepts initial operational subscription authority.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when current Viewer authority cannot
/// be established from the opaque resource.
pub async fn authorize_operational_subscription<R: Copy>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    authenticated: AuthenticatedUserContext,
    resource_id: R,
) -> Result<SubscriptionAuthorization<R, ViewProjectOperationalStatus>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: authorize_resource(repository, authenticated, resource_id).await?,
        marker: PhantomData,
    })
}

/// Accepts initial source subscription authority.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure when current Developer authority
/// cannot be established from the opaque resource.
pub async fn authorize_source_subscription<R: Copy>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    authenticated: AuthenticatedUserContext,
    resource_id: R,
) -> Result<SubscriptionAuthorization<R, ViewProjectSourceContent>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: authorize_resource(repository, authenticated, resource_id).await?,
        marker: PhantomData,
    })
}

/// Accepts initial operational subscription authority for a scoped admin.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure unless current exact-organization
/// administrator authority is established.
pub async fn authorize_operational_subscription_as_admin<R: Copy>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    admin: PlatformAdminContext,
    resource_id: R,
) -> Result<SubscriptionAuthorization<R, ViewProjectOperationalStatus>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: authorize_resource_as_admin(repository, admin, resource_id).await?,
        marker: PhantomData,
    })
}

/// Accepts initial source subscription authority for a scoped admin.
///
/// # Errors
///
/// Returns a fail-closed tenancy failure unless current exact-organization
/// administrator authority is established.
pub async fn authorize_source_subscription_as_admin<R: Copy>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    admin: PlatformAdminContext,
    resource_id: R,
) -> Result<SubscriptionAuthorization<R, ViewProjectSourceContent>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: authorize_resource_as_admin(repository, admin, resource_id).await?,
        marker: PhantomData,
    })
}

async fn authorize_resource<R: Copy, C: ProjectCapability>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    authenticated: AuthenticatedUserContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, C>, TenancyFailure> {
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .resource_authority(authenticated, resource_id, &factory)
        .await?;
    let grant =
        crate::authorization::evaluate_loaded_project::<C>(facts, authenticated.correlation_id())?;
    Ok(ResourceAuthorization { resource_id, grant })
}

async fn authorize_resource_as_admin<R: Copy, C: ProjectCapability>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    admin: PlatformAdminContext,
    resource_id: R,
) -> Result<ResourceAuthorization<R, C>, TenancyFailure> {
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .resource_authority_as_admin(admin, resource_id, &factory)
        .await?;
    let grant = crate::authorization::evaluate_project_as_admin::<C>(admin, facts)?;
    Ok(ResourceAuthorization { resource_id, grant })
}

/// Rechecks an accepted resource against fresh authoritative persistence.
///
/// # Errors
///
/// Returns `Forbidden` when accepted authority disappeared or changed scope,
/// and otherwise propagates a fail-closed persistence failure.
pub async fn recheck_resource<R: Copy, C: ProjectCapability>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    accepted: ResourceAuthorization<R, C>,
) -> Result<ResourceAuthorization<R, C>, TenancyFailure> {
    let authenticated = AuthenticatedUserContext::from_authenticated_session(
        accepted.grant.actor_user_id(),
        accepted.grant.correlation_id(),
    );
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .recheck_resource_authority(authenticated, accepted.resource_id, &factory)
        .await
        .map_err(crate::authorization::delayed_authorization_failure)?;
    let grant = crate::authorization::recheck_loaded_project_grant(accepted.grant, facts)?;
    Ok(ResourceAuthorization {
        resource_id: accepted.resource_id,
        grant,
    })
}

/// Rechecks an accepted subscription before further delivery.
///
/// # Errors
///
/// Returns `Forbidden` when accepted authority disappeared or changed scope,
/// and otherwise propagates a fail-closed persistence failure.
pub async fn recheck_subscription<R: Copy, C: ProjectCapability>(
    repository: &(impl ResourceAuthorizationRepository<R> + ?Sized),
    accepted: SubscriptionAuthorization<R, C>,
) -> Result<SubscriptionAuthorization<R, C>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: recheck_resource(repository, accepted.resource).await?,
        marker: PhantomData,
    })
}

/// Rechecks accepted administrator resource authority using a fresh context.
///
/// # Errors
///
/// Returns `Forbidden` for a changed actor/scope, vanished resource, or
/// revoked administrator authority, and otherwise fails closed.
pub async fn recheck_resource_as_admin<R: Copy, C: ProjectCapability>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    accepted: ResourceAuthorization<R, C>,
    admin: PlatformAdminContext,
) -> Result<ResourceAuthorization<R, C>, TenancyFailure> {
    if accepted.grant.platform_context().is_none()
        || accepted.grant.actor_user_id() != admin.administrator_id()
        || accepted
            .grant
            .platform_context()
            .map(PlatformAdminContext::scope)
            != Some(admin.scope())
    {
        return Err(TenancyFailure::Forbidden);
    }
    let factory = ProjectAuthorityFactsFactory::new();
    let facts = repository
        .recheck_resource_authority_as_admin(admin, accepted.resource_id, &factory)
        .await
        .map_err(crate::authorization::delayed_authorization_failure)?;
    let grant = crate::authorization::evaluate_project_as_admin::<C>(admin, facts)
        .map_err(crate::authorization::delayed_authorization_failure)?;
    if grant.scope() != accepted.grant.scope() {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(ResourceAuthorization {
        resource_id: accepted.resource_id,
        grant,
    })
}

/// Rechecks accepted administrator subscription authority before delivery.
///
/// # Errors
///
/// Returns `Forbidden` for a changed actor/scope, vanished resource, or
/// revoked administrator authority, and otherwise fails closed.
pub async fn recheck_subscription_as_admin<R: Copy, C: ProjectCapability>(
    repository: &(impl PlatformResourceAuthorizationRepository<R> + ?Sized),
    accepted: SubscriptionAuthorization<R, C>,
    admin: PlatformAdminContext,
) -> Result<SubscriptionAuthorization<R, C>, TenancyFailure> {
    Ok(SubscriptionAuthorization {
        resource: recheck_resource_as_admin(repository, accepted.resource, admin).await?,
        marker: PhantomData,
    })
}

/// A Viewer object proof cannot authorize source data.
///
/// ```compile_fail,E0308
/// use linex_application::{ResourceAuthorization, ViewProjectOperationalStatus,
///     ViewProjectSourceContent};
/// use linex_domain::TaskId;
/// fn source(_: ResourceAuthorization<TaskId, ViewProjectSourceContent>) {}
/// fn wrong(value: ResourceAuthorization<TaskId, ViewProjectOperationalStatus>) { source(value); }
/// ```
const _: () = ();

/// Callers cannot supply an organization or project alongside an opaque
/// resource identifier; the repository must derive both.
///
/// ```compile_fail,E0061
/// use linex_application::{AuthenticatedUserContext, ResourceAuthorizationRepository,
///     authorize_operational_object};
/// use linex_domain::{CorrelationId, OrganizationId, UserId};
/// async fn forged(
///     repository: &dyn ResourceAuthorizationRepository<u64>,
/// ) {
///     let authenticated = AuthenticatedUserContext::from_authenticated_session(
///         UserId::generate(),
///         CorrelationId::generate(),
///     );
///     authorize_operational_object(
///         repository,
///         authenticated,
///         OrganizationId::generate(),
///         41,
///     ).await;
/// }
/// ```
const _: () = ();

#[cfg(test)]
mod tests {
    use std::{
        future::Future,
        pin::pin,
        sync::Mutex,
        task::{Context, Poll, Waker},
    };

    use linex_domain::{
        CorrelationId, GitHubUserId, MembershipId, OrganizationId, OrganizationRole,
        OrganizationState, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision, UserId,
        UserState, UtcTimestamp, VerifiedEmailStatus,
    };

    use crate::{AuthenticatedIdentity, PlatformScope, authorize_platform_administrator};

    use super::*;

    const RESOURCE_ID: u64 = 41;

    #[derive(Clone, Copy)]
    struct CurrentAuthority {
        organization_id: OrganizationId,
        project_id: ProjectId,
        organization_state: OrganizationState,
        user_state: UserState,
        project_role: Option<ProjectRole>,
        available: bool,
    }

    struct FakeResourceRepository {
        actor_user_id: UserId,
        membership_id: MembershipId,
        assignment_id: ProjectRoleAssignmentId,
        current: Mutex<CurrentAuthority>,
    }

    impl FakeResourceRepository {
        fn new(actor_user_id: UserId, project_role: Option<ProjectRole>) -> Self {
            Self {
                actor_user_id,
                membership_id: MembershipId::generate(),
                assignment_id: ProjectRoleAssignmentId::generate(),
                current: Mutex::new(CurrentAuthority {
                    organization_id: OrganizationId::generate(),
                    project_id: ProjectId::generate(),
                    organization_state: OrganizationState::Active,
                    user_state: UserState::Active,
                    project_role,
                    available: true,
                }),
            }
        }

        fn ordinary_facts(
            &self,
            authenticated: AuthenticatedUserContext,
            resource_id: u64,
            factory: &ProjectAuthorityFactsFactory,
        ) -> Result<ProjectAuthorityFacts, TenancyFailure> {
            let current = *self.current.lock().unwrap();
            if resource_id != RESOURCE_ID
                || authenticated.user_id() != self.actor_user_id
                || !current.available
            {
                return Err(TenancyFailure::NotFound);
            }
            Ok(factory.project(
                self.actor_user_id,
                current.user_state,
                Revision::new(1).unwrap(),
                current.organization_id,
                current.organization_state,
                Revision::new(1).unwrap(),
                self.membership_id,
                OrganizationRole::Member,
                Revision::new(1).unwrap(),
                current.project_id,
                current
                    .project_role
                    .map(|role| (self.assignment_id, role, Revision::new(1).unwrap())),
                UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap(),
            ))
        }

        fn admin_facts(
            &self,
            admin: PlatformAdminContext,
            resource_id: u64,
            factory: &ProjectAuthorityFactsFactory,
        ) -> Result<AdminProjectAuthorityFacts, TenancyFailure> {
            let current = *self.current.lock().unwrap();
            if resource_id != RESOURCE_ID || !current.available {
                return Err(TenancyFailure::NotFound);
            }
            Ok(factory.administrator(
                admin.administrator_id(),
                current.user_state,
                Revision::new(1).unwrap(),
                current.organization_id,
                current.organization_state,
                Revision::new(1).unwrap(),
                current.project_id,
                UtcTimestamp::from_unix_timestamp_micros(1_700_000_000_000_000).unwrap(),
            ))
        }
    }

    impl ResourceAuthorizationRepository<u64> for FakeResourceRepository {
        fn resource_authority<'a>(
            &'a self,
            authenticated: AuthenticatedUserContext,
            resource_id: u64,
            factory: &'a ProjectAuthorityFactsFactory,
        ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
            let result = self.ordinary_facts(authenticated, resource_id, factory);
            Box::pin(async move { result })
        }

        fn recheck_resource_authority<'a>(
            &'a self,
            authenticated: AuthenticatedUserContext,
            resource_id: u64,
            factory: &'a ProjectAuthorityFactsFactory,
        ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>> {
            self.resource_authority(authenticated, resource_id, factory)
        }
    }

    impl PlatformResourceAuthorizationRepository<u64> for FakeResourceRepository {
        fn resource_authority_as_admin<'a>(
            &'a self,
            admin: PlatformAdminContext,
            resource_id: u64,
            factory: &'a ProjectAuthorityFactsFactory,
        ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
            let result = self.admin_facts(admin, resource_id, factory);
            Box::pin(async move { result })
        }

        fn recheck_resource_authority_as_admin<'a>(
            &'a self,
            admin: PlatformAdminContext,
            resource_id: u64,
            factory: &'a ProjectAuthorityFactsFactory,
        ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>> {
            self.resource_authority_as_admin(admin, resource_id, factory)
        }
    }

    fn ready<F: Future>(future: F) -> F::Output {
        let waker = Waker::noop();
        let mut context = Context::from_waker(waker);
        let mut future = pin!(future);
        match future.as_mut().poll(&mut context) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("test repository futures must be immediately ready"),
        }
    }

    fn authenticated(user_id: UserId) -> AuthenticatedUserContext {
        AuthenticatedUserContext::from_authenticated_session(user_id, CorrelationId::generate())
    }

    #[test]
    fn opaque_object_and_subscription_checks_enforce_projection_tiers_and_revocation() {
        let user_id = UserId::generate();
        let repository = FakeResourceRepository::new(user_id, Some(ProjectRole::Viewer));
        let authenticated = authenticated(user_id);

        let operational = ready(authorize_operational_object(
            &repository,
            authenticated,
            RESOURCE_ID,
        ))
        .unwrap();
        assert_eq!(operational.resource_id(), RESOURCE_ID);
        assert_eq!(
            operational.project_id(),
            repository.current.lock().unwrap().project_id
        );
        assert_eq!(
            ready(authorize_source_object(
                &repository,
                authenticated,
                RESOURCE_ID
            )),
            Err(TenancyFailure::Forbidden)
        );
        assert_eq!(
            ready(authorize_operational_object(
                &repository,
                authenticated,
                RESOURCE_ID + 1
            )),
            Err(TenancyFailure::NotFound)
        );

        let subscription = ready(authorize_operational_subscription(
            &repository,
            authenticated,
            RESOURCE_ID,
        ))
        .unwrap();
        assert_eq!(subscription.resource_id(), RESOURCE_ID);
        repository.current.lock().unwrap().project_role = None;
        assert_eq!(
            ready(recheck_subscription(&repository, subscription)),
            Err(TenancyFailure::Forbidden)
        );

        repository.current.lock().unwrap().project_role = Some(ProjectRole::Developer);
        let source = ready(authorize_source_subscription(
            &repository,
            authenticated,
            RESOURCE_ID,
        ))
        .unwrap();
        repository.current.lock().unwrap().user_state = UserState::Suspended;
        assert_eq!(
            ready(recheck_subscription(&repository, source)),
            Err(TenancyFailure::Forbidden)
        );
    }

    #[test]
    fn resource_administration_is_explicitly_scoped_and_freshly_rechecked() {
        let administrator_id = UserId::generate();
        let repository = FakeResourceRepository::new(administrator_id, None);
        let organization_id = repository.current.lock().unwrap().organization_id;
        let authenticated = authenticated(administrator_id);
        let identity = AuthenticatedIdentity {
            user_id: administrator_id,
            github_user_id: GitHubUserId::new(42).unwrap(),
            login: "platform-administrator".to_owned(),
            display_name: None,
            verified_email_status: VerifiedEmailStatus::Available,
        };
        let allowlist = [42_i64].into_iter().collect();
        let scoped = authorize_platform_administrator(
            authenticated,
            &identity,
            &allowlist,
            PlatformScope::Organization(organization_id),
        )
        .unwrap();
        let global = authorize_platform_administrator(
            authenticated,
            &identity,
            &allowlist,
            PlatformScope::Global,
        )
        .unwrap();
        let wrong_scope = authorize_platform_administrator(
            authenticated,
            &identity,
            &allowlist,
            PlatformScope::Organization(OrganizationId::generate()),
        )
        .unwrap();

        let accepted = ready(authorize_source_subscription_as_admin(
            &repository,
            scoped,
            RESOURCE_ID,
        ))
        .unwrap();
        assert_eq!(
            ready(authorize_source_object_as_admin(
                &repository,
                global,
                RESOURCE_ID
            )),
            Err(TenancyFailure::Forbidden)
        );
        assert_eq!(
            ready(authorize_source_object_as_admin(
                &repository,
                wrong_scope,
                RESOURCE_ID
            )),
            Err(TenancyFailure::Forbidden)
        );

        repository.current.lock().unwrap().available = false;
        assert_eq!(
            ready(recheck_subscription_as_admin(&repository, accepted, scoped)),
            Err(TenancyFailure::Forbidden)
        );
    }
}
