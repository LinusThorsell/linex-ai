//! Explicit tenant and platform-administrator contexts.

use std::collections::BTreeSet;

use linex_domain::{
    Actor, CorrelationId, GitHubUserId, MembershipId, OrganizationId, OrganizationRole,
    OrganizationState, UserId,
};

use crate::{AuthenticatedIdentity, TenancyFailure};

/// Current active global user, derived only from authenticated middleware.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AuthenticatedUserContext {
    user_id: UserId,
    correlation_id: CorrelationId,
}

impl AuthenticatedUserContext {
    #[must_use]
    pub const fn from_authenticated_session(
        user_id: UserId,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            user_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn user_id(self) -> UserId {
        self.user_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

/// Authoritative persistence result used only to construct a member context.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MembershipAuthorization {
    pub user_id: UserId,
    pub organization_id: OrganizationId,
    pub membership_id: MembershipId,
    pub role: OrganizationRole,
    pub organization_state: OrganizationState,
}

/// Current organization member authorization result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrganizationMemberContext {
    user_id: UserId,
    organization_id: OrganizationId,
    membership_id: MembershipId,
    role: OrganizationRole,
    correlation_id: CorrelationId,
}

impl OrganizationMemberContext {
    #[must_use]
    pub const fn user_id(self) -> UserId {
        self.user_id
    }
    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.organization_id
    }
    #[must_use]
    pub const fn membership_id(self) -> MembershipId {
        self.membership_id
    }
    #[must_use]
    pub const fn role(self) -> OrganizationRole {
        self.role
    }
    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn tenant_context(self) -> TenantContext {
        TenantContext::new(
            self.organization_id,
            Actor::User(self.user_id),
            self.correlation_id,
        )
    }
}

/// Current Owner authorization result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrganizationOwnerContext(OrganizationMemberContext);

impl OrganizationOwnerContext {
    #[must_use]
    pub const fn member(self) -> OrganizationMemberContext {
        self.0
    }
    #[must_use]
    pub const fn user_id(self) -> UserId {
        self.0.user_id
    }
    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.0.organization_id
    }
    #[must_use]
    pub const fn membership_id(self) -> MembershipId {
        self.0.membership_id
    }
    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.0.correlation_id
    }
}

/// Turns an authoritative self lookup into an active member authorization.
///
/// # Errors
///
/// Returns a non-enumerating failure when the result is not for this user and
/// organization, or when the organization is suspended.
pub fn authorize_organization_member(
    authenticated: AuthenticatedUserContext,
    requested_organization: OrganizationId,
    authorization: MembershipAuthorization,
) -> Result<OrganizationMemberContext, TenancyFailure> {
    if authorization.user_id != authenticated.user_id
        || authorization.organization_id != requested_organization
    {
        return Err(TenancyFailure::NotFound);
    }
    if authorization.organization_state == OrganizationState::Suspended {
        return Err(TenancyFailure::OrganizationSuspended);
    }
    Ok(OrganizationMemberContext {
        user_id: authorization.user_id,
        organization_id: authorization.organization_id,
        membership_id: authorization.membership_id,
        role: authorization.role,
        correlation_id: authenticated.correlation_id,
    })
}

/// Elevates only an authoritative Owner membership.
///
/// # Errors
///
/// Returns [`TenancyFailure::Forbidden`] unless the current membership role is
/// Owner.
pub fn authorize_organization_owner(
    member: OrganizationMemberContext,
) -> Result<OrganizationOwnerContext, TenancyFailure> {
    if member.role != OrganizationRole::Owner {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(OrganizationOwnerContext(member))
}

/// Context for one already-authorized tenant operation.
///
/// Fields and construction are crate-private so transports cannot manufacture an
/// authorization result. Application operations create it only from accepted
/// human authority or trusted Manager scope.
///
/// Tenant operations cannot omit the context:
///
/// ```compile_fail,E0061
/// use linex_application::TenantContext;
///
/// fn tenant_operation(_: TenantContext) {}
/// tenant_operation();
/// ```
///
/// Nor can an optional organization identifier stand in for an authorized context:
///
/// ```compile_fail,E0308
/// use linex_application::TenantContext;
/// use linex_domain::OrganizationId;
///
/// fn tenant_operation(_: TenantContext) {}
/// let optional_organization = Some(OrganizationId::generate());
/// tenant_operation(optional_organization);
/// ```
///
/// Transports also cannot construct the authorization result directly:
///
/// ```compile_fail,E0624
/// use linex_application::TenantContext;
/// use linex_domain::{Actor, CorrelationId, OrganizationId, SystemActor};
///
/// let context = TenantContext::new(
///     OrganizationId::generate(),
///     Actor::System(SystemActor::Manager),
///     CorrelationId::generate(),
/// );
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TenantContext {
    organization_id: OrganizationId,
    actor: Actor,
    correlation_id: CorrelationId,
}

impl TenantContext {
    pub(crate) const fn manager(
        organization_id: OrganizationId,
        correlation_id: CorrelationId,
    ) -> Self {
        Self::new(
            organization_id,
            Actor::System(linex_domain::SystemActor::Manager),
            correlation_id,
        )
    }
    #[allow(
        dead_code,
        reason = "tenant-job operations call this after authorization"
    )]
    pub(crate) const fn new(
        organization_id: OrganizationId,
        actor: Actor,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            organization_id,
            actor,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.organization_id
    }

    #[must_use]
    pub const fn actor(self) -> Actor {
        self.actor
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

/// Explicit scope for a platform-administrator operation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PlatformScope {
    /// A platform-global administrative operation.
    Global,
    /// A cross-tenant operation intentionally scoped to one organization.
    Organization(OrganizationId),
}

