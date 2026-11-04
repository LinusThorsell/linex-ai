use super::*;
use linex_application::ports::providers::{
    CreateTicketLabel, EffectDeduplication, TicketLabelName, TicketSetupProvider, TicketStateGroup,
};
const LABEL: &str = "10000000-0000-4000-8000-000000000001";
const OTHER: &str = "10000000-0000-4000-8000-000000000002";
fn project_scope(scope: &ResourceScope) -> ResourceScope {
    ResourceScope {
        namespace: ExternalId::new(format!("selected-team/{PROJECT}")).unwrap(),
        ..scope.clone()
    }
}
fn reply(body: &serde_json::Value) -> Reply {
    Reply {
        status: 200,
        headers: vec![],
        body: body.to_string(),
    }
}
fn page(item: &serde_json::Value, next: bool) -> Reply {
    reply(
        &serde_json::json!({"results":[item],"count":1,"next_page_results":next,"next_cursor":if next { Some("1:1:0") } else {None}}),
    )
}
fn label(id: &str, name: &str) -> serde_json::Value {
    serde_json::json!({"id":id,"name":name,"project":PROJECT,"extra":true})
}
fn create(scope: &ResourceScope) -> CreateTicketLabel {
    CreateTicketLabel {
        scope: scope.clone(),
        name: TicketLabelName::new("linex:running").unwrap(),
        effect_id: ProviderEffectId::generate(),
    }
}

