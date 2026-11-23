use std::sync::Arc;

use crate::{
    BoxFuture, SecureRandom, TenancyFailure, TenantContext,
    connections::CredentialEncryption,
    ports::providers::{
        ObjectBytes, ObjectKey, ObjectStore, PutObject, ResourceScope, TicketWebhookDelivery,
        TicketWebhookVerifier,
    },
    project_setup::{
        service::webhook_secret_binding,
        webhook::{ProjectWebhookIngressRepository, WebhookProbe, WebhookVerificationSnapshot},
    },
};
use linex_domain::{Actor, CorrelationId, DomainEventId, ProviderEffectId, SystemActor};

/// Constructed only after successful verification of the exact admitted bytes.
pub struct VerifiedPlaneDelivery {
    snapshot: WebhookVerificationSnapshot,
    event: TicketWebhookDelivery,
    correlation: CorrelationId,
}

impl VerifiedPlaneDelivery {
    #[must_use]
    pub fn snapshot(&self) -> &WebhookVerificationSnapshot {
        &self.snapshot
    }

    #[must_use]
    pub fn event(&self) -> &TicketWebhookDelivery {
        &self.event
    }

    #[must_use]
    pub const fn correlation(&self) -> CorrelationId {
        self.correlation
    }
}

#[derive(Clone, Copy, Debug)]
pub enum DeliveryReservation {
    Accepted,
    StoreRaw {
        delivery: DomainEventId,
        key: ObjectKey,
    },
}

pub trait PlaneDeliveryRepository: Send + Sync {
    /// Insert or match the shared identity, project reference and upload intent
    /// in one transaction. An existing accepted delivery needs no object write.
    fn reserve_delivery<'a>(
        &'a self,
        verified: &'a VerifiedPlaneDelivery,
        key: ObjectKey,
    ) -> BoxFuture<'a, Result<DeliveryReservation, TenancyFailure>>;

    /// Recheck all pinned generations before making the delivery processable.
    fn accept_delivery<'a>(
        &'a self,
        verified: &'a VerifiedPlaneDelivery,
        delivery: DomainEventId,
        key: ObjectKey,
    ) -> BoxFuture<'a, Result<(), TenancyFailure>>;
}

pub struct PlaneIngestionService {
    pub routing: Arc<dyn ProjectWebhookIngressRepository>,
    pub repository: Arc<dyn PlaneDeliveryRepository>,
    pub encryption: Arc<dyn CredentialEncryption>,
    pub verifier: Arc<dyn TicketWebhookVerifier>,
    pub objects: Arc<dyn ObjectStore>,
    pub random: Arc<dyn SecureRandom>,
}

impl PlaneIngestionService {
    /// # Errors
    /// Unknown routing and invalid authentication fail closed. A storage failure
    /// leaves a retryable reservation and never yields acknowledgement.
    pub async fn ingest(
        &self,
        locator_hash: [u8; 32],
        correlation: CorrelationId,
        probe: WebhookProbe<'_>,
    ) -> Result<(), TenancyFailure> {
        let snapshot = self
            .routing
            .lookup(locator_hash)
            .await?
            .ok_or(TenancyFailure::Forbidden)?;
        let binding = webhook_secret_binding(
            snapshot.organization_id,
            snapshot.project_id,
            snapshot.secret_version,
        );
        let secret = self
            .encryption
            .decrypt(binding, &snapshot.encrypted)
            .map_err(|_| TenancyFailure::Unavailable)?;
        let event = self
            .verifier
            .verify_webhook_delivery(
                &secret,
                probe.delivery_id,
                probe.event,
                probe.signature,
                probe.body,
                &snapshot.plane_project_id,
            )
            .map_err(|_| TenancyFailure::Forbidden)?;
        drop(secret);

        let verified = VerifiedPlaneDelivery {
            snapshot,
            event,
            correlation,
        };
        let random = self
            .random
            .bytes(32)
            .map_err(|_| TenancyFailure::Unavailable)?;
        let key = ObjectKey(
            random
                .expose()
                .try_into()
                .map_err(|_| TenancyFailure::Internal)?,
        );
        let reservation = self.repository.reserve_delivery(&verified, key).await?;
        let DeliveryReservation::StoreRaw { delivery, key } = reservation else {
            return Ok(());
        };
        let context = TenantContext::new(
            verified.snapshot.organization_id,
            Actor::System(SystemActor::Manager),
            correlation,
        );
        let effect_id = ProviderEffectId::from_uuid(delivery.as_uuid())
            .map_err(|_| TenancyFailure::Internal)?;
        let scope = ResourceScope {
            organization_id: context.organization_id(),
            connection_id: verified.snapshot.plane_connection_id,
            namespace: verified.snapshot.plane_project_id.clone(),
        };
        let bytes =
            ObjectBytes::new(probe.body.to_vec()).map_err(|_| TenancyFailure::InvalidInput)?;
        let receipt = self
            .objects
            .put(
                context,
                PutObject {
                    scope,
                    key,
                    effect_id,
                    bytes,
                },
            )
            .await
            .map_err(|_| TenancyFailure::Unavailable)?;
        if receipt.value.metadata.sha256 != verified.event.body_sha256
            || receipt.value.metadata.size != probe.body.len() as u64
        {
            return Err(TenancyFailure::Unavailable);
        }
        self.repository
            .accept_delivery(&verified, delivery, key)
            .await
    }
}
