//! Setup authentication only. No event acknowledgement, raw storage or ingestion.
use linex_application::{
    ProtocolSecret,
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, Operation, ProviderFailure, ProviderKind,
        ProviderMetadata, RateObservation, TicketDeliveryObservation, TicketSetupWebhookVerifier,
        TicketWebhookFormat,
    },
};
use ring::{digest, hmac};
use serde::Deserialize;

pub struct PlaneSetupWebhookVerifier;
#[derive(Deserialize)]
struct Envelope {
    version: Option<String>,
    event: String,
    action: Option<String>,
    delivery_id: Option<String>,
    event_id: Option<String>,
    data: Data,
}
#[derive(Deserialize)]
struct Data {
    project: Option<String>,
    project_id: Option<String>,
}
fn deny() -> ProviderFailure {
    ProviderFailure {
        kind: FailureKind::Denied,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation: Operation::TicketWebhookVerify,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate: RateObservation::default(),
        }),
    }
}
fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(n, b)| {
            if [8, 13, 18, 23].contains(&n) {
                b == b'-'
            } else {
                b.is_ascii_digit() || (b'a'..=b'f').contains(&b)
            }
        })
}
impl TicketSetupWebhookVerifier for PlaneSetupWebhookVerifier {
    fn verify_setup_delivery(
        &self,
        secret: &ProtocolSecret,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
        expected_project: &ExternalId,
    ) -> Result<TicketDeliveryObservation, ProviderFailure> {
        if body.len() > 1_048_576
            || secret.expose().is_empty()
            || secret.expose().len() > 4096
            || !uuid(delivery_id)
            || signature.len() != 64
        {
            return Err(deny());
        }
        let mut tag = [0_u8; 32];
        for (part, output) in signature.as_bytes().as_chunks::<2>().0.iter().zip(&mut tag) {
            let hex = |b: u8| match b {
                b'0'..=b'9' => Ok(b - b'0'),
                b'a'..=b'f' => Ok(b - b'a' + 10),
                _ => Err(deny()),
            };
            *output = (hex(part[0])? << 4) | hex(part[1])?;
        }
        hmac::verify(
            &hmac::Key::new(hmac::HMAC_SHA256, secret.expose()),
            body,
            &tag,
        )
        .map_err(|_| deny())?;
        // No deserialization or payload identity lookup occurs before HMAC.
        let envelope: Envelope = serde_json::from_slice(body).map_err(|_| deny())?;
        if envelope.event != event {
            return Err(deny());
        }
        let (format, event_id, project) = match envelope.version.as_deref() {
            Some("v2")
                if matches!(
                    event,
                    "workitem.created"
                        | "workitem.updated"
                        | "workitem.archived"
                        | "workitem.deleted"
                        | "workitem.comment.created"
                        | "workitem.comment.updated"
                        | "workitem.comment.deleted"
                ) =>
            {
                if envelope.delivery_id.as_deref() != Some(delivery_id) {
                    return Err(deny());
                }
                let event_id = envelope
                    .event_id
                    .filter(|value| uuid(value))
                    .ok_or_else(deny)?;
                (
                    TicketWebhookFormat::V2,
                    Some(ExternalId::new(event_id).map_err(|_| deny())?),
                    envelope.data.project_id,
                )
            }
            None | Some("v1")
                if matches!(event, "issue" | "issue_comment")
                    && matches!(
                        envelope.action.as_deref(),
                        Some("created" | "updated" | "deleted")
                    ) =>
            {
                (TicketWebhookFormat::Legacy, None, envelope.data.project)
            }
            _ => return Err(deny()),
        };
        let project = project
            .filter(|value| uuid(value) && value == expected_project.as_str())
            .ok_or_else(deny)?;
        let hash = digest::digest(&digest::SHA256, body);
        let mut body_sha256 = [0_u8; 32];
        body_sha256.copy_from_slice(hash.as_ref());
        Ok(TicketDeliveryObservation {
            delivery_id: ExternalId::new(delivery_id).map_err(|_| deny())?,
            event_id,
            format,
            project_id: ExternalId::new(project).map_err(|_| deny())?,
            body_sha256,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const DELIVERY: &str = "10000000-0000-4000-8000-000000000001";
    const PROJECT: &str = "20000000-0000-4000-8000-000000000001";
    fn signature(secret: &ProtocolSecret, body: &[u8]) -> String {
        use std::fmt::Write as _;
        let mut hex = String::new();
        for byte in hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, secret.expose()), body).as_ref() {
            write!(&mut hex, "{byte:02x}").unwrap();
        }
        hex
    }
    fn body(v2: bool) -> Vec<u8> {
        if v2 {
            serde_json::to_vec(&serde_json::json!({"version":"v2","event":"workitem.updated","delivery_id":DELIVERY,"event_id":DELIVERY,"data":{"project_id":PROJECT},"additive":true})).unwrap()
        } else {
            serde_json::to_vec(&serde_json::json!({"event":"issue","action":"updated","data":{"project":PROJECT},"additive":true})).unwrap()
        }
    }
    #[test]
    fn legacy_and_v2_require_exact_raw_signature_and_project_identity() {
        let secret = ProtocolSecret::new(b"synthetic-plane-webhook-secret".to_vec());
        let project = ExternalId::new(PROJECT).unwrap();
        for v2 in [false, true] {
            let body = body(v2);
            let event = if v2 { "workitem.updated" } else { "issue" };
            let signature = signature(&secret, &body);
            let result = PlaneSetupWebhookVerifier
                .verify_setup_delivery(&secret, DELIVERY, event, &signature, &body, &project)
                .unwrap();
            assert_eq!(result.project_id, project);
            assert_eq!(result.event_id.is_some(), v2);
            let mut changed = body.clone();
            changed.push(b' ');
            assert!(
                PlaneSetupWebhookVerifier
                    .verify_setup_delivery(&secret, DELIVERY, event, &signature, &changed, &project)
                    .is_err()
            );
            assert!(
                PlaneSetupWebhookVerifier
                    .verify_setup_delivery(
                        &secret,
                        DELIVERY,
                        "issue_comment",
                        &signature,
                        &body,
                        &project
                    )
                    .is_err()
            );
            assert!(
                PlaneSetupWebhookVerifier
                    .verify_setup_delivery(
                        &secret,
                        DELIVERY,
                        event,
                        &signature,
                        &body,
                        &ExternalId::new(DELIVERY).unwrap()
                    )
                    .is_err()
            );
            assert!(
                PlaneSetupWebhookVerifier
                    .verify_setup_delivery(
                        &ProtocolSecret::new(b"replacement-secret".to_vec()),
                        DELIVERY,
                        event,
                        &signature,
                        &body,
                        &project
                    )
                    .is_err()
            );
        }
    }
    #[test]
    fn malformed_signed_payloads_and_unbound_delivery_metadata_fail_generically() {
        let secret = ProtocolSecret::new(b"synthetic-secret".to_vec());
        let project = ExternalId::new(PROJECT).unwrap();
        for body in [b"not JSON".to_vec(),b"{}".to_vec(),serde_json::to_vec(&serde_json::json!({"event":"issue","action":"deleted","data":{"id":PROJECT}})).unwrap(),serde_json::to_vec(&serde_json::json!({"version":"v2","event":"workitem.updated","delivery_id":PROJECT,"event_id":DELIVERY,"data":{"project_id":PROJECT}})).unwrap()] {
            let event=if body.windows(2).any(|w|w==b"v2") {"workitem.updated"} else {"issue"};
            assert_eq!(PlaneSetupWebhookVerifier.verify_setup_delivery(&secret,DELIVERY,event,&signature(&secret,&body),&body,&project).unwrap_err().kind,FailureKind::Denied);
        }
        let body = body(false);
        for invalid in ["", "sha256=0000", &"0".repeat(64), &"g".repeat(64)] {
            assert!(
                PlaneSetupWebhookVerifier
                    .verify_setup_delivery(&secret, DELIVERY, "issue", invalid, &body, &project)
                    .is_err()
            );
        }
        assert!(
            PlaneSetupWebhookVerifier
                .verify_setup_delivery(
                    &secret,
                    "../path",
                    "issue",
                    &signature(&secret, &body),
                    &body,
                    &project
                )
                .is_err()
        );
    }
}
