//! Explicit tenant and platform-administrator contexts.

use linex_domain::{Actor, CorrelationId, OrganizationId, UserId};

/// Context for one already-authorized tenant operation.
///
/// Fields and construction are crate-private so transports cannot manufacture an
/// authorization result. M2.4 will create this value after its authorization check.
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
    #[allow(dead_code, reason = "M2.4 will call this only after authorization")]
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

#[cfg(test)]
mod tests {
    use linex_domain::{Actor, CorrelationId, OrganizationId, SystemActor, UserId};

    use super::{PlatformAdminContext, PlatformScope, TenantContext};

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
}
