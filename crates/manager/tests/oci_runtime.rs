use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use linex_application::{
    BoxFuture, ProtocolSecret,
    codex_credentials::execution::ExecutionCredentialScope,
    connections::{
        CredentialBinding, CredentialEncryption, EncryptedCredential, EncryptionFailure,
    },
    secrets::{
        AdmittedSecret, ExecutionSecretRepository, SecretUse, SecretUseFailure, SecretValue,
        oci::{
            AdmittedOciPull, OciFailure, OciPullRequest, OciRegistryCheck, OciWorkerAuthorization,
            OciWorkerProofs, RegistryCredential, TrustedOciPull, admit_pull,
        },
    },
};
use linex_domain::{
    CorrelationId, DomainEventId, ExecutionId, OrganizationId, ProjectId, SecretGrantId,
    SecretVersionId, TaskId,
    secrets::{RegistryImage, RegistryRepository},
};
use linex_manager::oci::{DockerOciPull, DockerRuntime, RegistryClient};

struct Assignment<'a>(ExecutionCredentialScope, &'a ProtocolSecret);

struct UnusedEncryption;

impl CredentialEncryption for UnusedEncryption {
    fn encrypt(
        &self,
        _: CredentialBinding,
        _: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        Err(EncryptionFailure)
    }

    fn decrypt(
        &self,
        _: CredentialBinding,
        _: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        Err(EncryptionFailure)
    }

    fn key_versions(&self) -> Vec<String> {
        Vec::new()
    }
}

impl OciWorkerAuthorization for Assignment<'_> {
    fn authorize_oci_pull<'a>(
        &'a self,
        proofs: OciWorkerProofs<'a>,
    ) -> BoxFuture<'a, Result<ExecutionCredentialScope, SecretUseFailure>> {
        Box::pin(async move {
            if proofs.generation_identity.expose() != b"current-fixture-generation"
                || proofs.execution_capability.expose() != b"current-fixture-oci-capability"
            {
                return Err(SecretUseFailure::AssignmentUnavailable);
            }
            Ok(self.0)
        })
    }
}

fn material(password: &ProtocolSecret) -> ProtocolSecret {
    let username = ProtocolSecret::new(b"fixture".to_vec());
    let value = SecretValue::registry(&username, password).unwrap();
    ProtocolSecret::new(value.encoded().expose().to_vec())
}

impl ExecutionSecretRepository for Assignment<'_> {
    fn admit_secret_use<'a>(
        &'a self,
        scope: ExecutionCredentialScope,
        requested: SecretUse<'a>,
        _encryption: &'a dyn CredentialEncryption,
    ) -> BoxFuture<'a, Result<Vec<AdmittedSecret>, SecretUseFailure>> {
        Box::pin(async move {
            if scope != self.0 {
                return Err(SecretUseFailure::AssignmentUnavailable);
            }
            let SecretUse::Registry {
                grant: _,
                hostname,
                repository,
            } = requested
            else {
                return Err(SecretUseFailure::SecretUnavailable);
            };
            if hostname != "registry.oci-broker.dev" || !repository.starts_with("team/") {
                return Err(SecretUseFailure::SecretUnavailable);
            }
            Ok(vec![AdmittedSecret {
                version: SecretVersionId::generate(),
                environment_name: None,
                material: material(self.1),
            }])
        })
    }
}

fn assignment(password: &ProtocolSecret) -> Assignment<'_> {
    Assignment(
        ExecutionCredentialScope {
            organization: OrganizationId::generate(),
            project: ProjectId::generate(),
            task: TaskId::generate(),
            execution: ExecutionId::generate(),
            assignment: DomainEventId::generate(),
            fence: 1,
            correlation: CorrelationId::generate(),
        },
        password,
    )
}

async fn admit_fixture_image(image: RegistryImage, password: &ProtocolSecret) -> AdmittedOciPull {
    let assignment = assignment(password);
    let generation = ProtocolSecret::new(b"current-fixture-generation".to_vec());
    let capability = ProtocolSecret::new(b"current-fixture-oci-capability".to_vec());
    admit_pull(
        &assignment,
        OciWorkerProofs {
            generation_identity: &generation,
            execution_capability: &capability,
        },
        &assignment,
        &UnusedEncryption,
        &OciPullRequest {
            image,
            grant: SecretGrantId::generate(),
        },
    )
    .await
    .unwrap()
}

fn fixture_image(repository: &str) -> RegistryImage {
    RegistryImage::parse(&format!("registry.oci-broker.dev/{repository}:fixture")).unwrap()
}

fn assert_no_authorization_descriptor() {
    assert!(!std::fs::read_dir("/proc/self/fd").unwrap().any(|entry| {
        entry
            .ok()
            .and_then(|entry| std::fs::read_link(entry.path()).ok())
            .is_some_and(|path| {
                path.as_os_str()
                    .as_encoded_bytes()
                    .starts_with(b"/dev/shm/.linex-oci-")
            })
    }));
}

