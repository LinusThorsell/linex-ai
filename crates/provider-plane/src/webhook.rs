//! Exact-byte Plane webhook authentication and provider-neutral normalization.
use linex_application::{
    ProtocolSecret,
    ports::providers::{
        EffectCertainty, ExternalId, FailureKind, Operation, ProviderFailure, ProviderKind,
        ProviderMetadata, RateObservation, TicketCommentDelivery, TicketDeliveryObservation,
        TicketEventKind, TicketSetupWebhookVerifier, TicketWebhookDelivery, TicketWebhookFormat,
        TicketWebhookVerifier, UntrustedText,
    },
};
use ring::{digest, hmac};
use serde::Deserialize;

pub struct PlaneSetupWebhookVerifier;
#[derive(Deserialize)]
struct Envelope<D> {
    version: Option<String>,
    event: String,
    action: Option<String>,
    delivery_id: Option<String>,
    event_id: Option<String>,
    entity_id: Option<String>,
    entity_type: Option<String>,
    data: Option<D>,
    previous_attributes: Option<D>,
}
#[derive(Deserialize)]
struct SetupData {
    project: Option<String>,
    project_id: Option<String>,
}
#[derive(Default, Deserialize)]
struct Data {
    project: Option<String>,
    project_id: Option<String>,
    id: Option<String>,
    issue: Option<String>,
    issue_id: Option<String>,
    work_item_id: Option<String>,
    actor: Option<String>,
    actor_id: Option<String>,
    comment_stripped: Option<String>,
    comment_html: Option<String>,
    comment: Option<CommentData>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum CommentData {
    Nested(Box<Data>),
    Text(String),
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
struct SignedEnvelope<D> {
    envelope: Envelope<D>,
    delivery_id: ExternalId,
    event_id: Option<ExternalId>,
    format: TicketWebhookFormat,
    kind: TicketEventKind,
    body_sha256: [u8; 32],
}

fn verified_envelope<D: serde::de::DeserializeOwned>(
    secret: &ProtocolSecret,
    delivery_id: &str,
    event: &str,
    signature: &str,
    body: &[u8],
) -> Result<SignedEnvelope<D>, ProviderFailure> {
    use TicketEventKind::{
        CommentCreated, CommentDeleted, CommentUpdated, ItemArchived, ItemCreated, ItemDeleted,
        ItemUpdated,
    };
    if body.len() > 1_048_576
        || secret.expose().is_empty()
        || secret.expose().len() > 4096
        || event.len() > 32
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
    let envelope: Envelope<D> = serde_json::from_slice(body).map_err(|_| deny())?;
    if envelope.event != event {
        return Err(deny());
    }
    let (format, event_id, kind) = match envelope.version.as_deref() {
        Some("v2") if envelope.delivery_id.as_deref() == Some(delivery_id) => {
            let kind = match event {
                "workitem.created" => ItemCreated,
                "workitem.updated" => ItemUpdated,
                "workitem.archived" => ItemArchived,
                "workitem.deleted" => ItemDeleted,
                "workitem.comment.created" => CommentCreated,
                "workitem.comment.updated" => CommentUpdated,
                "workitem.comment.deleted" => CommentDeleted,
                _ => return Err(deny()),
            };
            let event_id = envelope
                .event_id
                .as_deref()
                .filter(|id| uuid(id))
                .ok_or_else(deny)?;
            (
                TicketWebhookFormat::V2,
                Some(ExternalId::new(event_id).map_err(|_| deny())?),
                kind,
            )
        }
        None | Some("v1") => {
            let kind = match (event, envelope.action.as_deref()) {
                ("issue", Some("created")) => ItemCreated,
                ("issue", Some("updated")) => ItemUpdated,
                ("issue", Some("deleted")) => ItemDeleted,
                ("issue_comment", Some("created")) => CommentCreated,
                ("issue_comment", Some("updated")) => CommentUpdated,
                ("issue_comment", Some("deleted")) => CommentDeleted,
                _ => return Err(deny()),
            };
            (TicketWebhookFormat::Legacy, None, kind)
        }
        _ => return Err(deny()),
    };
    let hash = digest::digest(&digest::SHA256, body);
    let mut body_sha256 = [0_u8; 32];
    body_sha256.copy_from_slice(hash.as_ref());
    Ok(SignedEnvelope {
        envelope,
        delivery_id: ExternalId::new(delivery_id).map_err(|_| deny())?,
        event_id,
        format,
        kind,
        body_sha256,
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
        let signed = verified_envelope::<SetupData>(secret, delivery_id, event, signature, body)?;
        let data = signed.envelope.data.ok_or_else(deny)?;
        let project = match signed.format {
            TicketWebhookFormat::Legacy => data.project,
            TicketWebhookFormat::V2 => data.project_id,
        };
        if project.as_deref() != Some(expected_project.as_str()) || !uuid(expected_project.as_str())
        {
            return Err(deny());
        }
        Ok(TicketDeliveryObservation {
            delivery_id: signed.delivery_id,
            event_id: signed.event_id,
            format: signed.format,
            project_id: expected_project.clone(),
            body_sha256: signed.body_sha256,
        })
    }
}

fn identity<'a>(
    candidates: impl IntoIterator<Item = Option<&'a str>>,
) -> Result<Option<ExternalId>, ProviderFailure> {
    let mut values = candidates.into_iter().flatten();
    let Some(first) = values.next() else {
        return Ok(None);
    };
    if !uuid(first) || values.any(|value| value != first) {
        return Err(deny());
    }
    ExternalId::new(first).map(Some).map_err(|_| deny())
}

impl Data {
    fn project_ids(&self) -> [Option<&str>; 2] {
        [self.project.as_deref(), self.project_id.as_deref()]
    }

    fn parent_ids(&self) -> [Option<&str>; 3] {
        [
            self.issue.as_deref(),
            self.issue_id.as_deref(),
            self.work_item_id.as_deref(),
        ]
    }
}

fn normalize_comment(
    envelope: &Envelope<Data>,
    data: &Data,
    previous: &Data,
    comment: Option<&Data>,
    deleted: bool,
) -> Result<(Option<ExternalId>, TicketCommentDelivery), ProviderFailure> {
    let parent_entity = comment.is_some() || envelope.entity_type.as_deref() == Some("issue");
    let details = comment.unwrap_or_else(|| {
        if deleted && data.id.is_none() {
            previous
        } else {
            data
        }
    });
    let work_item_id = identity(
        [envelope.entity_id.as_deref(), data.id.as_deref()]
            .into_iter()
            .filter(|_| parent_entity)
            .chain(details.parent_ids())
            .chain(previous.parent_ids()),
    )?;
    let id = identity(
        [
            envelope.entity_id.as_deref(),
            data.id.as_deref(),
            previous.id.as_deref(),
        ]
        .into_iter()
        .filter(|_| !parent_entity)
        .chain([comment.and_then(|entry| entry.id.as_deref())]),
    )?
    .ok_or_else(deny)?;
    if work_item_id.is_none() && !deleted {
        return Err(deny());
    }
    let actor_id = identity([details.actor_id.as_deref(), details.actor.as_deref()])?;
    let body = details
        .comment_html
        .as_deref()
        .or(details.comment_stripped.as_deref())
        .or_else(|| match &details.comment {
            Some(CommentData::Text(value)) => Some(value),
            _ => None,
        })
        .map(UntrustedText::new)
        .transpose()
        .map_err(|_| deny())?;
    Ok((work_item_id, TicketCommentDelivery { id, actor_id, body }))
}

impl TicketWebhookVerifier for PlaneSetupWebhookVerifier {
    fn verify_webhook_delivery(
        &self,
        secret: &ProtocolSecret,
        delivery_id: &str,
        event: &str,
        signature: &str,
        body: &[u8],
        expected_project: &ExternalId,
    ) -> Result<TicketWebhookDelivery, ProviderFailure> {
        let signed = verified_envelope::<Data>(secret, delivery_id, event, signature, body)?;
        let envelope = &signed.envelope;
        let empty = Data::default();
        let deleted = matches!(
            signed.kind,
            TicketEventKind::ItemDeleted | TicketEventKind::CommentDeleted
        );
        let data = envelope
            .data
            .as_ref()
            .or(deleted.then_some(&empty))
            .ok_or_else(deny)?;
        let previous = if deleted {
            envelope.previous_attributes.as_ref().unwrap_or(&empty)
        } else {
            &empty
        };
        let comment = match data.comment.as_ref().or(previous.comment.as_ref()) {
            Some(CommentData::Nested(entry)) => Some(entry.as_ref()),
            _ => None,
        };
        let project_id = identity(
            data.project_ids()
                .into_iter()
                .chain(previous.project_ids())
                .chain(comment.into_iter().flat_map(Data::project_ids)),
        )?;
        if project_id.as_ref().is_some_and(|id| id != expected_project)
            || (project_id.is_none() && !deleted && !signed.kind.is_comment())
        {
            return Err(deny());
        }
        let (work_item_id, comment) = if signed.kind.is_comment() {
            let (work_item_id, comment) =
                normalize_comment(envelope, data, previous, comment, deleted)?;
            (work_item_id, Some(comment))
        } else {
            let id = identity([
                envelope.entity_id.as_deref(),
                data.id.as_deref(),
                previous.id.as_deref(),
            ])?
            .ok_or_else(deny)?;
            (Some(id), None)
        };
        Ok(TicketWebhookDelivery {
            delivery_id: signed.delivery_id,
            event_id: signed.event_id,
            format: signed.format,
            kind: signed.kind,
            project_id,
            work_item_id,
            comment,
            body_sha256: signed.body_sha256,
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

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "both provider formats and all normalized entity shapes share the exact-byte verification assertions"
    )]
    fn normalizes_legacy_and_v2_work_items_comments_and_minimal_deletes() {
        use TicketEventKind::*;
        use serde_json::json;
        const ITEM: &str = "30000000-0000-4000-8000-000000000001";
        const COMMENT: &str = "40000000-0000-4000-8000-000000000001";
        const ACTOR: &str = "50000000-0000-4000-8000-000000000001";
        let secret = ProtocolSecret::new(b"synthetic-webhook-secret".to_vec());
        let project = ExternalId::new(PROJECT).unwrap();
        let cases = [
            (
                "issue",
                json!({"event":"issue","action":"created","data":{"project":PROJECT,"id":ITEM,"additional":["ignored"]}}),
                ItemCreated,
                Some(PROJECT),
                Some(ITEM),
                None,
            ),
            (
                "issue",
                json!({"event":"issue","action":"deleted","data":{"id":ITEM}}),
                ItemDeleted,
                None,
                Some(ITEM),
                None,
            ),
            (
                "issue_comment",
                json!({"event":"issue_comment","action":"updated","data":{"id":COMMENT,"issue":ITEM,"actor":ACTOR,"project":PROJECT,"comment":"synthetic comment"}}),
                CommentUpdated,
                Some(PROJECT),
                Some(ITEM),
                Some((COMMENT, Some(ACTOR), Some("synthetic comment"))),
            ),
            (
                "issue_comment",
                json!({"event":"issue_comment","action":"deleted","data":{"id":COMMENT}}),
                CommentDeleted,
                None,
                None,
                Some((COMMENT, None, None)),
            ),
            (
                "workitem.updated",
                json!({"version":"v2","event":"workitem.updated","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":ITEM,"data":{"project_id":PROJECT},"previous_attributes":{"priority":"none"}}),
                ItemUpdated,
                Some(PROJECT),
                Some(ITEM),
                None,
            ),
            (
                "workitem.archived",
                json!({"version":"v2","event":"workitem.archived","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":ITEM,"data":{"project_id":PROJECT}}),
                ItemArchived,
                Some(PROJECT),
                Some(ITEM),
                None,
            ),
            (
                "workitem.deleted",
                json!({"version":"v2","event":"workitem.deleted","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":ITEM,"data":{},"previous_attributes":{"id":ITEM,"project_id":PROJECT}}),
                ItemDeleted,
                Some(PROJECT),
                Some(ITEM),
                None,
            ),
            (
                "workitem.deleted",
                json!({"version":"v2","event":"workitem.deleted","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":ITEM}),
                ItemDeleted,
                None,
                Some(ITEM),
                None,
            ),
            (
                "workitem.comment.created",
                json!({"version":"v2","event":"workitem.comment.created","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":ITEM,"entity_type":"issue","data":{"id":ITEM,"comment":{"id":COMMENT,"issue_id":ITEM,"actor_id":ACTOR,"comment_stripped":"synthetic comment"}}}),
                CommentCreated,
                None,
                Some(ITEM),
                Some((COMMENT, Some(ACTOR), Some("synthetic comment"))),
            ),
            (
                "workitem.comment.deleted",
                json!({"version":"v2","event":"workitem.comment.deleted","delivery_id":DELIVERY,"event_id":DELIVERY,"entity_id":COMMENT,"entity_type":"issue_comment","data":{}}),
                CommentDeleted,
                None,
                None,
                Some((COMMENT, None, None)),
            ),
        ];
        for (header, value, kind, project_id, item, comment) in cases {
            let body = serde_json::to_vec(&value).unwrap();
            let sig = signature(&secret, &body);
            let result = PlaneSetupWebhookVerifier
                .verify_webhook_delivery(&secret, DELIVERY, header, &sig, &body, &project)
                .unwrap();
            assert_eq!(result.kind, kind);
            assert_eq!(
                result.project_id.as_ref().map(ExternalId::as_str),
                project_id
            );
            assert_eq!(result.work_item_id.as_ref().map(ExternalId::as_str), item);
            assert_eq!(
                result.comment.as_ref().map(|comment| (
                    comment.id.as_str(),
                    comment.actor_id.as_ref().map(ExternalId::as_str),
                    comment.body.as_ref().map(UntrustedText::as_str),
                )),
                comment
            );
            assert!(!format!("{result:?}").contains("synthetic comment"));
            let mut tampered = body;
            tampered.push(b' ');
            assert_eq!(
                PlaneSetupWebhookVerifier
                    .verify_webhook_delivery(&secret, DELIVERY, header, &sig, &tampered, &project)
                    .unwrap_err()
                    .kind,
                FailureKind::Denied
            );
        }
    }

    #[test]
    fn rejects_ambiguous_or_foreign_routing_even_when_signed() {
        let secret = ProtocolSecret::new(b"synthetic-webhook-secret".to_vec());
        let project = ExternalId::new(PROJECT).unwrap();
        for data in [
            format!(r#"{{"project":"{PROJECT}","project_id":"{DELIVERY}","id":"{DELIVERY}"}}"#),
            format!(r#"{{"project":"{PROJECT}","project":"{PROJECT}","id":"{DELIVERY}"}}"#),
            format!(r#"{{"project":"{DELIVERY}","id":"{DELIVERY}"}}"#),
            format!(r#"{{"id":"{DELIVERY}"}}"#),
            format!(r#"{{"project":"{PROJECT}"}}"#),
        ] {
            let body = format!(r#"{{"event":"issue","action":"updated","data":{data}}}"#);
            let sig = signature(&secret, body.as_bytes());
            assert_eq!(
                PlaneSetupWebhookVerifier
                    .verify_webhook_delivery(
                        &secret,
                        DELIVERY,
                        "issue",
                        &sig,
                        body.as_bytes(),
                        &project
                    )
                    .unwrap_err()
                    .kind,
                FailureKind::Denied
            );
        }
    }
}