/// Context created only after the platform-administrator path authorizes a user.
///
/// It cannot be constructed with a nullable tenant or caller-supplied `is_admin`
/// boolean. M2.3 will connect its private construction to the configured numeric
/// administrator allowlist and audit path.
///
/// A caller-supplied boolean cannot stand in for an authorized platform context:
///
/// ```compile_fail,E0308
/// use linex_application::PlatformAdminContext;
///
/// fn platform_operation(_: PlatformAdminContext) {}
/// platform_operation(true);
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PlatformAdminContext {
    administrator_id: UserId,
    scope: PlatformScope,
    correlation_id: CorrelationId,
}

impl PlatformAdminContext {
    #[allow(
        dead_code,
        reason = "M2.3 will call this only after platform-admin authorization"
    )]
    pub(crate) const fn new(
        administrator_id: UserId,
        scope: PlatformScope,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            administrator_id,
            scope,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn administrator_id(self) -> UserId {
        self.administrator_id
    }

    #[must_use]
    pub const fn scope(self) -> PlatformScope {
        self.scope
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

/// Creates platform authority only after checking the current numeric identity.
///
/// # Errors
///
/// Returns [`TenancyFailure::Forbidden`] when the identity is not for this
/// authenticated user or its numeric GitHub ID is absent from the startup
/// allowlist.
pub fn authorize_platform_administrator(
    authenticated: AuthenticatedUserContext,
    identity: &AuthenticatedIdentity,
    allowlist: &BTreeSet<i64>,
    scope: PlatformScope,
) -> Result<PlatformAdminContext, TenancyFailure> {
    if identity.user_id != authenticated.user_id
        || !allowlist.contains(&identity.github_user_id.get())
    {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(PlatformAdminContext::new(
        authenticated.user_id,
        scope,
        authenticated.correlation_id,
    ))
}

/// Compile-time proof that a numeric external identity is the configured basis.
#[allow(dead_code)]
const fn _numeric_identity_only(_: GitHubUserId) {}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use linex_domain::{
        Actor, CorrelationId, GitHubUserId, OrganizationId, SystemActor, UserId,
        VerifiedEmailStatus,
    };

    use crate::AuthenticatedIdentity;

    use super::{
        AuthenticatedUserContext, PlatformAdminContext, PlatformScope, TenantContext,
        authorize_platform_administrator,
    };

    #[test]
    fn tenant_context_requires_an_organization_actor_and_correlation() {
        let organization_id = OrganizationId::generate();
        let actor = Actor::System(SystemActor::Manager);
        let correlation_id = CorrelationId::generate();
        let context = TenantContext::new(organization_id, actor, correlation_id);

        assert_eq!(context.organization_id(), organization_id);
        assert_eq!(context.actor(), actor);
        assert_eq!(context.correlation_id(), correlation_id);
    }

    #[test]
    fn platform_context_has_explicit_global_or_organization_scope() {
        let administrator_id = UserId::generate();
        let correlation_id = CorrelationId::generate();
        let organization_id = OrganizationId::generate();

        let global =
            PlatformAdminContext::new(administrator_id, PlatformScope::Global, correlation_id);
        let tenant = PlatformAdminContext::new(
            administrator_id,
            PlatformScope::Organization(organization_id),
            correlation_id,
        );

        assert_eq!(global.scope(), PlatformScope::Global);
        assert_eq!(tenant.scope(), PlatformScope::Organization(organization_id));
        assert_eq!(tenant.administrator_id(), administrator_id);
        assert_eq!(tenant.correlation_id(), correlation_id);
    }

    #[test]
    fn platform_authority_uses_only_the_current_numeric_github_id() {
        let user_id = UserId::generate();
        let authenticated = AuthenticatedUserContext::from_authenticated_session(
            user_id,
            CorrelationId::generate(),
        );
        let identity = AuthenticatedIdentity {
            user_id,
            github_user_id: GitHubUserId::new(42).unwrap(),
            login: "not-an-admin-name".to_owned(),
            display_name: Some("Administrator".to_owned()),
            verified_email_status: VerifiedEmailStatus::Available,
        };
        assert!(
            authorize_platform_administrator(
                authenticated,
                &identity,
                &BTreeSet::from([42]),
                PlatformScope::Global,
            )
            .is_ok()
        );
        assert!(
            authorize_platform_administrator(
                authenticated,
                &identity,
                &BTreeSet::from([7]),
                PlatformScope::Global,
            )
            .is_err()
        );
        let mismatched_session = AuthenticatedUserContext::from_authenticated_session(
            UserId::generate(),
            CorrelationId::generate(),
        );
        assert!(
            authorize_platform_administrator(
                mismatched_session,
                &identity,
                &BTreeSet::from([42]),
                PlatformScope::Global,
            )
            .is_err()
        );
    }
}
