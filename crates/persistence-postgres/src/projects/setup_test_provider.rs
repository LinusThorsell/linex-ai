//! Test-only external provider simulation. Every call traverses production
//! authorization, credential checkout and the shared database request budget.
use super::*;
use linex_application::{
    AuthFailure, ProtocolSecret, SecureRandom, TenantContext,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential, EncryptionFailure,
        limiter::RequestPriority,
    },
    ports::providers::*,
    project_setup::service::TicketSetupFactory,
};
use std::sync::Mutex;

pub(super) const ACTIVE: &str = "20000000-0000-4000-8000-000000000001";
pub(super) const DONE: &str = "20000000-0000-4000-8000-000000000002";
#[derive(Default)]
pub(super) struct ExternalState {
    pub names: Vec<String>,
    pub sends: usize,
    pub deny: bool,
    pub lose: bool,
}
pub(super) struct Factory(pub Arc<Mutex<ExternalState>>);
struct GitProvider {
    access: Arc<dyn GitInstallationAccess>,
}
impl GitSetupFactory for Factory {
    fn create_setup(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitSetupProvider>, ProviderFailure> {
        Ok(Arc::new(GitProvider { access }))
    }
}
impl GitSetupProvider for GitProvider {
    fn inspect_setup<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
        reference: Option<&'a RefName>,
    ) -> BoxFuture<'a, ProviderResult<GitSetupInspection>> {
        Box::pin(async move {
            let target = InstallationRequestTarget::InspectSetupRepository(resource.id.clone());
            // The GitHub adapter's protocol tests cover the individual HTTP requests.
            // This fixture checks the persisted authorization and budget with one request.
            let reservation = self
                .access
                .authorize(context, &resource.scope, &target)
                .await?;
            self.access
                .recheck(context, &resource.scope, &target)
                .await?;
            self.access
                .observe(reservation, RateObservation::default(), false)
                .await?;
            self.access
                .recheck(context, &resource.scope, &target)
                .await?;
            let reference = reference
                .cloned()
                .unwrap_or_else(|| RefName::new("main").unwrap());
            let mut result = observed(GitSetupInspection {
                repository: InstalledRepository {
                    resource: resource.clone(),
                    default_ref: Some(RefName::new("main").unwrap()),
                    display_name: UntrustedText::new("example/setup-repository").unwrap(),
                    archived: false,
                    disabled: false,
                },
                reference,
                commit: CommitId::new("c".repeat(40)).unwrap(),
                permissions: linex_application::git_connections::APP_PERMISSIONS.to_vec(),
                ruleset_signatures_required: false,
            });
            result.metadata.provider = ProviderKind::Git;
            result.metadata.operation = Operation::GitSetupRead;
            Ok(result)
        })
    }
}
struct Provider {
    access: Arc<dyn TicketRequestAccess>,
    external: Arc<Mutex<ExternalState>>,
}
impl TicketSetupFactory for Factory {
    fn create(
        &self,
        access: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketSetupProvider>, ProviderFailure> {
        Ok(Arc::new(Provider {
            access,
            external: self.0.clone(),
        }))
    }
}
pub(super) fn failure(kind: FailureKind, certainty: EffectCertainty) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty,
        metadata: Box::new(metadata()),
    }
}
fn metadata() -> ProviderMetadata {
    ProviderMetadata {
        provider: ProviderKind::Ticket,
        operation: Operation::TicketLabels,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate: RateObservation::default(),
    }
}
fn observed<T>(value: T) -> Observation<T> {
    Observation {
        value,
        metadata: metadata(),
    }
}
impl Provider {
    async fn admitted(
        &self,
        context: TenantContext,
        scope: &ResourceScope,
    ) -> Result<(), ProviderFailure> {
        let permit = self
            .access
            .authorize(context, scope, RequestPriority::Routine)
            .await?;
        assert_eq!(
            permit.credential.expose_text().unwrap(),
            "synthetic-setup-api-key"
        );
        self.access.recheck(context, scope).await?;
        self.access
            .observe(permit.reservation, RateObservation::default(), false)
            .await
    }
}
impl TicketSetupProvider for Provider {
    fn list_labels<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketLabel>>> {
        Box::pin(async move {
            self.admitted(context, scope).await?;
            assert!(page.continuation.is_none());
            let items = self
                .external
                .lock()
                .unwrap()
                .names
                .iter()
                .enumerate()
                .map(|(n, name)| TicketLabel {
                    resource: Resource {
                        scope: scope.clone(),
                        id: ExternalId::new(format!("label-{n}")).unwrap(),
                    },
                    name: TicketLabelName::new(name.clone()).unwrap(),
                })
                .collect();
            self.access.recheck(context, scope).await?;
            Ok(observed(ProviderPage { items, next: None }))
        })
    }
    fn list_states<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        _: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketState>>> {
        Box::pin(async move {
            self.admitted(context, scope).await?;
            let items = [
                (ACTIVE, TicketStateGroup::Started),
                (DONE, TicketStateGroup::Completed),
            ]
            .into_iter()
            .map(|(id, group)| TicketState {
                resource: Resource {
                    scope: scope.clone(),
                    id: ExternalId::new(id).unwrap(),
                },
                name: TicketLabelName::new("Duplicate display name").unwrap(),
                group,
            })
            .collect();
            self.access.recheck(context, scope).await?;
            Ok(observed(ProviderPage { items, next: None }))
        })
    }
    fn create_label(
        &self,
        context: TenantContext,
        request: CreateTicketLabel,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            self.admitted(context, &request.scope).await?;
            let result = {
                let mut state = self.external.lock().unwrap();
                state.sends += 1;
                if state.deny {
                    Err(failure(FailureKind::Denied, EffectCertainty::Rejected))
                } else if state.lose {
                    Err(failure(FailureKind::Transient, EffectCertainty::Unknown))
                } else {
                    state.names.push(request.name.as_str().into());
                    Ok(observed(EffectReceipt {
                        effect_id: request.effect_id,
                        provider_id: ExternalId::new(format!("label-{}", state.names.len() - 1))
                            .unwrap(),
                        deduplication: EffectDeduplication::NotGuaranteed,
                    }))
                }
            };
            self.access.recheck(context, &request.scope).await?;
            result
        })
    }
}

