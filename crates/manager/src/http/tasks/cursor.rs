use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::hmac;
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};

use crate::config::EncryptionConfig;

const VERSION: u8 = 1;
const MAX_TOKEN_BYTES: usize = 512;
const TAG_BYTES: usize = 32;

pub struct TaskCursorKeys {
    active: hmac::Key,
    previous: Vec<hmac::Key>,
}

impl TaskCursorKeys {
    pub fn from_config(config: &EncryptionConfig) -> Self {
        Self {
            active: config.active_key.expose_secret(derive),
            previous: config
                .previous_keys
                .values()
                .map(|secret| secret.expose_secret(derive))
                .collect(),
        }
    }

    pub(super) fn encode<T: Serialize>(
        &self,
        binding: &impl Serialize,
        position: T,
    ) -> Result<String, ()> {
        let scope = binding_digest(binding)?;
        let mut bytes = serde_json::to_vec(&(VERSION, scope, position)).map_err(|_| ())?;
        let tag = hmac::sign(&self.active, &bytes);
        bytes.extend_from_slice(tag.as_ref());
        let token = URL_SAFE_NO_PAD.encode(bytes);
        if token.len() > MAX_TOKEN_BYTES {
            return Err(());
        }
        Ok(token)
    }

    pub(super) fn decode<T: DeserializeOwned>(
        &self,
        binding: &impl Serialize,
        token: &str,
    ) -> Result<T, ()> {
        if token.len() > MAX_TOKEN_BYTES {
            return Err(());
        }
        let bytes = URL_SAFE_NO_PAD.decode(token).map_err(|_| ())?;
        if bytes.len() <= TAG_BYTES || URL_SAFE_NO_PAD.encode(&bytes) != token {
            return Err(());
        }
        let (payload, tag) = bytes.split_at(bytes.len() - TAG_BYTES);
        if !std::iter::once(&self.active)
            .chain(&self.previous)
            .any(|key| hmac::verify(key, payload, tag).is_ok())
        {
            return Err(());
        }
        let (version, scope, position): (u8, String, T) =
            serde_json::from_slice(payload).map_err(|_| ())?;
        if version != VERSION || scope != binding_digest(binding)? {
            return Err(());
        }
        Ok(position)
    }
}

fn derive(secret: &[u8]) -> hmac::Key {
    let root = hmac::Key::new(hmac::HMAC_SHA256, secret);
    let derived = hmac::sign(&root, b"linex/task-api/cursor-signing/v1");
    hmac::Key::new(hmac::HMAC_SHA256, derived.as_ref())
}

fn binding_digest(binding: &impl Serialize) -> Result<String, ()> {
    let bytes = serde_json::to_vec(binding).map_err(|_| ())?;
    Ok(URL_SAFE_NO_PAD.encode(Sha256::digest(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn staged_replicas_verify_both_signers_and_retirement_invalidates_old_cursors() {
        let old_writer = TaskCursorKeys {
            active: derive(&[1; 32]),
            previous: vec![derive(&[2; 32])],
        };
        let new_writer = TaskCursorKeys {
            active: derive(&[2; 32]),
            previous: vec![derive(&[1; 32])],
        };
        let retired = TaskCursorKeys {
            active: derive(&[2; 32]),
            previous: vec![],
        };
        let scope = ("tasks", "synthetic-organization");
        let old = old_writer.encode(&scope, 1).unwrap();
        let new = new_writer.encode(&scope, 2).unwrap();
        assert_eq!(new_writer.decode::<i32>(&scope, &old), Ok(1));
        assert_eq!(old_writer.decode::<i32>(&scope, &new), Ok(2));
        assert_eq!(retired.decode::<i32>(&scope, &old), Err(()));
        assert_eq!(retired.decode::<i32>(&scope, &new), Ok(2));
    }

    #[test]
    fn cursors_are_bound_to_scope_and_authority_across_replicas() {
        let first = TaskCursorKeys {
            active: derive(&[1; 32]),
            previous: vec![],
        };
        let rotated = TaskCursorKeys {
            active: derive(&[2; 32]),
            previous: vec![derive(&[1; 32])],
        };
        let scope = ("timeline", "organization-a", "task-a", "viewer");
        let token = first.encode(&scope, 123_i64).unwrap();
        assert_eq!(rotated.decode::<i64>(&scope, &token), Ok(123));
        for different in [
            ("task-list", "organization-a", "task-a", "viewer"),
            ("timeline", "organization-b", "task-a", "viewer"),
            ("timeline", "organization-a", "task-b", "viewer"),
            ("timeline", "organization-a", "task-a", "developer"),
        ] {
            assert!(rotated.decode::<i64>(&different, &token).is_err());
        }
        let mut bytes = URL_SAFE_NO_PAD.decode(&token).unwrap();
        bytes[1] = b'2';
        let forged = URL_SAFE_NO_PAD.encode(&bytes);
        assert!(rotated.decode::<i64>(&scope, &forged).is_err());
        let tag = hmac::sign(&first.active, &bytes[..bytes.len() - TAG_BYTES]);
        bytes.truncate(bytes.len() - TAG_BYTES);
        bytes.extend_from_slice(tag.as_ref());
        let wrong_version = URL_SAFE_NO_PAD.encode(&bytes);
        for invalid in ["?", &wrong_version, &"a".repeat(MAX_TOKEN_BYTES + 1)] {
            assert!(rotated.decode::<i64>(&scope, invalid).is_err());
        }
    }

    #[test]
    fn task_list_positions_cannot_be_reused_with_different_filters() {
        use linex_application::workflow::queries::{TaskPageQuery, TaskPageSize};
        use linex_domain::{OrganizationId, ProjectId, workflow::TaskLifecycle};

        let keys = TaskCursorKeys {
            active: derive(&[3; 32]),
            previous: vec![],
        };
        let org = OrganizationId::generate();
        let filters = TaskPageQuery {
            project: Some(ProjectId::generate()),
            lifecycle: Some(TaskLifecycle::Queued),
            author: Some("synthetic-author".into()),
            search: Some("synthetic-query".into()),
            after: None,
            size: TaskPageSize::new(25).unwrap(),
        };
        let binding = super::super::list_binding(&filters, org, "operational");
        let cursor = keys.encode(&binding, 10_i64).unwrap();
        assert_eq!(keys.decode::<i64>(&binding, &cursor), Ok(10));
        for changed in [
            TaskPageQuery {
                project: None,
                ..filters.clone()
            },
            TaskPageQuery {
                lifecycle: Some(TaskLifecycle::Failed),
                ..filters.clone()
            },
            TaskPageQuery {
                author: None,
                ..filters.clone()
            },
            TaskPageQuery {
                search: Some("other-query".into()),
                ..filters.clone()
            },
        ] {
            let binding = super::super::list_binding(&changed, org, "operational");
            assert!(keys.decode::<i64>(&binding, &cursor).is_err());
        }
    }
}
