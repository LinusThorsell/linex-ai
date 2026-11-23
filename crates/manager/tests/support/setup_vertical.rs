//! Real encrypted write-only secret and conditional setup HTTP/RBAC contract.
use super::{Router, StatusCode, json, request, request_headers};
use linex_application::{
    connections::CredentialEncryption,
    ports::providers::{ProviderFailure, TicketRequestAccess, TicketSetupProvider},
    project_setup::service::{ProjectSetupService, TicketSetupFactory},
};
use std::sync::Arc;
struct Unconfigured;
impl TicketSetupFactory for Unconfigured {
    fn create(
        &self,
        _: Arc<dyn TicketRequestAccess>,
    ) -> Result<Arc<dyn TicketSetupProvider>, ProviderFailure> {
        panic!("an unconfigured project cannot reach a provider")
    }
}
pub(super) fn state(
    p: Arc<linex_persistence_postgres::PostgresPersistence>,
    encryption: Arc<dyn CredentialEncryption>,
) -> linex_manager::http::project_setup::ProjectSetupState {
    linex_manager::http::project_setup::ProjectSetupState {
        repository: p.clone(),
        platform_repository: p.clone(),
        webhooks: p.clone(),
        platform_webhooks: p.clone(),
        encryption: encryption.clone(),
        public_url: "http://localhost".into(),
        ingestion_available: false,
        service: Arc::new(ProjectSetupService {
            repository: p,
            encryption,
            factory: Arc::new(Unconfigured),
            github_factory: None,
            github_rate_policy: linex_provider_github::GitHubAppFactory::default_rate_policy(),
            plane_rate_policy: linex_provider_plane::PlaneAdapter::default_rate_policy(),
            random: Arc::new(linex_manager::auth::OsSecureRandom),
        }),
    }
}
#[allow(
    clippy::too_many_lines,
    reason = "one real HTTP/session fixture verifies encrypted conditional setup and isolated administration"
)]
pub(super) async fn run(
    app: &Router,
    org: linex_domain::OrganizationId,
    beta: linex_domain::OrganizationId,
    owner: &str,
    other: &str,
    admin: &str,
) {
    let collection = format!("/api/v1/organizations/{org}/projects");
    let (status, project) = request(
        app,
        "POST",
        &collection,
        owner,
        Some(json!({"display_name":"Setup HTTP"})),
        &[("Idempotency-Key", "setup-http-project-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project = project["id"].as_str().unwrap();
    let setup = format!("{collection}/{project}/setup");
    let webhook = format!("{setup}/webhook");
    let operations = format!("{setup}/operations");
    let (status, initial, headers) = request_headers(app, "GET", &setup, owner, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["etag"], "\"rev-1\"");
    assert!(initial["webhook"]["callback_url"].is_null());
    assert_eq!(initial["webhook"]["ingestion_available"], false);
    assert_eq!(
        request(app, "GET", &setup, other, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(app, "GET", &setup, admin, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    let administrative = setup.replacen("/organizations/", "/admin/organizations/", 1);
    assert_eq!(
        request(app, "GET", &administrative, admin, None, &[])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            app,
            "GET",
            &administrative,
            admin,
            None,
            &[("X-Linex-Admin-Reason", "Inspect encrypted setup")]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            app,
            "GET",
            &setup.replace(&org.to_string(), &beta.to_string()),
            other,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(app, "POST", &operations, owner, Some(json!({})), &[])
            .await
            .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        request(
            app,
            "POST",
            &operations,
            owner,
            Some(json!({})),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    for body in [json!({}), json!({"unknown":true}), json!({"secret":null})] {
        assert_eq!(
            request(
                app,
                "PUT",
                &webhook,
                owner,
                Some(body),
                &[("If-Match", "\"rev-1\"")]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    for secret in [
        String::new(),
        " padded ".into(),
        "line\nbreak".into(),
        "x".repeat(4097),
    ] {
        assert_eq!(
            request(
                app,
                "PUT",
                &webhook,
                owner,
                Some(json!({"secret":secret})),
                &[("If-Match", "\"rev-1\"")]
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let (status, saved, headers) = request_headers(
        app,
        "PUT",
        &webhook,
        owner,
        Some(json!({"secret":super::CANARY})),
        &[("If-Match", "\"rev-1\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["etag"], "\"rev-2\"");
    assert_eq!(saved["secret_number"], 1);
    assert_eq!(saved["ingestion_available"], false);
    assert!(saved["last_authenticated_at"].is_null());
    let callback = saved["callback_url"].as_str().unwrap();
    let locator = callback
        .strip_prefix("http://localhost/webhooks/plane/")
        .unwrap();
    assert_eq!(locator.len(), 43);
    for key in ["secret", "ciphertext", "nonce", "key_version", "api_key"] {
        assert!(saved.get(key).is_none());
    }
    let reloaded = request(app, "GET", &setup, owner, None, &[]).await.1;
    assert_eq!(reloaded["webhook"]["callback_url"], saved["callback_url"]);
    assert_eq!(reloaded["webhook"]["secret_number"], 1);
    assert_eq!(
        request(
            app,
            "PUT",
            &webhook,
            owner,
            Some(json!({"secret":"replacement"})),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        request(
            app,
            "POST",
            &operations,
            owner,
            Some(json!({})),
            &[
                ("If-Match", "\"rev-2\""),
                ("Idempotency-Key", "setup-http-operation-1")
            ]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    // Existing member gains only this project's Operator capability.
    let (status, memberships) =
        request(app, "GET", "/api/v1/me/organizations", other, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    let membership = memberships["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == org.to_string())
        .unwrap()["membership_id"]
        .clone();
    let roles = format!("/api/v1/projects/{project}/roles");
    let (status, assignment) = request(
        app,
        "POST",
        &roles,
        owner,
        Some(json!({"organization_membership_id":membership,"role":"viewer"})),
        &[("Idempotency-Key", "setup-http-operator-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(
        request(app, "GET", &setup, other, None, &[]).await.0,
        StatusCode::FORBIDDEN
    );
    let operational = request(
        app,
        "GET",
        &format!("/api/v1/projects/{project}"),
        other,
        None,
        &[],
    )
    .await
    .1;
    for forbidden in [
        "setup",
        "callback_url",
        "secret_number",
        "settings",
        "mappings",
    ] {
        assert!(operational.get(forbidden).is_none());
    }
    let role_etag = format!("\"rev-{}\"", assignment["revision"].as_i64().unwrap());
    let (status, assignment) = request(
        app,
        "PATCH",
        &format!("{roles}/{}", assignment["id"].as_str().unwrap()),
        owner,
        Some(json!({"role":"operator"})),
        &[("If-Match", &role_etag)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        request(app, "GET", &setup, other, None, &[]).await.0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("/api/v1/organizations/{org}/connections/plane"),
            other,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let latest = request(app, "GET", &setup, other, None, &[]).await.1["webhook"]["revision"]
        .as_i64()
        .unwrap();
    let etag = format!("\"rev-{latest}\"");
    let (status, replaced) = request(
        app,
        "PUT",
        &webhook,
        other,
        Some(json!({"secret":"synthetic-operator-webhook-secret"})),
        &[("If-Match", &etag)],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(replaced["secret_number"], 2);
    assert_eq!(replaced["callback_url"], saved["callback_url"]);
    let revision = assignment["revision"].as_i64().unwrap();
    let etag = format!("\"rev-{revision}\"");
    assert_eq!(
        request(
            app,
            "DELETE",
            &format!("{roles}/{}", assignment["id"].as_str().unwrap()),
            owner,
            None,
            &[("If-Match", &etag)]
        )
        .await
        .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        request(app, "GET", &setup, other, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
}