pub(super) struct Encryption;
impl CredentialEncryption for Encryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        Err(EncryptionFailure)
    }
    fn decrypt(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        assert_eq!(envelope.algorithm, "AES-256-GCM");
        assert_eq!(envelope.key_version, "test-key-v1");
        Ok(ProtocolSecret::new(match binding.credential_type {
            linex_application::connections::CredentialType::TicketApiKey => {
                b"synthetic-setup-api-key".to_vec()
            }
            linex_application::connections::CredentialType::TicketWebhookSecret => {
                b"synthetic-setup-webhook-secret".to_vec()
            }
            linex_application::connections::CredentialType::GitAppAuthorizationMaterial
            | linex_application::connections::CredentialType::GitAppDiscoveryMaterial
            | linex_application::connections::CredentialType::CodexApiKey
            | linex_application::connections::CredentialType::CodexChatGpt
            | linex_application::connections::CredentialType::OciRegistrySecret
            | linex_application::connections::CredentialType::AgentEnvironmentSecret
            | linex_application::connections::CredentialType::CodexChatGptRefresh
            | linex_application::connections::CredentialType::CodexDeviceChallenge => {
                return Err(EncryptionFailure);
            }
        }))
    }
    fn key_versions(&self) -> Vec<String> {
        vec!["test-key-v1".into()]
    }
}
pub(super) struct Random;
impl SecureRandom for Random {
    fn bytes(&self, length: usize) -> Result<ProtocolSecret, AuthFailure> {
        Ok(ProtocolSecret::new(vec![7; length]))
    }
}
pub(super) fn envelope(nonce: u8) -> EncryptedCredential {
    EncryptedCredential {
        algorithm: "AES-256-GCM".into(),
        key_version: "test-key-v1".into(),
        nonce: vec![nonce; 12],
        ciphertext: vec![0xEE; 48],
    }
}
pub(super) struct Verifier;
impl TicketSetupWebhookVerifier for Verifier {
    fn verify_setup_delivery(
        &self,
        secret: &ProtocolSecret,
        delivery: &str,
        _: &str,
        signature: &str,
        body: &[u8],
        project: &ExternalId,
    ) -> Result<TicketDeliveryObservation, ProviderFailure> {
        use sha2::{Digest, Sha256};
        assert_eq!(
            secret.expose_text().unwrap(),
            "synthetic-setup-webhook-secret"
        );
        if signature != "test-only-authenticated" {
            return Err(failure(FailureKind::Denied, EffectCertainty::Rejected));
        }
        Ok(TicketDeliveryObservation {
            delivery_id: ExternalId::new(delivery).unwrap(),
            event_id: None,
            format: TicketWebhookFormat::Legacy,
            project_id: project.clone(),
            body_sha256: Sha256::digest(body).into(),
        })
    }
}