#[tokio::test]
async fn revocation_before_send_and_after_response_cannot_publish_setup_success() {
    let (ctx, scope) = context();
    let scope = project_scope(&scope);
    let f = fixture(vec![]).await;
    *f.access.deny_recheck_at.lock().unwrap() = Some(1);
    let error = f
        .adapter
        .create_label(ctx, create(&scope))
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.certainty),
        (FailureKind::Denied, EffectCertainty::Rejected)
    );
    assert!(f.requests.lock().unwrap().is_empty());
    let f = fixture(vec![reply(&label(LABEL, "linex:running"))]).await;
    *f.access.deny_recheck_at.lock().unwrap() = Some(2);
    let error = f
        .adapter
        .create_label(ctx, create(&scope))
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.certainty),
        (FailureKind::Denied, EffectCertainty::Unknown)
    );
    assert_eq!(f.requests.lock().unwrap().len(), 1);
    let f = fixture(vec![page(&label(LABEL, "linex"), false)]).await;
    *f.access.deny_recheck_at.lock().unwrap() = Some(2);
    assert_eq!(
        f.adapter
            .list_labels(ctx, &scope, PageRequest::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
}

#[tokio::test]
async fn setup_catalog_runs_shared_complete_read_contract_with_independent_identities() {
    let f = fixture(vec![
        page(&label(LABEL, "same name"), true),
        page(&label(OTHER, "same name"), false),
        page(
            &serde_json::json!({"id":LABEL,"name":"same name","group":"started"}),
            true,
        ),
        page(
            &serde_json::json!({"id":OTHER,"name":"same name","group":"completed"}),
            false,
        ),
    ])
    .await;
    let (ctx, scope) = context();
    let scope = project_scope(&scope);
    contracts::ticket_setup::catalog(
        &f.adapter,
        ctx,
        &scope,
        contracts::ticket_setup::CatalogOracle {
            labels: vec![
                (
                    ExternalId::new(LABEL).unwrap(),
                    TicketLabelName::new("same name").unwrap(),
                ),
                (
                    ExternalId::new(OTHER).unwrap(),
                    TicketLabelName::new("same name").unwrap(),
                ),
            ],
            states: vec![
                (
                    ExternalId::new(LABEL).unwrap(),
                    TicketLabelName::new("same name").unwrap(),
                    TicketStateGroup::Started,
                ),
                (
                    ExternalId::new(OTHER).unwrap(),
                    TicketLabelName::new("same name").unwrap(),
                    TicketStateGroup::Completed,
                ),
            ],
        },
    )
    .await;
    let requests = f.requests.lock().unwrap();
    assert_eq!(requests.len(), 4);
    assert!(requests[0].starts_with(&format!(
        "GET /api/v1/workspaces/selected-team/projects/{PROJECT}/labels/?per_page=1&order_by=id "
    )));
    assert!(requests[1].contains("cursor=1%3A1%3A0"));
    assert!(requests[2].contains("/states/?per_page=1&order_by=id"));
}

#[tokio::test]
async fn setup_cursor_cannot_switch_project_operation_page_size_or_tenant() {
    let f = fixture(vec![page(&label(LABEL, "linex"), true)]).await;
    let (ctx, scope) = context();
    let scope = project_scope(&scope);
    let result = f
        .adapter
        .list_labels(
            ctx,
            &scope,
            PageRequest {
                limit: PageLimit::new(1).unwrap(),
                continuation: None,
            },
        )
        .await
        .unwrap();
    let cursor = result.value.next.unwrap();
    let request = || PageRequest {
        limit: PageLimit::new(1).unwrap(),
        continuation: Some(cursor.clone()),
    };
    assert_eq!(
        f.adapter
            .list_states(ctx, &scope, request())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidContinuation
    );
    let mut foreign = scope.clone();
    foreign.namespace = ExternalId::new(format!("selected-team/{OTHER}")).unwrap();
    assert_eq!(
        f.adapter
            .list_labels(ctx, &foreign, request())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidContinuation
    );
    assert_eq!(
        f.adapter
            .list_labels(
                ctx,
                &scope,
                PageRequest {
                    limit: PageLimit::new(2).unwrap(),
                    continuation: Some(cursor.clone())
                }
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidContinuation
    );
    foreign.organization_id = OrganizationId::generate();
    assert_eq!(
        f.adapter
            .list_labels(ctx, &foreign, request())
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert_eq!(
        f.adapter
            .create_label(ctx, create(&foreign))
            .await
            .unwrap_err()
            .kind,
        FailureKind::Denied
    );
    assert_eq!(f.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn creation_receipts_never_promise_idempotency_and_uncertain_responses_stay_unknown() {
    let (ctx, scope) = context();
    let scope = project_scope(&scope);
    let mut success = reply(&label(LABEL, "linex:running"));
    success.status = 201;
    let f = fixture(vec![success, reply(&label(OTHER, "linex:running"))]).await;
    let request = create(&scope);
    let a = f.adapter.create_label(ctx, request.clone()).await.unwrap();
    let b = f.adapter.create_label(ctx, request.clone()).await.unwrap();
    assert_eq!(a.value.effect_id, request.effect_id);
    assert_eq!(a.value.deduplication, EffectDeduplication::NotGuaranteed);
    assert_ne!(a.value.provider_id, b.value.provider_id);
    for (status, body, kind, certainty) in [
        (
            403,
            "{}".into(),
            FailureKind::Denied,
            EffectCertainty::Rejected,
        ),
        (
            404,
            "{}".into(),
            FailureKind::Missing,
            EffectCertainty::Rejected,
        ),
        (
            409,
            "{}".into(),
            FailureKind::Conflict,
            EffectCertainty::Rejected,
        ),
        (
            429,
            "{}".into(),
            FailureKind::Throttled,
            EffectCertainty::Rejected,
        ),
        (
            500,
            "{}".into(),
            FailureKind::Transient,
            EffectCertainty::Unknown,
        ),
        (
            201,
            "{bad".into(),
            FailureKind::InvalidData,
            EffectCertainty::Unknown,
        ),
        (
            201,
            label(LABEL, "different").to_string(),
            FailureKind::InvalidData,
            EffectCertainty::Unknown,
        ),
        (
            201,
            label(LABEL, std::str::from_utf8(SECRET).unwrap()).to_string(),
            FailureKind::InvalidData,
            EffectCertainty::Unknown,
        ),
    ] {
        let f = fixture(vec![Reply {
            status,
            headers: vec![("Retry-After".into(), "90".into())],
            body,
        }])
        .await;
        let error = f
            .adapter
            .create_label(ctx, create(&scope))
            .await
            .unwrap_err();
        assert_eq!((error.kind, error.certainty), (kind, certainty));
        assert_eq!(error.metadata.rate.retry_after_seconds, Some(90));
        assert!(!format!("{error:?}").contains(std::str::from_utf8(SECRET).unwrap()));
    }
}

#[tokio::test]
async fn malformed_foreign_hostile_and_partial_setup_catalogs_cannot_qualify() {
    let (ctx, scope) = context();
    let scope = project_scope(&scope);
    for item in [
        label("../escape", "linex"),
        label(LABEL, ""),
        label(LABEL, "bad\nname"),
        label(LABEL, &"x".repeat(256)),
        serde_json::json!({"id":LABEL,"name":"linex","project":OTHER}),
        label(LABEL, std::str::from_utf8(SECRET).unwrap()),
    ] {
        let f = fixture(vec![page(&item, false)]).await;
        assert_eq!(
            f.adapter
                .list_labels(ctx, &scope, PageRequest::default())
                .await
                .unwrap_err()
                .kind,
            FailureKind::InvalidData
        );
    }
    let f = fixture(vec![page(
        &serde_json::json!({"id":LABEL,"name":"done","group":"invented"}),
        false,
    )])
    .await;
    assert_eq!(
        f.adapter
            .list_states(ctx, &scope, PageRequest::default())
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
    let mut partial = page(&label(LABEL, "linex"), true);
    partial.body = partial
        .body
        .replace("1:1:0", "https://attacker.invalid/?secret=steal");
    let f = fixture(vec![partial]).await;
    assert_eq!(
        f.adapter
            .list_labels(
                ctx,
                &scope,
                PageRequest {
                    limit: PageLimit::new(1).unwrap(),
                    continuation: None
                }
            )
            .await
            .unwrap_err()
            .kind,
        FailureKind::InvalidData
    );
    for (status, expected) in [
        (403, FailureKind::Denied),
        (404, FailureKind::Missing),
        (429, FailureKind::Throttled),
    ] {
        let f = fixture(vec![Reply {
            status,
            headers: vec![],
            body: "{}".into(),
        }])
        .await;
        assert_eq!(
            f.adapter
                .list_states(ctx, &scope, PageRequest::default())
                .await
                .unwrap_err()
                .kind,
            expected
        );
    }
}
