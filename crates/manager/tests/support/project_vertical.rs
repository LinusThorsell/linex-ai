//! Project HTTP contract using the real parent fixture's sessions and database.
use super::{Router, StatusCode, Value, json, request};
use linex_domain::OrganizationId;

#[allow(
    clippy::too_many_lines,
    reason = "one real-session project workflow qualifies the public contract"
)]
pub(super) async fn run(
    app: &Router,
    org: OrganizationId,
    beta: OrganizationId,
    owner: &str,
    other: &str,
    admin: &str,
) {
    let collection = format!("/api/v1/organizations/{org}/projects");
    let body = json!({"display_name":" Browser project "});
    assert_eq!(
        request(app, "POST", &collection, owner, Some(body.clone()), &[])
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    let (status, created) = request(
        app,
        "POST",
        &collection,
        owner,
        Some(body.clone()),
        &[("Idempotency-Key", "project-vertical-create-1")],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(created["display_name"], "Browser project");
    assert_eq!(created["state"], "draft");
    let id = created["id"].as_str().unwrap();
    let item = format!("{collection}/{id}");
    assert_eq!(
        request(
            app,
            "POST",
            &collection,
            owner,
            Some(json!({"display_name":"Browser project"})),
            &[("Idempotency-Key", "project-vertical-create-1")]
        )
        .await
        .1,
        created
    );
    assert_eq!(
        request(
            app,
            "POST",
            &collection,
            owner,
            Some(json!({"display_name":"Changed"})),
            &[("Idempotency-Key", "project-vertical-create-1")]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        request(app, "GET", &item, other, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(app, "GET", &item, admin, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    let (status, configuration) = request(app, "GET", &item, owner, None, &[]).await;
    assert_eq!(status, StatusCode::OK);
    assert!(configuration["mappings"].is_null());
    let (status, rejected) = request(
        app,
        "PATCH",
        &item,
        owner,
        Some(json!({"display_name":"Omitted mappings"})),
        &[("If-Match", "\"rev-1\"")],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(rejected["error"]["code"], "invalid_request");
    assert_eq!(
        request(app, "GET", &item, owner, None, &[]).await.1,
        configuration
    );
    let (member_status, member) = request(
        app,
        "POST",
        &format!("/api/v1/organizations/{org}/members"),
        owner,
        Some(json!({"email":"plane-api-other@example.invalid","role":"member"})),
        &[("Idempotency-Key", "project-viewer-member-1")],
    )
    .await;
    assert_eq!(member_status, StatusCode::CREATED);
    let (role_status, _) = request(
        app,
        "POST",
        &format!("/api/v1/projects/{id}/roles"),
        owner,
        Some(json!({"organization_membership_id":member["id"],"role":"viewer"})),
        &[("Idempotency-Key", "project-viewer-role-1")],
    )
    .await;
    assert_eq!(role_status, StatusCode::CREATED);
    assert_eq!(
        request(app, "GET", &item, other, None, &[]).await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("/api/v1/organizations/{beta}/projects/{id}"),
            other,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (viewer_status, viewer) = request(
        app,
        "GET",
        &format!("/api/v1/projects/{id}"),
        other,
        None,
        &[],
    )
    .await;
    assert_eq!(viewer_status, StatusCode::OK);
    assert_eq!(viewer["display_name"], "Browser project");
    assert!(viewer.get("mappings").is_none());
    let blockers = configuration["readiness_blockers"].as_array().unwrap();
    assert!(blockers.contains(&json!("codex_credential_pending")));
    assert!(blockers.contains(&json!("machine_selection_pending")));
    assert_eq!(
        request(
            app,
            "POST",
            &format!("{item}/state"),
            owner,
            Some(json!({"action":"enable"})),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .1["error"]["code"],
        "project_not_ready"
    );
    assert_eq!(
        request(
            app,
            "PATCH",
            &item,
            owner,
            Some(json!({"display_name":"Changed","mappings":null})),
            &[]
        )
        .await
        .0,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        request(
            app,
            "PATCH",
            &item,
            owner,
            Some(json!({"display_name":"Changed","mappings":null})),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            app,
            "PATCH",
            &item,
            owner,
            Some(json!({"display_name":"Stale","mappings":null})),
            &[("If-Match", "\"rev-1\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{collection}/invalid"),
            owner,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{collection}?limit=101"),
            owner,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            app,
            "DELETE",
            &item,
            owner,
            Some(json!({"typed_name":"changed"})),
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, deleted) = request(
        app,
        "DELETE",
        &item,
        owner,
        Some(json!({"typed_name":"Changed"})),
        &[("If-Match", "\"rev-2\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(deleted["recovery_deadline"].is_string());
    assert!(deleted.get("mappings").is_none());
    assert_eq!(
        request(app, "GET", &item, owner, None, &[]).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("/api/v1/projects/{id}"),
            owner,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        request(app, "GET", &collection, owner, None, &[]).await.1["items"],
        json!([])
    );
    assert_eq!(
        request(app, "GET", &format!("{item}/recovery"), owner, None, &[])
            .await
            .1,
        deleted
    );
    let admin_item = format!("/api/v1/admin/organizations/{org}/projects/{id}");
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{admin_item}/recovery"),
            admin,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{admin_item}/recovery"),
            admin,
            None,
            &[("X-Linex-Admin-Reason", "Recover project for support")]
        )
        .await
        .1,
        deleted
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{admin_item}/recovery"),
            other,
            None,
            &[("X-Linex-Admin-Reason", "Attempt support inspection")]
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        request(
            app,
            "POST",
            &format!("{item}/restore"),
            owner,
            None,
            &[("If-Match", "\"rev-2\"")]
        )
        .await
        .0,
        StatusCode::PRECONDITION_FAILED
    );
    let (status, restored) = request(
        app,
        "POST",
        &format!("{item}/restore"),
        owner,
        None,
        &[("If-Match", "\"rev-3\"")],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(restored["state"], "disabled");
    assert_eq!(restored["revision"], 4);
    let admin_collection = format!("/api/v1/admin/organizations/{org}/projects");
    let (status, admin_created) = request(
        app,
        "POST",
        &admin_collection,
        admin,
        Some(json!({"display_name":"Admin project"})),
        &[
            ("Idempotency-Key", "project-admin-create-1"),
            ("X-Linex-Admin-Reason", "Support setup"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let admin_created_item = format!(
        "{admin_collection}/{}",
        admin_created["id"].as_str().unwrap()
    );
    let admin_headers = [
        ("If-Match", "\"rev-1\""),
        ("X-Linex-Admin-Reason", "Support deletion"),
    ];
    assert_eq!(
        request(
            app,
            "DELETE",
            &admin_created_item,
            admin,
            Some(json!({"typed_name":"Wrong name"})),
            &admin_headers
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let (status, admin_deleted) = request(
        app,
        "DELETE",
        &admin_created_item,
        admin,
        Some(json!({"typed_name":"Admin project"})),
        &admin_headers,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_deleted["revision"], 2);
    assert_eq!(
        request(
            app,
            "GET",
            &admin_created_item,
            admin,
            None,
            &[("X-Linex-Admin-Reason", "Support inspection")]
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, admin_restored) = request(
        app,
        "POST",
        &format!("{admin_created_item}/restore"),
        admin,
        None,
        &[
            ("If-Match", "\"rev-2\""),
            ("X-Linex-Admin-Reason", "Support restore"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(admin_restored["state"], "disabled");
    assert_eq!(
        request(
            app,
            "POST",
            &admin_collection,
            admin,
            Some(json!({"display_name":"Admin project"})),
            &[
                ("Idempotency-Key", "project-admin-create-1"),
                ("X-Linex-Admin-Reason", "Changed audit reason")
            ]
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, page) = request(
        app,
        "GET",
        &format!("{collection}?limit=1"),
        owner,
        None,
        &[],
    )
    .await;
    let cursor = page["next_cursor"].as_str().unwrap();
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{collection}?limit=1&cursor={cursor}"),
            owner,
            None,
            &[]
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        request(
            app,
            "GET",
            &format!("{admin_collection}?limit=1&cursor={cursor}"),
            admin,
            None,
            &[("X-Linex-Admin-Reason", "Support listing")]
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (_, response) = request(
        app,
        "POST",
        &collection,
        owner,
        Some(json!({"display_name":"Invalid","unrecognized":true})),
        &[("Idempotency-Key", "project-invalid-create-1")],
    )
    .await;
    assert_eq!(response["error"]["code"], "invalid_request");
    let _: Value = restored;
}
