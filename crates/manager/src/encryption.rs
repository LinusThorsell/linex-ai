//! Mounted-key AES-256-GCM envelope implementation shared by recoverable credentials.

use crate::config::EncryptionConfig;
use linex_application::{
    ProtocolSecret,
    connections::{
        CredentialBinding, CredentialEncryption, CredentialType, EncryptedCredential,
        EncryptionFailure,
    },
    key_lifecycle::CredentialRekey,
};
use ring::aead::{self, Aad, LessSafeKey, Nonce, UnboundKey};
use std::{collections::BTreeMap, fmt};
use zeroize::Zeroizing;

const ALGORITHM: &str = "AES-256-GCM";
const MAX_PLAINTEXT: usize = 4096;

const fn plaintext_limit(kind: CredentialType) -> usize {
    match kind {
        CredentialType::OciRegistrySecret | CredentialType::AgentEnvironmentSecret => 65_536,
        _ => MAX_PLAINTEXT,
    }
}

pub struct Keyring {
    active_version: String,
    keys: BTreeMap<String, LessSafeKey>,
}
impl fmt::Debug for Keyring {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Keyring(<redacted>)")
    }
}

impl Keyring {
    /// # Errors
    /// Rejects every key not exactly 32 bytes; no key or file path is reflected.
    pub fn from_config(config: &EncryptionConfig) -> Result<Self, EncryptionFailure> {
        let mut keys = BTreeMap::new();
        let active = config.active_key.expose_secret(make_key)?;
        keys.insert(config.active_version.clone(), active);
        for (version, value) in &config.previous_keys {
            keys.insert(version.clone(), value.expose_secret(make_key)?);
        }
        Ok(Self {
            active_version: config.active_version.clone(),
            keys,
        })
    }

    fn seal(
        &self,
        binding: CredentialBinding,
        plaintext: &ProtocolSecret,
        version: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        if plaintext.expose().is_empty()
            || plaintext.expose().len() > plaintext_limit(binding.credential_type)
        {
            return Err(EncryptionFailure);
        }
        let mut nonce = [0_u8; 12];
        getrandom::fill(&mut nonce).map_err(|_| EncryptionFailure)?;
        let mut bytes = Zeroizing::new(plaintext.expose().to_vec());
        self.keys
            .get(version)
            .ok_or(EncryptionFailure)?
            .seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(binding, version)),
                &mut *bytes,
            )
            .map_err(|_| EncryptionFailure)?;
        Ok(EncryptedCredential {
            algorithm: ALGORITHM.to_owned(),
            key_version: version.to_owned(),
            nonce: nonce.to_vec(),
            ciphertext: bytes.to_vec(),
        })
    }
}

fn make_key(bytes: &[u8]) -> Result<LessSafeKey, EncryptionFailure> {
    UnboundKey::new(&aead::AES_256_GCM, bytes)
        .map(LessSafeKey::new)
        .map_err(|_| EncryptionFailure)
}

fn aad(binding: CredentialBinding, key_version: &str) -> Vec<u8> {
    let mut out = b"linex-credential-envelope-v1\0".to_vec();
    for value in [
        binding.organization_id.to_string(),
        binding.connection_id.to_string(),
        binding.version_id.to_string(),
        binding.credential_type.as_str().to_owned(),
        key_version.to_owned(),
    ] {
        out.extend_from_slice(
            &u64::try_from(value.len())
                .expect("bounded AAD")
                .to_be_bytes(),
        );
        out.extend_from_slice(value.as_bytes());
    }
    out
}

impl CredentialEncryption for Keyring {
    fn encrypt(
        &self,
        binding: CredentialBinding,
        plaintext: &ProtocolSecret,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        self.seal(binding, plaintext, &self.active_version)
    }
    fn decrypt(
        &self,
        binding: CredentialBinding,
        envelope: &EncryptedCredential,
    ) -> Result<ProtocolSecret, EncryptionFailure> {
        if envelope.algorithm != ALGORITHM
            || envelope.ciphertext.len() < 17
            || envelope.ciphertext.len() > plaintext_limit(binding.credential_type) + 16
        {
            return Err(EncryptionFailure);
        }
        let nonce: [u8; 12] = envelope
            .nonce
            .as_slice()
            .try_into()
            .map_err(|_| EncryptionFailure)?;
        let mut bytes = Zeroizing::new(envelope.ciphertext.clone());
        let plaintext = self
            .keys
            .get(&envelope.key_version)
            .ok_or(EncryptionFailure)?
            .open_in_place(
                Nonce::assume_unique_for_key(nonce),
                Aad::from(aad(binding, &envelope.key_version)),
                &mut bytes,
            )
            .map_err(|_| EncryptionFailure)?;
        Ok(ProtocolSecret::new(plaintext.to_vec()))
    }
    fn key_versions(&self) -> Vec<String> {
        self.keys.keys().cloned().collect()
    }
}