#[tokio::test]
async fn oci_admission_requires_both_current_proofs_and_scope() {
    let password = ProtocolSecret::new(b"fixture-value".to_vec());
    let assignment = assignment(&password);
    let encryption = UnusedEncryption;
    let generation = ProtocolSecret::new(b"current-fixture-generation".to_vec());
    let capability = ProtocolSecret::new(b"current-fixture-oci-capability".to_vec());
    let stale = ProtocolSecret::new(b"stale-fixture".to_vec());
    let image = RegistryImage::parse("registry.oci-broker.dev/team/private:fixture").unwrap();
    let request = OciPullRequest {
        image,
        grant: SecretGrantId::generate(),
    };
    for (generation_identity, execution_capability) in [
        (&generation, &stale),
        (&stale, &capability),
        (&stale, &stale),
    ] {
        let result = admit_pull(
            &assignment,
            OciWorkerProofs {
                generation_identity,
                execution_capability,
            },
            &assignment,
            &encryption,
            &request,
        )
        .await;
        assert!(matches!(
            result,
            Err(SecretUseFailure::AssignmentUnavailable)
        ));
    }
    let result = admit_pull(
        &assignment,
        OciWorkerProofs {
            generation_identity: &generation,
            execution_capability: &capability,
        },
        &assignment,
        &encryption,
        &request,
    )
    .await;
    assert!(result.is_ok());
    let denied = OciPullRequest {
        image: fixture_image("team-other/private"),
        ..request
    };
    let result = admit_pull(
        &assignment,
        OciWorkerProofs {
            generation_identity: &generation,
            execution_capability: &capability,
        },
        &assignment,
        &encryption,
        &denied,
    )
    .await;
    assert!(matches!(result, Err(SecretUseFailure::SecretUnavailable)));
}

#[tokio::test]
#[ignore = "requires the isolated TLS registry and disposable rootless runtime"]
async fn production_adapter_loads_registered_image_into_rootless_docker() {
    let password = ProtocolSecret::new(std::fs::read("/root/fixture-password").unwrap());
    let runtime = DockerRuntime::new(
        Path::new("/usr/local/bin/docker"),
        PathBuf::from("/run/user/1000/docker.sock"),
        1000,
        1000,
    )
    .unwrap();
    let adapter = std::sync::Arc::new(DockerOciPull::new(runtime, PathBuf::from("/root")));
    let wrong_cert = RegistryRepository::parse("wrongcert.oci-broker.dev", "team/private").unwrap();
    assert_eq!(
        RegistryClient
            .check(
                &wrong_cert,
                RegistryCredential::decode(material(&password)).unwrap()
            )
            .await,
        Err(OciFailure::Unavailable),
    );
    let cancel = admit_fixture_image(fixture_image("team/cancel"), &password).await;
    let broker = adapter.clone();
    let pull = tokio::spawn(async move { broker.pull(cancel).await });
    tokio::time::timeout(Duration::from_secs(3), async {
        while !Path::new("/root/fixture-cancel-active").exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    pull.abort();
    assert!(pull.await.unwrap_err().is_cancelled());
    assert_no_authorization_descriptor();
    for (repository, expected) in [
        ("team/redirect", Some(OciFailure::PolicyDenied)),
        ("team/wrong-challenge", Some(OciFailure::PolicyDenied)),
        ("team/bad-blob", Some(OciFailure::InvalidImage)),
        ("team/timeout", Some(OciFailure::Timeout)),
        ("team/private", None),
    ] {
        let image = fixture_image(repository);
        let healthy = RegistryClient
            .check(
                image.target(),
                RegistryCredential::decode(material(&password)).unwrap(),
            )
            .await;
        assert_eq!(healthy, Ok(()));
        let admitted = admit_fixture_image(image, &password).await;
        let result = adapter.pull(admitted).await;
        assert_no_authorization_descriptor();
        if let Some(failure) = expected {
            assert_eq!(result, Err(failure));
        } else {
            let identity = result.unwrap();
            assert_ne!(identity.manifest, identity.image_id);
            assert_eq!(
                identity.image_id.as_str(),
                std::fs::read_to_string("/root/fixture-image-id")
                    .unwrap()
                    .trim(),
            );
        }
    }
    // The fixture changed DNS and closed every connection after delivering
    // the manifest. The in-flight pull must connect to its original address.
    // A separate operation must reject the new loopback answer.
    assert_eq!(
        RegistryClient
            .check(
                fixture_image("team/private").target(),
                RegistryCredential::decode(material(&password)).unwrap()
            )
            .await,
        Err(OciFailure::PolicyDenied),
    );
}
