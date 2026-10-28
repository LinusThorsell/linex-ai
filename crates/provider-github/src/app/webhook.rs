use super::{FailureKind, MAX_BODY, MAX_ITEMS, Operation, ProviderFailure, external_id, failure};
use linex_application::{
    ProtocolSecret,
    ports::providers::{GitInstallationWebhook, InstallationChange, InstallationEvent},
};
use ring::hmac;
use serde::Deserialize;
use std::collections::BTreeSet;

/// Lifecycle-only verifier. Collaboration ingestion remains M8.1.
pub struct GitHubAppWebhookVerifier {
    app_id: u64,
    secret: ProtocolSecret,
}
impl core::fmt::Debug for GitHubAppWebhookVerifier {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GitHubAppWebhookVerifier(<redacted>)")
    }
}
impl GitHubAppWebhookVerifier {
    /// # Errors
    /// Rejects absent/oversized configuration without disclosing it.
    pub fn new(app_id: u64, secret: ProtocolSecret) -> Result<Self, ProviderFailure> {
        if app_id == 0
            || app_id > i64::MAX.cast_unsigned()
            || secret.expose().is_empty()
            || secret.expose().len() > 4096
        {
            return Err(failure(
                Operation::GitInstallationRead,
                FailureKind::InvalidInput,
            ));
        }
        Ok(Self { app_id, secret })
    }
}