impl CredentialRekey for Keyring {
    fn supports(&self, version: &str) -> bool {
        self.keys.contains_key(version)
    }

    fn rekey(
        &self,
        binding: CredentialBinding,
        source: &EncryptedCredential,
        destination: &str,
    ) -> Result<EncryptedCredential, EncryptionFailure> {
        let plaintext = self.decrypt(binding, source)?;
        self.seal(binding, &plaintext, destination)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use linex_application::connections::CredentialType;
    use linex_domain::{CredentialVersionId, OrganizationId, ProviderConnectionId};

    fn fixture() -> (Keyring, CredentialBinding) {
        let mut keys = BTreeMap::new();
        keys.insert("v1".to_owned(), make_key(&[17; 32]).unwrap());
        keys.insert("v2".to_owned(), make_key(&[19; 32]).unwrap());
        (
            Keyring {
                active_version: "v1".to_owned(),
                keys,
            },
            CredentialBinding {
                organization_id: OrganizationId::generate(),
                connection_id: ProviderConnectionId::generate(),
                version_id: CredentialVersionId::generate(),
                credential_type: CredentialType::TicketApiKey,
            },
        )
    }
    #[test]
    fn round_trip_random_nonce_and_redacted_formatting() {
        let (keyring, binding) = fixture();
        let secret = ProtocolSecret::new(b"synthetic-plane-secret-canary".to_vec());
        let a = keyring.encrypt(binding, &secret).unwrap();
        let b = keyring.encrypt(binding, &secret).unwrap();
        assert_ne!(a.nonce, b.nonce);
        assert_ne!(a.ciphertext, secret.expose());
        assert_eq!(
            keyring.decrypt(binding, &a).unwrap().expose(),
            secret.expose()
        );
        assert!(!format!("{keyring:?} {a:?} {secret:?}").contains("canary"));
    }
    #[test]
    fn webhook_envelopes_bind_tenant_project_version_and_credential_type() {
        use linex_application::project_setup::service::webhook_secret_binding;
        use linex_domain::ProjectId;
        let (keyring, _) = fixture();
        let org = OrganizationId::generate();
        let project = ProjectId::generate();
        let version = CredentialVersionId::generate();
        let binding = webhook_secret_binding(org, project, version);
        let secret = ProtocolSecret::new(b"synthetic-project-webhook-canary".to_vec());
        let a = keyring.encrypt(binding, &secret).unwrap();
        let b = keyring.encrypt(binding, &secret).unwrap();
        assert_ne!(a.nonce, b.nonce);
        assert_eq!(
            keyring.decrypt(binding, &a).unwrap().expose(),
            secret.expose()
        );
        for changed in [
            webhook_secret_binding(OrganizationId::generate(), project, version),
            webhook_secret_binding(org, ProjectId::generate(), version),
            webhook_secret_binding(org, project, CredentialVersionId::generate()),
            CredentialBinding {
                credential_type: CredentialType::TicketApiKey,
                ..binding
            },
            CredentialBinding {
                credential_type: CredentialType::GitAppAuthorizationMaterial,
                ..binding
            },
        ] {
            assert!(keyring.decrypt(changed, &a).is_err());
        }
        assert!(!format!("{a:?} {secret:?}").contains("canary"));
    }
    #[test]
    fn tampering_wrong_aad_unknown_key_and_algorithm_fail_closed() {
        let (keyring, binding) = fixture();
        let envelope = keyring
            .encrypt(binding, &ProtocolSecret::new(b"synthetic".to_vec()))
            .unwrap();
        for changed in [
            CredentialBinding {
                organization_id: OrganizationId::generate(),
                ..binding
            },
            CredentialBinding {
                connection_id: ProviderConnectionId::generate(),
                ..binding
            },
            CredentialBinding {
                version_id: CredentialVersionId::generate(),
                ..binding
            },
        ] {
            assert!(keyring.decrypt(changed, &envelope).is_err());
        }
        for index in 0..envelope.ciphertext.len() {
            let mut changed = envelope.clone();
            changed.ciphertext[index] ^= 1;
            assert!(keyring.decrypt(binding, &changed).is_err());
        }
        for version in ["v2", "missing"] {
            let mut changed = envelope.clone();
            changed.key_version = version.to_owned();
            assert!(keyring.decrypt(binding, &changed).is_err());
        }
        let mut changed = envelope.clone();
        changed.nonce[0] ^= 1;
        assert!(keyring.decrypt(binding, &changed).is_err());
        changed.algorithm = "unknown".to_owned();
        assert!(keyring.decrypt(binding, &changed).is_err());
        assert!(make_key(&[0; 31]).is_err());
        assert!(make_key(&[0; 33]).is_err());
    }

    #[test]
    fn credential_type_aad_and_previous_key_configuration_are_enforced() {
        let (mut keyring, binding) = fixture();
        let secret = ProtocolSecret::new(b"synthetic-versioned-key-canary".to_vec());
        let previous = keyring.encrypt(binding, &secret).unwrap();
        let mut changed_aad = aad(binding, "v1");
        let offset = changed_aad
            .windows(b"ticket_api_key".len())
            .position(|v| v == b"ticket_api_key")
            .unwrap();
        changed_aad[offset] ^= 1;
        let mut bytes = Zeroizing::new(previous.ciphertext.clone());
        let nonce: [u8; 12] = previous.nonce.as_slice().try_into().unwrap();
        assert!(
            keyring.keys["v1"]
                .open_in_place(
                    Nonce::assume_unique_for_key(nonce),
                    Aad::from(changed_aad),
                    &mut bytes
                )
                .is_err()
        );
        keyring.active_version = "v2".to_owned();
        let current = keyring.encrypt(binding, &secret).unwrap();
        assert_eq!(current.key_version, "v2");
        assert_eq!(
            keyring.decrypt(binding, &previous).unwrap().expose(),
            secret.expose()
        );
        keyring.keys.remove("v1");
        assert!(keyring.decrypt(binding, &previous).is_err());
        assert_eq!(
            keyring.decrypt(binding, &current).unwrap().expose(),
            secret.expose()
        );
    }

    #[test]
    fn authenticated_rotation_preserves_binding_and_uses_fresh_destination_nonce() {
        let (mut keyring, binding) = fixture();
        let plaintext = ProtocolSecret::new(b"synthetic-rotation-canary".to_vec());
        let source = keyring.encrypt(binding, &plaintext).unwrap();
        let first = keyring.rekey(binding, &source, "v2").unwrap();
        let second = keyring.rekey(binding, &source, "v2").unwrap();
        assert_eq!(first.key_version, "v2");
        assert_ne!(source.nonce, first.nonce);
        assert_ne!(first.nonce, second.nonce);
        let mut tampered = source.clone();
        tampered.ciphertext[0] ^= 1;
        assert!(keyring.rekey(binding, &tampered, "v2").is_err());
        assert!(keyring.rekey(binding, &source, "missing").is_err());
        keyring.keys.remove("v1");
        assert!(keyring.rekey(binding, &source, "v2").is_err());
        assert_eq!(
            keyring.decrypt(binding, &first).unwrap().expose(),
            plaintext.expose()
        );
        assert!(
            keyring
                .decrypt(
                    CredentialBinding {
                        version_id: CredentialVersionId::generate(),
                        ..binding
                    },
                    &second
                )
                .is_err()
        );
    }

    #[test]
    fn legacy_envelope_vector_is_readable() {
        let (ring, _) = fixture();
        let binding = CredentialBinding {
            organization_id: "00000000-0000-7000-8000-000000000101".parse().unwrap(),
            connection_id: "00000000-0000-7000-8000-000000000102".parse().unwrap(),
            version_id: "00000000-0000-7000-8000-000000000103".parse().unwrap(),
            credential_type: CredentialType::TicketApiKey,
        };
        // Independently sealed with AES-GCM using the original envelope AAD.
        let legacy = EncryptedCredential {
            algorithm: "AES-256-GCM".into(),
            key_version: "v1".into(),
            nonce: vec![11; 12],
            ciphertext: vec![
                141, 25, 54, 72, 211, 188, 245, 50, 244, 106, 126, 158, 68, 1, 177, 223, 194, 176,
                69, 251, 218, 37, 230, 182, 192, 152, 129, 90, 29, 185, 222, 83, 157, 203, 98, 253,
                120, 138, 55, 132, 147,
            ],
        };
        let plaintext_matches =
            ring.decrypt(binding, &legacy).unwrap().expose() == b"synthetic legacy envelope";
        assert!(plaintext_matches, "legacy credential failed to open");
    }
}
