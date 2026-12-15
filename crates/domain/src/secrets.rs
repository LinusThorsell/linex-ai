//! Secret kinds and project scope validation. No plaintext enters domain metadata.
use crate::{
    SecretGrantId, SecretId, SecretVersionId, UtcTimestamp,
    project_settings::{EnvironmentStage, SecretReference},
};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKind {
    OciRegistry,
    AgentEnvironment,
}
impl SecretKind {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OciRegistry => "oci_registry",
            Self::AgentEnvironment => "agent_environment",
        }
    }

    #[must_use]
    pub fn from_storage(kind: &str) -> Option<Self> {
        match kind {
            "oci_registry" => Some(Self::OciRegistry),
            "agent_environment" => Some(Self::AgentEnvironment),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum GrantScope {
    OciRegistry {
        hostname: String,
        namespace_prefix: String,
    },
    AgentEnvironment {
        #[serde(default)]
        stages: Vec<EnvironmentStage>,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidSecretScope;

impl GrantScope {
    /// Normalize an Owner-approved project scope.
    ///
    /// # Errors
    ///
    /// Rejects wildcard hosts, non-public host syntax and malformed namespace paths.
    pub fn normalize(mut self) -> Result<Self, InvalidSecretScope> {
        match &mut self {
            Self::OciRegistry {
                hostname,
                namespace_prefix,
            } => {
                hostname.make_ascii_lowercase();
                if !public_hostname(hostname) || !repository_path(namespace_prefix) {
                    return Err(InvalidSecretScope);
                }
            }
            Self::AgentEnvironment { stages } => {
                stages.sort_unstable();
                stages.dedup();
            }
        }
        Ok(self)
    }

    #[must_use]
    pub const fn kind(&self) -> SecretKind {
        match self {
            Self::OciRegistry { .. } => SecretKind::OciRegistry,
            Self::AgentEnvironment { .. } => SecretKind::AgentEnvironment,
        }
    }

    #[must_use]
    pub fn permits_reference(&self, reference: &SecretReference) -> bool {
        match self {
            Self::OciRegistry { .. } => {
                reference.environment_name.is_none() && reference.stages.is_empty()
            }
            Self::AgentEnvironment { stages } => {
                reference.environment_name.is_some()
                    && reference.stages.iter().all(|stage| stages.contains(stage))
            }
        }
    }

    #[must_use]
    pub fn permits_repository(&self, host: &str, repository: &str) -> bool {
        let Self::OciRegistry {
            hostname,
            namespace_prefix,
        } = self
        else {
            return false;
        };
        host.eq_ignore_ascii_case(hostname)
            && repository_path(repository)
            && (repository == namespace_prefix
                || repository
                    .strip_prefix(namespace_prefix)
                    .is_some_and(|suffix| suffix.starts_with('/')))
    }
}

fn public_hostname(name: &str) -> bool {
    let Some((_, suffix)) = name.rsplit_once('.') else {
        return false;
    };
    name.len() <= 253
        && (suffix.bytes().all(|byte| byte.is_ascii_lowercase()) || suffix.starts_with("xn--"))
        && !matches!(
            suffix,
            "local"
                | "localhost"
                | "localdomain"
                | "internal"
                | "home"
                | "lan"
                | "test"
                | "invalid"
                | "example"
                | "onion"
                | "arpa"
        )
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        })
}

fn repository_path(path: &str) -> bool {
    !path.is_empty() && path.len() <= 255 && path.split('/').all(repository_component)
}

fn repository_component(component: &str) -> bool {
    fn alphanumeric(byte: u8) -> bool {
        byte.is_ascii_lowercase() || byte.is_ascii_digit()
    }
    let bytes = component.as_bytes();
    if !bytes.first().copied().is_some_and(alphanumeric)
        || !bytes.last().copied().is_some_and(alphanumeric)
    {
        return false;
    }
    let mut groups = bytes.chunk_by(|a, b| (alphanumeric(*a) && alphanumeric(*b)) || a == b);
    groups.all(|group| {
        alphanumeric(group[0])
            || match group[0] {
                b'.' => group.len() == 1,
                b'_' => group.len() <= 2,
                b'-' => true,
                _ => false,
            }
    }) && !bytes
        .windows(2)
        .any(|pair| !alphanumeric(pair[0]) && !alphanumeric(pair[1]) && pair[0] != pair[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn registry(hostname: &str, namespace_prefix: &str) -> GrantScope {
        GrantScope::OciRegistry {
            hostname: hostname.into(),
            namespace_prefix: namespace_prefix.into(),
        }
    }

    #[test]
    fn exact_registry_hostname_and_namespace_component_boundary() {
        let scope = registry("Registry.Acme.com", "team/release")
            .normalize()
            .unwrap();
        for (host, repository, allowed) in [
            ("registry.acme.com", "team/release", true),
            ("registry.acme.com", "team/release/product", true),
            ("registry.acme.com", "team/release-other/product", false),
            ("registry.acme.com.attacker.com", "team/release", false),
            ("registry.acme.com", "team/release/../other", false),
            ("registry.acme.com", "team/release/product:latest", false),
        ] {
            assert_eq!(scope.permits_repository(host, repository), allowed);
        }
        for host in [
            "*.acme.com",
            "localhost",
            "127.0.0.1",
            "::1",
            "metadata.google.internal",
            "registry.acme.com.",
            "registry.acme.com:5000",
            "a@registry.acme.com",
            "registry.acme.com/path",
        ] {
            assert!(registry(host, "team").normalize().is_err(), "{host}");
        }
        for prefix in [
            "",
            "/",
            "team/*",
            "team/../other",
            "team//other",
            "team/%2e",
            "team/UPPER",
            "team/.bad",
            "ab._cd",
        ] {
            assert!(
                registry("registry.acme.com", prefix).normalize().is_err(),
                "{prefix}"
            );
        }
    }

    #[test]
    fn environment_grants_default_to_no_stages_and_allow_only_the_selected_stages() {
        let empty: GrantScope = serde_json::from_str(r#"{"kind":"agent_environment"}"#).unwrap();
        let mut reference = SecretReference {
            grant_id: crate::SecretGrantId::generate(),
            version_id: crate::SecretVersionId::generate(),
            environment_name: Some("PROJECT_TOKEN".into()),
            stages: vec![],
        };
        assert!(empty.permits_reference(&reference));
        reference.stages.push(EnvironmentStage::Bootstrap);
        assert!(!empty.permits_reference(&reference));
        let grant = GrantScope::AgentEnvironment {
            stages: vec![EnvironmentStage::Bootstrap],
        };
        assert!(grant.permits_reference(&reference));
        reference.stages.push(EnvironmentStage::Codex);
        assert!(!grant.permits_reference(&reference));
        reference.environment_name = None;
        assert!(!grant.permits_reference(&reference));
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct SecretMetadata {
    pub id: SecretId,
    pub kind: SecretKind,
    pub display_name: String,
    pub revision: i64,
    pub current_version_id: Option<SecretVersionId>,
    pub created_at: UtcTimestamp,
    pub removed_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct VersionMetadata {
    pub id: SecretVersionId,
    pub number: i64,
    pub created_at: UtcTimestamp,
    pub revoked_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GrantMetadata {
    pub id: SecretGrantId,
    pub secret: SecretMetadata,
    pub scope: GrantScope,
    pub created_at: UtcTimestamp,
    pub revoked_at: Option<UtcTimestamp>,
}

/// Exact registry repository used by both explicit checks and brokered pulls.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryRepository {
    hostname: String,
    repository: String,
}

impl RegistryRepository {
    /// # Errors
    /// Requires a canonical lowercase hostname and repository path.
    pub fn parse(hostname: &str, repository: &str) -> Result<Self, InvalidSecretScope> {
        if !public_hostname(hostname) || !repository_path(repository) {
            return Err(InvalidSecretScope);
        }
        Ok(Self {
            hostname: hostname.into(),
            repository: repository.into(),
        })
    }

    #[must_use]
    pub fn hostname(&self) -> &str {
        &self.hostname
    }

    #[must_use]
    pub fn repository(&self) -> &str {
        &self.repository
    }
}

/// A fully qualified reference with an explicit tag or SHA-256 digest.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RegistryImage {
    target: RegistryRepository,
    selector: String,
    by_digest: bool,
}

impl RegistryImage {
    /// # Errors
    /// Rejects implicit defaults, alternate origins and invalid selectors.
    pub fn parse(reference: &str) -> Result<Self, InvalidSecretScope> {
        let (host, remaining) = reference.split_once('/').ok_or(InvalidSecretScope)?;
        let (repository, selector, by_digest) =
            if let Some((repo, digest)) = remaining.split_once('@') {
                Sha256Digest::parse(digest)?;
                (repo, digest, true)
            } else {
                let (repo, tag) = remaining.rsplit_once(':').ok_or(InvalidSecretScope)?;
                if tag.len() > 128
                    || !tag
                        .as_bytes()
                        .first()
                        .is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                    || !tag.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-')
                    })
                {
                    return Err(InvalidSecretScope);
                }
                (repo, tag, false)
            };
        Ok(Self {
            target: RegistryRepository::parse(host, repository)?,
            selector: selector.into(),
            by_digest,
        })
    }

    #[must_use]
    pub const fn target(&self) -> &RegistryRepository {
        &self.target
    }

    #[must_use]
    pub fn selector(&self) -> &str {
        &self.selector
    }

    #[must_use]
    pub const fn by_digest(&self) -> bool {
        self.by_digest
    }
}

/// Lowercase SHA-256 identity from locally verified image content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sha256Digest(String);

impl Sha256Digest {
    /// # Errors
    /// Rejects alternate algorithms and noncanonical hexadecimal.
    pub fn parse(value: &str) -> Result<Self, InvalidSecretScope> {
        let hex = value.strip_prefix("sha256:").ok_or(InvalidSecretScope)?;
        if hex.len() != 64
            || !hex
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(InvalidSecretScope);
        }
        Ok(Self(value.into()))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod image_tests {
    use super::*;

    #[test]
    fn image_requires_one_canonical_explicit_reference() {
        let digest = "a".repeat(64);
        for admitted in [
            "registry.acme.com/team/private:release_1".into(),
            format!("registry.acme.com/team/private@sha256:{digest}"),
        ] {
            let image = RegistryImage::parse(&admitted).unwrap();
            assert_eq!(image.target().hostname(), "registry.acme.com");
            assert_eq!(image.target().repository(), "team/private");
        }
        for denied in [
            "registry.acme.com/team/private",
            "registry.acme.com/team/../private:latest",
            "registry.acme.com/team//private:latest",
            "registry.acme.com/team/private:tag/other",
            "registry.acme.com/team/private:-invalid",
            "registry.acme.com/team/private:latest@sha256:0123",
            "registry.acme.com:443/team/private:latest",
            "Registry.Acme.Com/team/private:latest",
            "https://registry.acme.com/team/private:latest",
            "registry.acme.com/team/private:tag?malformed",
            "registry.acme.com/team/private:tag#malformed",
            "localhost/team/private:latest",
            "redis:latest",
        ] {
            assert!(RegistryImage::parse(denied).is_err(), "{denied}");
        }
    }
}