#[derive(Deserialize)]
struct Payload {
    action: String,
    installation: super::dto::Installation,
    #[serde(default)]
    repositories_removed: Vec<super::dto::TokenRepository>,
}
impl GitInstallationWebhook for GitHubAppWebhookVerifier {
    fn verify_delivery(
        &self,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<Option<InstallationEvent>, ProviderFailure> {
        if matches!(event, "installation" | "installation_repositories") {
            return self
                .verify_installation_event(delivery_id, event, signature, body)
                .map(Some);
        }
        if !matches!(
            event,
            "ping"
                | "github_app_authorization"
                | "push"
                | "pull_request"
                | "pull_request_review"
                | "pull_request_review_comment"
                | "issue_comment"
                | "check_run"
                | "check_suite"
                | "status"
                | "workflow_run"
        ) {
            return Err(failure(Operation::GitInstallationRead, FailureKind::Denied));
        }
        self.verify_signature(delivery_id, signature, body)?;
        Ok(None)
    }
    fn verify_installation_event(
        &self,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<InstallationEvent, ProviderFailure> {
        let op = Operation::GitInstallationRead;
        let deny = || failure(op, FailureKind::Denied);
        if body.len() > MAX_BODY
            || !valid_delivery(delivery_id)
            || !matches!(event, "installation" | "installation_repositories")
        {
            return Err(deny());
        }
        self.verify_signature(delivery_id, signature, body)?;
        let payload: Payload = serde_json::from_slice(body).map_err(|_| deny())?;
        if payload.installation.app_id != self.app_id
            || payload.repositories_removed.len() > MAX_ITEMS
        {
            return Err(deny());
        }
        let change = match (event, payload.action.as_str()) {
            ("installation", "deleted") => InstallationChange::Removed,
            ("installation", "suspend") => InstallationChange::Suspended,
            ("installation", "created" | "unsuspend" | "new_permissions_accepted") => {
                InstallationChange::RequiresVerification
            }
            ("installation_repositories", "added" | "removed") => {
                if payload.installation.repository_selection == "selected" {
                    let mut seen = BTreeSet::new();
                    let mut removed = Vec::new();
                    for repo in payload.repositories_removed {
                        if !seen.insert(repo.id) {
                            return Err(deny());
                        }
                        removed.push(external_id(repo.id, op)?);
                    }
                    InstallationChange::RepositoriesRemoved(removed)
                } else {
                    InstallationChange::RepositorySelectionInvalid
                }
            }
            _ => return Err(deny()),
        };
        Ok(InstallationEvent {
            app_id: external_id(i64::try_from(self.app_id).map_err(|_| deny())?, op)?,
            delivery_id: linex_application::ports::providers::ExternalId::new(delivery_id)
                .map_err(|_| deny())?,
            installation_id: external_id(payload.installation.id, op)?,
            account_id: external_id(payload.installation.account.id, op)?,
            change,
        })
    }
}
impl GitHubAppWebhookVerifier {
    fn verify_signature(
        &self,
        delivery_id: &str,
        signature: &str,
        body: &[u8],
    ) -> Result<(), ProviderFailure> {
        let deny = || failure(Operation::GitInstallationRead, FailureKind::Denied);
        if body.len() > MAX_BODY || !valid_delivery(delivery_id) {
            return Err(deny());
        }
        let encoded = signature.strip_prefix("sha256=").ok_or_else(deny)?;
        if encoded.len() != 64 {
            return Err(deny());
        }
        let mut supplied = [0; 32];
        for (pair, output) in encoded
            .as_bytes()
            .as_chunks::<2>()
            .0
            .iter()
            .zip(&mut supplied)
        {
            let nibble = |b| match b {
                b'0'..=b'9' => Some(b - b'0'),
                b'a'..=b'f' => Some(b - b'a' + 10),
                _ => None,
            };
            *output = nibble(pair[0]).ok_or_else(deny)? * 16 + nibble(pair[1]).ok_or_else(deny)?;
        }
        hmac::verify(
            &hmac::Key::new(hmac::HMAC_SHA256, self.secret.expose()),
            body,
            &supplied,
        )
        .map_err(|_| deny())
    }
}
fn valid_delivery(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fmt::Write as _;
    const SECRET: &[u8] = b"synthetic-app-webhook-canary";
    const DELIVERY: &str = "abcdef01-1234-4321-8765-123456789abc";
    fn payload(action: &str) -> Vec<u8> {
        serde_json::to_vec(&serde_json::json!({"action":action,"installation":{"id":123,"app_id":7,"account":{"id":88,"login":"example"},
            "repository_selection":"selected","permissions":{"metadata":"read"},"suspended_at":null},"repositories_removed":[{"id":456}],"future":true})).unwrap()
    }
    fn signature(bytes: &[u8]) -> String {
        let mac = hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, SECRET), bytes);
        let encoded = mac.as_ref().iter().fold(String::new(), |mut out, b| {
            write!(out, "{b:02x}").unwrap();
            out
        });
        format!("sha256={encoded}")
    }
    #[test]
    fn registered_future_events_are_authenticated_and_acknowledged_without_work() {
        let verifier =
            GitHubAppWebhookVerifier::new(7, ProtocolSecret::new(SECRET.to_vec())).unwrap();
        let body = br#"{"future_payload":"synthetic"}"#;
        let sig = signature(body);
        for event in [
            "ping",
            "github_app_authorization",
            "push",
            "pull_request",
            "pull_request_review",
            "pull_request_review_comment",
            "issue_comment",
            "check_run",
            "check_suite",
            "status",
            "workflow_run",
        ] {
            assert_eq!(
                verifier
                    .verify_delivery(DELIVERY, event, &sig, body)
                    .unwrap(),
                None
            );
            assert_eq!(
                verifier
                    .verify_delivery(DELIVERY, event, "sha256=bad", body)
                    .unwrap_err()
                    .kind,
                FailureKind::Denied
            );
            assert!(
                verifier
                    .verify_delivery(DELIVERY, event, &sig, b"changed")
                    .is_err()
            );
        }
        assert!(
            verifier
                .verify_delivery(DELIVERY, "unknown_event", &sig, body)
                .is_err()
        );
        assert!(
            verifier
                .verify_delivery("invalid-delivery", "push", &sig, body)
                .is_err()
        );
    }
    #[test]
    fn lifecycle_signatures_cover_exact_raw_bytes_and_reject_spoofing_before_parsing() {
        let verifier =
            GitHubAppWebhookVerifier::new(7, ProtocolSecret::new(SECRET.to_vec())).unwrap();
        let body = payload("deleted");
        let sig = signature(&body);
        let event = verifier
            .verify_installation_event(DELIVERY, "installation", &sig, &body)
            .unwrap();
        assert_eq!(event.change, InstallationChange::Removed);
        assert_eq!(event.installation_id.as_str(), "123");
        let mut changed = body.clone();
        changed.push(b' ');
        for (delivery, event, sig, body) in [
            (DELIVERY, "installation", sig.as_str(), changed.as_slice()),
            ("wrong", "installation", sig.as_str(), body.as_slice()),
            (DELIVERY, "pull_request", sig.as_str(), body.as_slice()),
            (
                DELIVERY,
                "installation",
                "sha256=bad",
                b"malformed".as_slice(),
            ),
        ] {
            assert_eq!(
                verifier
                    .verify_installation_event(delivery, event, sig, body)
                    .unwrap_err()
                    .kind,
                FailureKind::Denied
            );
        }
        let wrong = GitHubAppWebhookVerifier::new(8, ProtocolSecret::new(SECRET.to_vec())).unwrap();
        assert_eq!(
            wrong
                .verify_installation_event(DELIVERY, "installation", &sig, &body)
                .unwrap_err()
                .kind,
            FailureKind::Denied
        );
        assert!(!format!("{verifier:?} {event:?}").contains(std::str::from_utf8(SECRET).unwrap()));
    }
    #[test]
    fn removals_are_exact_and_positive_events_never_restore_readiness() {
        let verifier =
            GitHubAppWebhookVerifier::new(7, ProtocolSecret::new(SECRET.to_vec())).unwrap();
        for (action, expected) in [
            ("suspend", InstallationChange::Suspended),
            ("unsuspend", InstallationChange::RequiresVerification),
            ("created", InstallationChange::RequiresVerification),
            (
                "new_permissions_accepted",
                InstallationChange::RequiresVerification,
            ),
        ] {
            let body = payload(action);
            assert_eq!(
                verifier
                    .verify_installation_event(DELIVERY, "installation", &signature(&body), &body)
                    .unwrap()
                    .change,
                expected
            );
        }
        for action in ["removed", "added"] {
            let body = payload(action);
            let event = verifier
                .verify_installation_event(
                    DELIVERY,
                    "installation_repositories",
                    &signature(&body),
                    &body,
                )
                .unwrap();
            assert_eq!(
                event.change,
                InstallationChange::RepositoriesRemoved(vec![
                    external_id(456, Operation::GitInstallationRead).unwrap()
                ])
            );
        }
    }
}
