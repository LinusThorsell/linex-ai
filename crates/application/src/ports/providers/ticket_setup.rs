//! Project setup observations. Names locate candidates; external IDs bind mappings.
use super::{EffectReceipt, PageRequest, ProviderPage, ProviderResult, Resource, ResourceScope};
use crate::{BoxFuture, TenantContext};
use linex_domain::ProviderEffectId;

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
pub struct TicketLabelName(String);
impl TicketLabelName {
    /// # Errors
    /// Rejects empty, control-bearing or oversized names without reflecting input.
    pub fn new(value: impl Into<String>) -> Result<Self, super::InvalidProviderValue> {
        let value = value.into();
        let value = value.trim();
        if value.is_empty() || value.len() > 255 || value.chars().any(char::is_control) {
            return Err(super::InvalidProviderValue);
        }
        Ok(Self(value.to_owned()))
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for TicketLabelName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TicketLabelName([REDACTED])")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketLabel {
    pub resource: Resource,
    pub name: TicketLabelName,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketStateGroup {
    Backlog,
    Unstarted,
    Started,
    Completed,
    Canceled,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketState {
    pub resource: Resource,
    pub name: TicketLabelName,
    pub group: TicketStateGroup,
}
#[derive(Clone, Debug)]
pub struct CreateTicketLabel {
    pub scope: ResourceScope,
    pub name: TicketLabelName,
    pub effect_id: ProviderEffectId,
}

/// Complete traversal is the consuming application's responsibility. A creation
/// receipt is advisory until a separate listing observes the label. Providers
/// need not support native idempotency: never retry an uncertain create to learn
/// whether it succeeded. Every request uses current credential admission.
pub trait TicketSetupProvider: Send + Sync {
    fn list_labels<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketLabel>>>;
    fn list_states<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketState>>>;
    fn create_label(
        &self,
        context: TenantContext,
        request: CreateTicketLabel,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>>;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TicketWebhookFormat {
    Legacy,
    V2,
}
/// Authentication/identity metadata only, never ingestion or task authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TicketDeliveryObservation {
    pub delivery_id: super::ExternalId,
    pub event_id: Option<super::ExternalId>,
    pub format: TicketWebhookFormat,
    pub project_id: super::ExternalId,
    pub body_sha256: [u8; 32],
}
pub trait TicketSetupWebhookVerifier: Send + Sync {
    /// # Errors
    /// Verifies exact bytes before parsing; missing project identity cannot
    /// qualify a project. The callback must still return 503 until M4.2 ingestion.
    fn verify_setup_delivery(
        &self,
        secret: &crate::ProtocolSecret,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
        expected_project: &super::ExternalId,
    ) -> Result<TicketDeliveryObservation, super::ProviderFailure>;
}
