use super::{
    EffectReceipt, ObservationIdentity, PageRequest, ProviderPage, ProviderResult, Resource,
    ResourceScope, UntrustedText,
};
use crate::{TenantContext, ports::BoxFuture};
use linex_domain::ProviderEffectId;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WorkItemState {
    Open,
    Completed,
    Canceled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkItem {
    pub resource: Resource,
    pub title: UntrustedText,
    pub list_metadata: crate::workflow::queries::TicketListMetadata,
    pub description: Option<UntrustedText>,
    pub state: WorkItemState,
    pub assignees: Vec<super::ExternalId>,
    pub labels: Vec<super::ExternalId>,
    pub observation: ObservationIdentity,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommentRequest {
    pub resource: Resource,
    pub effect_id: ProviderEffectId,
    pub body: UntrustedText,
}

/// Work-item discovery/read plus an origin-marked comment. Missing is an error,
/// including a missing namespace on list; denial never becomes an empty page.
pub trait TicketProvider: Send + Sync {
    fn list_work_items<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>>;
    fn read_work_item<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>>;
    fn post_comment(
        &self,
        context: TenantContext,
        request: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>>;
    fn observe_comment<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>>;
}

/// Explicit namespace selection; it never promises account-wide enumeration.
pub trait TicketDiscoveryProvider: Send + Sync {
    fn list_projects<'a>(
        &'a self,
        context: TenantContext,
        workspace: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<crate::connections::DiscoveredProject>>>;
}

/// Adapter-neutral credential admission. A routing scope cannot create a permit.
pub struct TicketRequestPermit {
    pub credential: crate::ProtocolSecret,
    pub reservation: crate::connections::limiter::Reservation,
    /// Persisted operation/version/revision binding, not a process-local key.
    pub continuation_binding: Vec<u8>,
}
pub trait TicketRequestAccess: Send + Sync {
    fn recheck<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
    ) -> BoxFuture<'a, Result<(), super::ProviderFailure>>;
    fn authorize<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        priority: crate::connections::limiter::RequestPriority,
    ) -> BoxFuture<'a, Result<TicketRequestPermit, super::ProviderFailure>>;
    fn observe(
        &self,
        reservation: crate::connections::limiter::Reservation,
        rate: super::RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), super::ProviderFailure>>;
}
