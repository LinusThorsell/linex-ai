//! Trusted, stage-specific environment admission. These types are never public DTOs.
use std::collections::BTreeSet;

use linex_domain::{
    SecretVersionId,
    project_settings::{EnvironmentStage, valid_environment_name},
};
use zeroize::Zeroizing;

use crate::{
    BoxFuture, ProtocolSecret, codex_credentials::execution::ExecutionCredentialScope,
    connections::CredentialEncryption,
};

use super::{
    AdmittedSecret, ExecutionSecretRepository, MAX_PLAINTEXT_BYTES, SecretUse, SecretUseFailure,
};

pub const ENVIRONMENT_STAGE_AUDIENCE: &str = "environment_stage";

/// Supervisor transport credentials. Keep both out of agent-controlled inputs.
pub struct EnvironmentWorkerProofs<'a> {
    pub generation_identity: &'a ProtocolSecret,
    pub execution_capability: &'a ProtocolSecret,
}

/// M6.4 must fence both current proofs and their audience through the admission
/// transaction, including expiry/rotation without assignment replacement. There
/// is no production implementation in M5.6. A routing ID alone grants no access.
pub trait EnvironmentStageAdmission: Send + Sync {
    fn admit_stage<'a>(
        &'a self,
        proofs: EnvironmentWorkerProofs<'a>,
        stage: EnvironmentStage,
    ) -> BoxFuture<'a, Result<AdmittedEnvironment, SecretUseFailure>>;
}

/// Successful admissions are scoped to one assignment and one imminent start.
/// The returned bindings contain only that stage's immutable versions.
pub struct AdmittedEnvironment {
    assignment: ExecutionCredentialScope,
    stage: EnvironmentStage,
    bindings: Vec<EnvironmentBinding>,
}

pub struct EnvironmentBinding {
    name: String,
    version: SecretVersionId,
    value: Zeroizing<String>,
}

impl EnvironmentBinding {
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    #[must_use]
    pub const fn version(&self) -> SecretVersionId {
        self.version
    }

    /// Trusted Supervisor use only.
    #[must_use]
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl AdmittedEnvironment {
    #[must_use]
    pub fn into_parts(
        self,
    ) -> (
        ExecutionCredentialScope,
        EnvironmentStage,
        Vec<EnvironmentBinding>,
    ) {
        (self.assignment, self.stage, self.bindings)
    }
}

fn environment_value(material: &ProtocolSecret) -> Result<&str, SecretUseFailure> {
    let encoded = material.expose();
    let [1, value @ ..] = encoded else {
        return Err(SecretUseFailure::SecretUnavailable);
    };
    if encoded.len() > MAX_PLAINTEXT_BYTES || value.contains(&0) {
        return Err(SecretUseFailure::SecretUnavailable);
    }
    std::str::from_utf8(value).map_err(|_| SecretUseFailure::SecretUnavailable)
}

/// Check the whole result before writing the admission audit or delivering a batch.
///
/// # Errors
/// A malformed name or value, duplicate name, or oversized set denies the stage.
pub fn validate_environment_bindings(bindings: &[AdmittedSecret]) -> Result<(), SecretUseFailure> {
    if bindings.len() > 100 {
        return Err(SecretUseFailure::SecretUnavailable);
    }
    let mut names = BTreeSet::new();
    for entry in bindings {
        let name = entry
            .environment_name
            .as_deref()
            .ok_or(SecretUseFailure::SecretUnavailable)?;
        if !valid_environment_name(name) || !names.insert(name) {
            return Err(SecretUseFailure::SecretUnavailable);
        }
        environment_value(&entry.material)?;
    }
    Ok(())
}

/// Manager-side entry point for a verifier that already holds the ADR-0002
/// authorization fence for this call. Production transport must enter through
/// `EnvironmentStageAdmission` after authenticating both worker proofs.
///
/// # Errors
/// Stale assignments or unavailable pins deny the whole stage.
pub async fn admit_authorized_stage(
    repository: &dyn ExecutionSecretRepository,
    encryption: &dyn CredentialEncryption,
    assignment: ExecutionCredentialScope,
    stage: EnvironmentStage,
) -> Result<AdmittedEnvironment, SecretUseFailure> {
    let admitted = repository
        .admit_secret_use(assignment, SecretUse::Environment(stage), encryption)
        .await?;
    validate_environment_bindings(&admitted)?;
    let bindings = admitted
        .into_iter()
        .map(|entry| {
            Ok(EnvironmentBinding {
                name: entry
                    .environment_name
                    .ok_or(SecretUseFailure::SecretUnavailable)?,
                version: entry.version,
                value: Zeroizing::new(environment_value(&entry.material)?.to_owned()),
            })
        })
        .collect::<Result<_, _>>()?;
    Ok(AdmittedEnvironment {
        assignment,
        stage,
        bindings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(name: &str, material: &[u8]) -> AdmittedSecret {
        AdmittedSecret {
            version: SecretVersionId::generate(),
            environment_name: Some(name.into()),
            material: ProtocolSecret::new(material.to_vec()),
        }
    }

    #[test]
    fn environment_admission_rejects_invalid_batches_and_accepts_empty_values() {
        assert!(validate_environment_bindings(&[]).is_ok());
        assert!(validate_environment_bindings(&[binding("_VALUE9", b"\x01")]).is_ok());
        for invalid in [
            vec![binding("9TOKEN", b"\x01a")],
            vec![binding("TOKEN=OTHER", b"\x01a")],
            vec![binding("TOKEN", b"\x01a"), binding("TOKEN", b"\x01b")],
            vec![binding("TOKEN", b"\x01a\0b")],
            vec![binding("TOKEN", b"\x01\xff")],
            vec![binding("TOKEN", b"\x02a")],
            vec![binding("TOKEN", b"")],
        ] {
            assert_eq!(
                validate_environment_bindings(&invalid),
                Err(SecretUseFailure::SecretUnavailable)
            );
        }
    }
}
