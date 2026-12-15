//! Real HTTP/session/CSRF/RBAC/PostgreSQL/Bash settings contract.
use super::{Router, StatusCode, Value, json, request, request_headers};
use base64::{Engine as _, engine::general_purpose};
use linex_domain::OrganizationId;
use tower::ServiceExt as _;
#[allow(
    clippy::too_many_lines,
    reason = "one real-session settings workflow covers protocol and authority together"
)]
pub(super) async fn run(
    app: &Router,
    org: OrganizationId,
    beta: OrganizationId,
    owner: &str,
    viewer: &str,
    admin: &str,
) {
    let collection = format!("/api/v1/organizations/{org}/projects");
    let (status, created) = request(
        app,
        "POST",
        &collection,
        owner,
        Some(json!({"display_name":"Settings HTTP"})),
        &[("Idempotency-Key", "settings-http-create-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let project = created["id"].as_str().unwrap();
    let item = format!("{collection}/{project}");
    let settings = format!("{item}/settings");
    let (status, current, headers) = request_headers(app, "GET", &settings, owner, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["etag"], "\"rev-1\"");
    assert_eq!(current["revision"], 1);
    assert!(current["head"].is_null());
    let mut requested = current["initial"].clone();
    requested["agent_instructions"] =
        json!({"mode":"override","value":"source-bearing-http-canary ".repeat(400)});
    requested["codex_model"] = json!("future-model-request");
    requested["reasoning_effort"] = json!("future-effort");
    requested["target_branch"] = json!({"mode":"override","value":"b".repeat(256)});
    let (secret, grant) = secret_round_trip(app, org, project, owner, viewer, admin).await;
    let (registry, registry_grant) = registry_round_trip(app, org, project, owner).await;
    registry_health(app, org, &registry, owner, viewer, admin).await;
    requested["secrets"] = json!([{"grant_id":grant,"version_id":secret["current_version_id"],
        "environment_name":"APP_TOKEN","stages":["validation","bootstrap","validation"]},
        {"grant_id":registry_grant,"version_id":registry["current_version_id"],"environment_name":null,"stages":[]}]);
    let marker = std::env::temp_dir().join(format!(
        "linex-http-script-{}",
        linex_domain::CorrelationId::generate()
    ));
    requested["validation"]["body"] = json!(format!(
        "touch '{}'\necho $(touch '{}')",
        marker.display(),
        marker.display()
    ));
    let body = json!({"expected_settings_number":null,"requested":requested});
    let mut unprotected = axum::http::Request::builder()
        .method("PATCH")
        .uri(&settings)
        .header("Cookie", owner)
        .header("Origin", "http://localhost:3000")
        .header("Content-Type", "application/json")
        .header("If-Match", "\"rev-1\"")
        .body(axum::body::Body::from(body.to_string()))
        .unwrap();
    unprotected
        .extensions_mut()
        .insert(axum::extract::ConnectInfo(
            "127.0.0.1:43210".parse::<std::net::SocketAddr>().unwrap(),
        ));
    let denied = app.clone().oneshot(unprotected).await.unwrap();
    assert_eq!(denied.status(), StatusCode::FORBIDDEN);
    let denied: Value = serde_json::from_slice(
        &axum::body::to_bytes(denied.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(denied["error"]["code"], "csrf_validation_failed");
    assert_eq!(
        request(app, "PATCH", &settings, owner, Some(body.clone()), &[])
            .await
            .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    for etag in ["1", "\"rev-0\"", "W/\"rev-1\"", "*"] {
        assert_eq!(
            request(
                app,
                "PATCH",
                &settings,
                owner,
                Some(body.clone()),
                &[("If-Match", etag)]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    let (status, first, headers) = request_headers(
        app,
        "PATCH",
        &settings,
        owner,
        Some(body.clone()),
        &[("If-Match", "\"rev-1\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["etag"], "\"rev-2\"");
    assert_eq!(first["number"], 1);
    assert_eq!(first["effective"]["retention_days"], 30);
    assert_eq!(
        first["requested"]["secrets"][0]["stages"],
        json!(["bootstrap", "validation"])
    );
    assert_eq!(first["grant_generation"], 1);
    assert_eq!(
        first["effective"]["target_branch"].as_str().unwrap().len(),
        256
    );
    assert_eq!(first["effective"]["codex_model"], "future-model-request");
    assert_eq!(first["effective"]["reasoning_effort"], "future-effort");
    assert!(!marker.exists());
    assert_eq!(
        request(
            app,
            "PATCH",
            &settings,
            owner,
            Some(body.clone()),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        request(
            app,
            "PATCH",
            &settings,
            owner,
            Some(body.clone()),
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    let mut invalid = body.clone();
    invalid["expected_settings_number"] = json!(1);
    invalid["requested"]["validation"]["body"] = json!("if then");
    let (status, error, headers) = request_headers(
        app,
        "PATCH",
        &settings,
        owner,
        Some(invalid),
        &[("If-Match", "\"rev-2\"")],
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "validation_failed");
    assert_eq!(headers["x-linex-validation-field"], "validation");
    assert!(!error.to_string().contains("if then"));
    assert_eq!(error["error"].as_object().unwrap().len(), 3);
    let mut omitted = body.clone();
    omitted["expected_settings_number"] = json!(1);
    omitted["requested"]
        .as_object_mut()
        .unwrap()
        .remove("merge_method");
    assert_eq!(
        request(
            app,
            "PATCH",
            &settings,
            owner,
            Some(omitted),
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let mut bounds = body.clone();
    bounds["expected_settings_number"] = json!(1);
    bounds["requested"]["concurrency"] = json!({"mode":"override","value":6});
    assert_eq!(
        request(
            app,
            "PATCH",
            &settings,
            owner,
            Some(bounds),
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let mut next = body;
    next["expected_settings_number"] = json!(1);
    next["requested"]["agent_instructions"] = json!({"mode":"override","value":"second revision"});
    let (status, second) = request(
        app,
        "PATCH",
        &settings,
        owner,
        Some(next.clone()),
        &[("If-Match", "\"rev-2\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["number"], 2);
    let (status, page) = request(
        app,
        "GET",
        &format!("{settings}/history?limit=1"),
        owner,
        None,
        &[],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(page["items"], json!([second]));
    let cursor = page["next_cursor"].as_str().unwrap();
    let (_, old) = request(
        app,
        "GET",
        &format!("{settings}/history?limit=1&cursor={cursor}"),
        owner,
        None,
        &[],
    )
    .await;
    assert_eq!(old["items"], json!([first]));
    assert!(old["next_cursor"].is_null());
    for suffix in [
        "?limit=26",
        "?limit=0",
        "?limit=no",
        "?limit=1&limit=2",
        "?unknown=true",
        "?cursor=bad",
    ] {
        assert_eq!(
            request(
                app,
                "GET",
                &format!("{settings}/history{suffix}"),
                owner,
                None,
                &[]
            )
            .await
            .0,
            StatusCode::BAD_REQUEST
        );
    }
    assert_eq!(
        request(app, "GET", &settings, viewer, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("/api/v1/organizations/{beta}/projects/{project}/settings"),
            viewer,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (_, members) = request(
        app,
        "GET",
        &format!("/api/v1/organizations/{org}/members"),
        owner,
        None,
        &[],
    )
    .await;
    let member = members["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "member")
        .unwrap();
    let role_item = format!("/api/v1/projects/{project}/roles");
    let (_, mut assignment) = request(
        app,
        "POST",
        &role_item,
        owner,
        Some(json!({"organization_membership_id":member["id"],"role":"operator"})),
        &[("Idempotency-Key", "settings-http-operator-1")],
    )
    .await;
    assert_eq!(
        request(app, "GET", &settings, viewer, None, &[]).await.0,
        StatusCode::OK
    );
    for role in ["developer", "viewer"] {
        let version = format!("\"rev-{}\"", assignment["revision"].as_i64().unwrap());
        let (status, changed) = request(
            app,
            "PATCH",
            &format!("{role_item}/{}", assignment["id"].as_str().unwrap()),
            owner,
            Some(json!({"role":role})),
            &[("If-Match", &version)],
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assignment = changed;
        for path in [&settings, &format!("{settings}/history")] {
            assert_eq!(
                request(app, "GET", path, viewer, None, &[]).await.0,
                StatusCode::FORBIDDEN
            );
        }
        next["expected_settings_number"] = json!(2);
        assert_eq!(
            request(
                app,
                "PATCH",
                &settings,
                viewer,
                Some(next.clone()),
                &[("If-Match", "\"rev-3\"")]
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    let (_, operational) = request(
        app,
        "GET",
        &format!("/api/v1/projects/{project}"),
        viewer,
        None,
        &[],
    )
    .await;
    for forbidden in [
        "instructions",
        "scripts",
        "source-bearing-http-canary",
        "second revision",
        "requested",
        "effective",
    ] {
        assert!(!operational.to_string().contains(forbidden));
    }
    let administrative = format!("/api/v1/admin/organizations/{org}/projects/{project}/settings");
    assert_eq!(
        request(app, "GET", &administrative, admin, None, &[])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let reason = [("X-Linex-Admin-Reason", "Inspect immutable settings")];
    assert_eq!(
        request(app, "GET", &administrative, admin, None, &reason)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{administrative}/history?cursor={cursor}"),
            admin,
            None,
            &reason
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(app, "GET", &settings, admin, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    let (status, deleted) = request(
        app,
        "DELETE",
        &item,
        owner,
        Some(json!({"typed_name":"Settings HTTP"})),
        &[("If-Match", "\"rev-3\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        request(app, "GET", &settings, owner, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(app, "GET", &format!("{settings}/history"), owner, None, &[])
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    let revision = format!("\"rev-{}\"", deleted["revision"].as_i64().unwrap());
    assert_eq!(
        request(
            app,
            "POST",
            &format!("{item}/restore"),
            owner,
            Some(json!({})),
            &[("If-Match", &revision)]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(app, "GET", &format!("{settings}/history"), owner, None, &[])
            .await
            .1["items"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let _: Value = current;
}

async fn secret_round_trip(
    app: &Router,
    org: OrganizationId,
    project: &str,
    owner: &str,
    viewer: &str,
    admin: &str,
) -> (Value, Value) {
    const CANARY: &str = "synthetic-http-project-secret-only-once";
    let encoded = general_purpose::STANDARD.encode(CANARY);
    let assert_metadata_only = |value: &Value| {
        let payload = value.to_string();
        assert!(!payload.contains(CANARY));
        assert!(!payload.contains(&encoded));
    };
    let collection = format!("/api/v1/organizations/{org}/secrets");
    let tls = ("Forwarded", "for=192.0.2.77;proto=https");
    let key = ("Idempotency-Key", "synthetic-http-secret-create-1");
    let body = json!({"display_name":"Project integration",
        "value":{"kind":"agent_environment","value":CANARY}});
    assert_eq!(
        request(app, "POST", &collection, owner, Some(body.clone()), &[key])
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, secret, headers) = request_headers(
        app,
        "POST",
        &collection,
        owner,
        Some(body.clone()),
        &[tls, key],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(headers["etag"], "\"rev-1\"");
    assert_metadata_only(&secret);
    assert_eq!(
        request(app, "POST", &collection, owner, Some(body), &[tls, key]).await,
        (StatusCode::CREATED, secret.clone())
    );
    let (status, error) = request(app,"POST",&collection,owner,
        Some(json!({"display_name":"Project integration","value":{"kind":"agent_environment","value":"synthetic different request"}})),
        &[tls,key]).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "idempotency_key_reused");
    assert_metadata_only(&error);
    let admin_collection = format!("/api/v1/admin/organizations/{org}/secrets");
    assert_eq!(
        request(app, "GET", &admin_collection, admin, None, &[])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, listed) = request(
        app,
        "GET",
        &admin_collection,
        admin,
        None,
        &[("X-Linex-Admin-Reason", "Inspect registry metadata")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["items"], json!([secret]));
    assert_eq!(
        request(app, "GET", &collection, viewer, None, &[]).await.0,
        StatusCode::FORBIDDEN
    );
    let id = secret["id"].as_str().unwrap();
    let version = format!("{collection}/{id}/versions");
    let (status, history) = request(app, "GET", &version, owner, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(history["items"][0]["id"], secret["current_version_id"]);
    assert_metadata_only(&history);
    let path = format!("/api/v1/organizations/{org}/projects/{project}/secret-grants");
    let (status, grant) = request(
        app,
        "POST",
        &path,
        owner,
        Some(json!({"secret_id":id,
        "scope":{"kind":"agent_environment","stages":["bootstrap","validation"]}})),
        &[("Idempotency-Key", "synthetic-http-grant-create-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_metadata_only(&grant);
    (secret, grant["id"].clone())
}

async fn registry_round_trip(
    app: &Router,
    org: OrganizationId,
    project: &str,
    owner: &str,
) -> (Value, Value) {
    let path = format!("/api/v1/organizations/{org}/secrets");
    let (status, secret) = request(app,"POST",&path,owner,Some(json!({"display_name":"OCI integration",
        "value":{"kind":"oci_registry","username":"synthetic-registry-user","password":"synthetic-http-registry-password-once"}})),
        &[("Forwarded","for=192.0.2.77;proto=https"),("Idempotency-Key","synthetic-http-registry-create-1")]).await;
    assert_eq!(status, StatusCode::CREATED);
    for field in ["username", "password", "value", "ciphertext"] {
        assert!(secret.get(field).is_none());
    }
    let path = format!("/api/v1/organizations/{org}/projects/{project}/secret-grants");
    let grant = |host, prefix| {
        json!({"secret_id":secret["id"],"scope":
        {"kind":"oci_registry","hostname":host,"namespace_prefix":prefix}})
    };
    let header = [("Idempotency-Key", "synthetic-http-registry-grant-1")];
    for (host, prefix) in [
        ("*.registry.acme.com", "team"),
        ("127.0.0.1", "team"),
        ("registry.acme.com", "team/../other"),
    ] {
        assert_eq!(
            request(
                app,
                "POST",
                &path,
                owner,
                Some(grant(host, prefix)),
                &header
            )
            .await
            .0,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    let (status, approved) = request(
        app,
        "POST",
        &path,
        owner,
        Some(grant("Registry.Acme.com", "team/release")),
        &header,
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(approved["scope"]["hostname"], "registry.acme.com");
    (secret, approved["id"].clone())
}

async fn registry_health(
    app: &Router,
    org: OrganizationId,
    registry: &Value,
    owner: &str,
    viewer: &str,
    admin: &str,
) {
    let tail = format!(
        "/organizations/{org}/secrets/{}/versions/{}/test",
        registry["id"].as_str().unwrap(),
        registry["current_version_id"].as_str().unwrap()
    );
    let check = format!("/api/v1{tail}");
    let admin_check = format!("/api/v1/admin{tail}");
    let scope = || Some(json!({"hostname": "registry.acme.com", "repository": "team/release"}));
    let headers = [
        ("Forwarded", "for=192.0.2.77;proto=https"),
        ("If-Match", "\"rev-1\""),
    ];
    let admin_headers = [
        headers[0],
        headers[1],
        ("X-Linex-Admin-Reason", "Inspect OCI check"),
    ];
    for (route, actor, headers) in [
        (&check, owner, &headers[1..]),
        (&check, viewer, &headers[..]),
        (&admin_check, admin, &admin_headers[..]),
    ] {
        assert_eq!(
            request(app, "POST", route, actor, scope(), headers).await.0,
            StatusCode::FORBIDDEN
        );
    }
    let (status, observed) = request(app, "POST", &check, owner, scope(), &headers).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(observed["version_id"], registry["current_version_id"]);
    assert_eq!(observed["hostname"], "registry.acme.com");
    assert_eq!(observed["repository"], "team/release");
    assert_eq!(observed["health"], "healthy");
    assert!(observed["checked_at"].is_string());
    assert_eq!(observed.as_object().unwrap().len(), 5);
    assert_eq!(
        request(app, "POST", &admin_check, admin, scope(), &admin_headers)
            .await
            .0,
        StatusCode::OK
    );
}
