//! Non-persisted tenant-job scoping contract for future durable work.

use crate::{AuthorizationGrant, Capability};
use linex_domain::{CorrelationId, OrganizationId};

/// Non-forgeable scope carried by every tenant job.
///
/// ```compile_fail,E0451
/// use linex_application::TenantJobScope;
/// use linex_domain::{CorrelationId, OrganizationId};
/// let _ = TenantJobScope {
///     organization_id: OrganizationId::generate(),
///     correlation_id: CorrelationId::generate(),
/// };
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TenantJobScope {
    organization_id: OrganizationId,
    correlation_id: CorrelationId,
}

impl TenantJobScope {
    const fn from_authorization<C: Capability>(grant: AuthorizationGrant<C>) -> Self {
        Self {
            organization_id: grant.scope().organization_id(),
            correlation_id: grant.correlation_id(),
        }
    }

    #[allow(
        dead_code,
        reason = "future trusted application operations use this before M4.4"
    )]
    pub(crate) const fn for_manager(
        organization_id: OrganizationId,
        correlation_id: CorrelationId,
    ) -> Self {
        Self {
            organization_id,
            correlation_id,
        }
    }

    #[must_use]
    pub const fn organization_id(self) -> OrganizationId {
        self.organization_id
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }
}

/// In-memory semantic envelope. M4.4 owns its durable representation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TenantJob<P> {
    scope: TenantJobScope,
    payload: P,
}

impl<P> TenantJob<P> {
    #[must_use]
    pub const fn from_authorization<C: Capability>(
        grant: AuthorizationGrant<C>,
        payload: P,
    ) -> Self {
        Self {
            scope: TenantJobScope::from_authorization(grant),
            payload,
        }
    }

    #[allow(
        dead_code,
        reason = "future trusted Manager operations use this before M4.4"
    )]
    pub(crate) const fn for_manager(
        organization_id: OrganizationId,
        correlation_id: CorrelationId,
        payload: P,
    ) -> Self {
        Self {
            scope: TenantJobScope::for_manager(organization_id, correlation_id),
            payload,
        }
    }

    #[must_use]
    pub const fn scope(&self) -> TenantJobScope {
        self.scope
    }

    #[must_use]
    pub const fn payload(&self) -> &P {
        &self.payload
    }
}

/// Tenant jobs cannot be constructed from an optional organization ID.
///
/// ```compile_fail,E0061
/// use linex_application::TenantJob;
/// let _ = TenantJob::from_authorization("payload");
/// ```
const _: () = ();

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manager_job_scope_always_carries_a_concrete_organization() {
        let organization_id = OrganizationId::generate();
        let correlation_id = CorrelationId::generate();
        let job = TenantJob::for_manager(organization_id, correlation_id, "payload");

        assert_eq!(job.scope().organization_id(), organization_id);
        assert_eq!(job.scope().correlation_id(), correlation_id);
        assert_eq!(job.payload(), &"payload");
    }
}
