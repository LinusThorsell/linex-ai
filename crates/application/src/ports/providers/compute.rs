use super::{EffectReceipt, ExternalId, ProviderResult};
use crate::{PlatformAdminContext, PlatformScope, ports::BoxFuture};
use linex_domain::{Actor, CorrelationId, ProviderEffectId, SystemActor};

/// Sealed platform authority. A tenant or execution routing identifier cannot
/// create it. Future trusted Manager job operations create it inside application
/// code; transport callers must present existing global administrator authority.
///
/// ```compile_fail,E0308
/// use linex_application::{TenantContext, ports::providers::ComputeContext};
/// fn provision(_: ComputeContext) {}
/// fn tenant_request(context: TenantContext) { provision(context); }
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ComputeContext {
    actor: Actor,
    correlation_id: CorrelationId,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("platform compute authority required")]
pub struct ComputeAuthorityRequired;
impl ComputeContext {
    /// # Errors
    /// Organization-scoped administration does not grant platform compute access.
    pub fn from_administrator(
        context: PlatformAdminContext,
    ) -> Result<Self, ComputeAuthorityRequired> {
        if context.scope() != PlatformScope::Global {
            return Err(ComputeAuthorityRequired);
        }
        Ok(Self {
            actor: Actor::User(context.administrator_id()),
            correlation_id: context.correlation_id(),
        })
    }
    #[allow(
        dead_code,
        reason = "future trusted application compute jobs construct platform authority"
    )]
    pub(crate) const fn for_manager(correlation_id: CorrelationId) -> Self {
        Self {
            actor: Actor::System(SystemActor::Manager),
            correlation_id,
        }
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

/// Platform resource binding, never an execution credential or tenant authority.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MachineSelection {
    pub account: ExternalId,
    pub machine_type: ExternalId,
    pub location: ExternalId,
    pub image: ExternalId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MachineAvailability {
    pub selection: MachineSelection,
    pub available: bool,
    pub cpu_count: u16,
    pub memory_mib: u32,
}

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ComputeResource {
    pub account: ExternalId,
    pub server_id: ExternalId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MachineState {
    Creating,
    Running,
    Deleting,
    Deleted,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MachineObservation {
    pub resource: ComputeResource,
    pub state: MachineState,
    pub action: EffectReceipt,
}

/// Create does not wait for readiness. Provider action identity survives every
/// observation; reconciliation and persisted lifecycle remain later packages.
pub trait ComputeProvider: Send + Sync {
    /// Independently resolves a provider action whose response body was lost.
    fn observe_action<'a>(
        &'a self,
        context: ComputeContext,
        account: &'a ExternalId,
        action_id: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>>;
    fn availability<'a>(
        &'a self,
        context: ComputeContext,
        selection: &'a MachineSelection,
    ) -> BoxFuture<'a, ProviderResult<MachineAvailability>>;
    fn create<'a>(
        &'a self,
        context: ComputeContext,
        selection: &'a MachineSelection,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>>;
    fn observe<'a>(
        &'a self,
        context: ComputeContext,
        resource: &'a ComputeResource,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>>;
    fn delete<'a>(
        &'a self,
        context: ComputeContext,
        resource: &'a ComputeResource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>>;
}
