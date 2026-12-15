use std::collections::BTreeSet;

use linex_manager::openapi;
use serde_json::Value;

#[test]
fn setup_contract_bounds_metadata_and_describes_durable_acknowledgement() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let schemas = &document["components"]["schemas"];
    assert_eq!(
        schemas["ReplaceProjectWebhookRequest"]["properties"]["secret"]["writeOnly"],
        true
    );
    assert_eq!(
        schemas["ReplaceProjectWebhookRequest"]["properties"]["secret"]["maxLength"],
        4096
    );
    assert_eq!(
        schemas["PlaneSetupResponse"]["properties"]["labels"]["maxItems"],
        6
    );
    assert_eq!(
        schemas["PlaneSetupResponse"]["properties"]["states"]["maxItems"],
        2000
    );
    assert_eq!(
        schemas["GithubSetupResponse"]["properties"]["missing_permissions"]["maxItems"],
        8
    );
    let responses = document["paths"]["/webhooks/plane/{locator}"]["post"]["responses"]
        .as_object()
        .unwrap();
    assert!(responses.contains_key("503"));
    assert_eq!(
        responses
            .keys()
            .filter(|status| status.starts_with('2'))
            .collect::<Vec<_>>(),
        ["200"],
    );
    assert!(responses["200"].get("content").is_none());
    for prefix in ["/api/v1/organizations/", "/api/v1/admin/organizations/"] {
        for (suffix, method) in [("/setup/operations", "post"), ("/setup/webhook", "put")] {
            let path = format!("{prefix}{{organization_id}}/projects/{{project_id}}{suffix}");
            let parameters = document["paths"][&path][method]["parameters"]
                .as_array()
                .unwrap();
            for name in ["If-Match", "X-CSRF-Token"] {
                assert!(
                    parameters
                        .iter()
                        .any(|p| p["name"] == name && p["required"] == true)
                );
            }
            if method == "put" {
                assert!(
                    document["paths"][&path][method]["responses"]
                        .get("422")
                        .is_some()
                );
            }
            if method == "post" {
                assert!(
                    parameters
                        .iter()
                        .any(|p| p["name"] == "Idempotency-Key" && p["required"] == true)
                );
            }
            if prefix.contains("/admin/") {
                assert!(
                    parameters
                        .iter()
                        .any(|p| p["name"] == "X-Linex-Admin-Reason" && p["required"] == true)
                );
            }
        }
    }
    for schema in [
        "WebhookSetupResponse",
        "ProjectSetupResponse",
        "ProjectSetupOperationResponse",
        "GithubSetupResponse",
    ] {
        for field in ["secret", "ciphertext", "nonce", "key_version", "api_key"] {
            assert!(schemas[schema]["properties"].get(field).is_none());
        }
    }
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one generated-document contract verifies the exact complete public surface"
)]
fn openapi_generation_is_byte_identical_and_contains_only_real_operations() {
    let first = openapi::canonical_json().unwrap();
    let second = openapi::canonical_json().unwrap();

    assert_eq!(first.as_bytes(), second.as_bytes());
    assert!(first.ends_with('\n'));
    assert!(!first.ends_with("\n\n"));

    let document: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(document["openapi"], "3.1.0");
    let paths = document["paths"].as_object().unwrap();
    assert_eq!(
        paths.keys().cloned().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "/api/v1/admin/configuration".to_owned(),
            "/api/v1/organizations/{organization_id}/secrets".to_owned(),
            "/api/v1/organizations/{organization_id}/secrets/{secret_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions".to_owned(),
            "/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/secrets".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}".to_owned(),
            "/api/v1/admin/organizations".to_owned(),
            "/api/v1/admin/organizations/{organization_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/credentials/codex".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/credentials/codex/test".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/members".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/members/{membership_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/reactivate".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/suspend".to_owned(),
            "/api/v1/admin/users/{user_id}".to_owned(),
            "/api/v1/admin/users/{user_id}/reactivate".to_owned(),
            "/api/v1/admin/users/{user_id}/suspend".to_owned(),
            "/api/v1/auth/csrf-token".to_owned(),
            "/api/v1/auth/github/authorizations".to_owned(),
            "/api/v1/auth/github/callback".to_owned(),
            "/api/v1/auth/github/completion".to_owned(),
            "/api/v1/auth/logout".to_owned(),
            "/api/v1/me".to_owned(),
            "/api/v1/me/organizations".to_owned(),
            "/api/v1/organizations/{organization_id}/projects".to_owned(),
            "/api/v1/organizations/{organization_id}/credentials/codex".to_owned(),
            "/api/v1/organizations/{organization_id}/credentials/codex/test".to_owned(),
            "/api/v1/organizations/{organization_id}/credentials/codex/device-attempts".to_owned(),
            "/api/v1/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/codex-health".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/provider-choices".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/state".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/settings".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/settings/history".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/recovery".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/restore".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/provider-choices".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/state".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings/history".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/recovery".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/restore".to_owned(),
            "/api/v1/organizations/{organization_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/members".to_owned(),
            "/api/v1/organizations/{organization_id}/members/{membership_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/plane".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/plane/{connection_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/plane".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}".to_owned(),
            "/api/v1/projects/{project_id}".to_owned(),
            "/api/v1/projects/{project_id}/roles".to_owned(),
            "/api/v1/projects/{project_id}/roles/{assignment_id}".to_owned(),
            "/api/v1/webhooks/github".to_owned(),
            "/api/v1/connections/github/callback".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/discoveries".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/discoveries/{discovery_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/{connection_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/{connection_id}/repositories".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/{connection_id}/authorizations".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/{connection_id}/checks".to_owned(),
            "/api/v1/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/discoveries".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/discoveries/{discovery_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/repositories".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/authorizations".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/checks".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}".to_owned(),
            "/webhooks/plane/{locator}".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/setup".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/projects/{project_id}/setup/webhook".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/webhook".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/details".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/events".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/details/events".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/events".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/stream".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/stream".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/details/stream".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/cancel".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/merge".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/start".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/continue".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/steer".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/retry".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/restart".to_owned(),
            "/api/v1/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/cancel".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/start".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/continue".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/steer".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/retry".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/restart".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/merge".to_owned(),
            "/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}".to_owned(),
            "/health/live".to_owned(),
            "/health/ready".to_owned(),
        ])
    );
    assert!(document["paths"].get("/api/v1").is_none());
    assert_eq!(
        document["paths"]["/api/v1/auth/github/callback"]["get"]["responses"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["303".to_owned()])
    );
    for operation in ["authorizations", "completion"] {
        let path = format!("/api/v1/auth/github/{operation}");
        let retry =
            &document["paths"][path.as_str()]["post"]["responses"]["429"]["headers"]["Retry-After"];
        assert_eq!(retry["schema"]["type"], "integer");
    }
    assert!(
        document["paths"]["/api/v1/auth/github/authorizations"]["post"]["responses"]
            .get("503")
            .is_some()
    );

    let logout_parameters = document["paths"]["/api/v1/auth/logout"]["post"]["parameters"]
        .as_array()
        .unwrap();
    assert_eq!(logout_parameters.len(), 1);
    let csrf = &logout_parameters[0];
    assert_eq!(csrf["name"], "X-CSRF-Token");
    assert_eq!(csrf["in"], "header");
    assert_eq!(csrf["required"], true);
    assert_eq!(csrf["schema"]["type"], "string");
    assert_eq!(csrf["schema"]["minLength"], 43);
    assert_eq!(csrf["schema"]["maxLength"], 43);
    assert_eq!(csrf["schema"]["pattern"], "^[A-Za-z0-9_-]{43}$");

    let create_parameters = document["paths"]["/api/v1/admin/organizations"]["post"]["parameters"]
        .as_array()
        .unwrap();
    assert!(
        create_parameters
            .iter()
            .any(|value| value["name"] == "Idempotency-Key")
    );
    assert!(
        create_parameters
            .iter()
            .any(|value| value["name"] == "X-CSRF-Token")
    );
    let transition_parameters = document["paths"]
        ["/api/v1/admin/organizations/{organization_id}/suspend"]["post"]["parameters"]
        .as_array()
        .unwrap();
    for required in ["If-Match", "X-CSRF-Token", "X-Linex-Admin-Reason"] {
        assert!(
            transition_parameters
                .iter()
                .any(|value| value["name"] == required)
        );
    }
    for status in ["400", "401", "403", "409", "412", "428", "503"] {
        assert!(
            document["paths"]
                ["/api/v1/admin/organizations/{organization_id}/suspend"]["post"]
                ["responses"]
                .get(status)
                .is_some(),
            "missing suspension response {status}"
        );
    }
    let role_create_parameters =
        document["paths"]["/api/v1/projects/{project_id}/roles"]["post"]["parameters"]
            .as_array()
            .unwrap();
    for required in ["Idempotency-Key", "X-CSRF-Token"] {
        assert!(
            role_create_parameters
                .iter()
                .any(|value| value["name"] == required)
        );
    }
    let role_change_parameters = document["paths"]
        ["/api/v1/projects/{project_id}/roles/{assignment_id}"]["patch"]["parameters"]
        .as_array()
        .unwrap();
    for required in ["If-Match", "X-CSRF-Token"] {
        assert!(
            role_change_parameters
                .iter()
                .any(|value| value["name"] == required)
        );
    }
    let admin_role_create_parameters = document["paths"]
        ["/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles"]["post"]
        ["parameters"]
        .as_array()
        .unwrap();
    for required in ["Idempotency-Key", "X-CSRF-Token", "X-Linex-Admin-Reason"] {
        assert!(
            admin_role_create_parameters
                .iter()
                .any(|value| value["name"] == required)
        );
    }
    assert_eq!(
        document["components"]["schemas"]["AdminConfigurationResponse"]["required"],
        serde_json::json!([
            "platform_admin_allowlist_fingerprint",
            "platform_admin_count"
        ])
    );
    let viewer_project = &document["components"]["schemas"]["ViewerProjectResponse"];
    assert_eq!(
        viewer_project["required"],
        serde_json::json!(["id", "display_name", "state", "revision", "created_at"])
    );
    assert_eq!(
        viewer_project["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(
            ["created_at", "id", "display_name", "state", "revision"].map(str::to_owned)
        )
    );

    let mut operation_ids = BTreeSet::new();
    for path in paths.values() {
        for operation in path.as_object().unwrap().values() {
            let operation_id = operation["operationId"].as_str().unwrap();
            assert!(operation_ids.insert(operation_id));
            for response in operation["responses"].as_object().unwrap().values() {
                assert_eq!(
                    response["headers"]["X-Request-ID"]["schema"]["type"],
                    "string"
                );
            }
        }
    }

    assert!(
        document["components"]["schemas"]
            .get("ApiErrorEnvelope")
            .is_some()
    );
    assert_eq!(
        document["components"]["schemas"]["ApiErrorBody"]["properties"]["code"]["type"],
        "string"
    );
    assert!(
        document["components"]["schemas"]
            .get("ErrorCodeDto")
            .is_none()
    );
    assert!(!first.contains("LINEX_TEST_SECRET"));
}

#[test]
fn plane_contract_is_write_only_query_scoped_and_conditionally_mutated() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    assert_eq!(
        document["components"]["schemas"]["CreatePlaneConnectionRequest"]["properties"]["api_key"]
            ["writeOnly"],
        true
    );
    for schema in ["PlaneConnectionResponse", "PlaneOperationResponse"] {
        for forbidden in ["api_key", "ciphertext", "nonce", "key_version"] {
            assert!(
                document["components"]["schemas"][schema]["properties"]
                    .get(forbidden)
                    .is_none()
            );
        }
    }
    for prefix in [
        "/api/v1/organizations/{organization_id}/connections/plane",
        "/api/v1/admin/organizations/{organization_id}/connections/plane",
    ] {
        let query = document["paths"][prefix]["get"]["parameters"]
            .as_array()
            .unwrap();
        for name in ["cursor", "limit"] {
            assert!(
                query
                    .iter()
                    .any(|p| p["name"] == name && p["in"] == "query")
            );
        }
        let operation = format!("{prefix}/{{connection_id}}/operations");
        let headers = document["paths"][&operation]["post"]["parameters"]
            .as_array()
            .unwrap();
        for name in ["If-Match", "Idempotency-Key", "X-CSRF-Token"] {
            assert!(
                headers
                    .iter()
                    .any(|p| p["name"] == name && p["in"] == "header")
            );
        }
        assert!(
            document["paths"][&operation]["post"]["responses"]
                .get("202")
                .is_some()
        );
        if prefix.contains("/admin/") {
            assert!(headers.iter().any(|p| p["name"] == "X-Linex-Admin-Reason"));
        }
    }
}

#[test]
fn github_contract_separates_signed_ingress_and_browser_authority_and_keeps_numeric_ids_exact() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let webhook = &document["paths"]["/api/v1/webhooks/github"]["post"];
    assert!(
        !webhook["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "X-CSRF-Token")
    );
    assert!(
        webhook["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "X-Hub-Signature-256")
    );
    let prefix = "/api/v1/organizations/{organization_id}/connections/github";
    assert_eq!(
        document["paths"][prefix]["post"]["requestBody"]["content"]["application/json"]["schema"]["$ref"],
        "#/components/schemas/ConnectGitInstallationRequest"
    );
    for path in [
        prefix.to_owned(),
        format!("{prefix}/discoveries"),
        format!("{prefix}/{{connection_id}}/authorizations"),
        format!("{prefix}/{{connection_id}}/checks"),
    ] {
        let operation = &document["paths"][&path]["post"];
        assert!(
            operation["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "X-CSRF-Token" && p["required"] == true)
        );
        assert!(
            operation["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "Idempotency-Key" && p["required"] == true)
        );
        let admin_path = path.replacen("/organizations/", "/admin/organizations/", 1);
        assert!(
            document["paths"][&admin_path]["post"]["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "X-Linex-Admin-Reason" && p["required"] == true)
        );
    }
    for (schema, field) in [
        ("GitConnectionResponse", "installation_id"),
        ("GitInstallationChoice", "installation_id"),
        ("GitRepositoryResponse", "id"),
        ("GitCheckRequest", "repository_id"),
    ] {
        assert_eq!(
            document["components"]["schemas"][schema]["properties"][field]["type"],
            "string"
        );
    }
    for schema in [
        "GitConnectionResponse",
        "GitInstallationChoice",
        "GitDiscoveryResponse",
        "GitRepositoryResponse",
        "GitOperationResponse",
    ] {
        for forbidden in [
            "token",
            "code",
            "ciphertext",
            "nonce",
            "key_version",
            "state_hash",
            "browser_binding_hash",
            "pkce_verifier",
        ] {
            assert!(
                document["components"]["schemas"][schema]["properties"]
                    .get(forbidden)
                    .is_none()
            );
        }
    }
}

#[test]
fn project_contract_has_scoped_choices_exact_ids_and_explicit_lifecycle_preconditions() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    assert!(
        document["components"]["schemas"]["EditProjectRequest"]["required"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("mappings"))
    );
    for prefix in [
        "/api/v1/organizations/{organization_id}/projects",
        "/api/v1/admin/organizations/{organization_id}/projects",
    ] {
        let create = &document["paths"][prefix]["post"]["parameters"];
        assert!(
            create
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "Idempotency-Key" && p["required"] == true)
        );
        for (suffix, method) in [
            ("/{project_id}", "patch"),
            ("/{project_id}", "delete"),
            ("/{project_id}/state", "post"),
            ("/{project_id}/restore", "post"),
        ] {
            let operation = &document["paths"][format!("{prefix}{suffix}")][method];
            let parameters = operation["parameters"].as_array().unwrap();
            for header in ["If-Match", "X-CSRF-Token"] {
                assert!(
                    parameters
                        .iter()
                        .any(|p| p["name"] == header && p["required"] == true)
                );
            }
            assert!(operation["responses"].get("412").is_some());
            assert!(operation["responses"].get("428").is_some());
        }
        let choices = &document["paths"][format!("{prefix}/{{project_id}}/provider-choices")]["get"]
            ["parameters"];
        assert!(
            choices
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "provider" && p["in"] == "query")
        );
        if prefix.contains("/admin/") {
            assert!(
                create
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == "X-Linex-Admin-Reason" && p["required"] == true)
            );
        }
    }
    assert_eq!(
        document["components"]["schemas"]["ProjectMappingsDto"]["properties"]["github_repository_id"]
            ["type"],
        "string"
    );
    assert_eq!(
        document["components"]["schemas"]["ProjectLifecycleDto"]["enum"],
        serde_json::json!(["draft", "enabled", "disabled", "deleting"])
    );
    for schema in [
        "RecoverableProjectResponse",
        "ProjectSummaryResponse",
        "ViewerProjectResponse",
    ] {
        let value = document["components"]["schemas"][schema]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(" ")
            .to_ascii_lowercase();
        for forbidden in [
            "ciphertext",
            "credential",
            "secret",
            "repository",
            "mappings",
            "prompt",
            "artifact",
        ] {
            assert!(!value.contains(forbidden), "{schema} contains {forbidden}");
        }
    }
}

#[test]
fn plane_automation_identity_is_an_additive_settings_field() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    for name in ["ProjectSettingsDto", "EffectiveProjectSettingsDto"] {
        let schema = &document["components"]["schemas"][name];
        assert_eq!(
            schema["properties"]["plane_automation_identity"]["type"],
            serde_json::json!(["string", "null"]),
        );
        assert!(
            !schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|field| field == "plane_automation_identity")
        );
    }
}

#[test]
fn settings_contract_has_complete_documents_safe_fields_and_conditional_history() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let schemas = &document["components"]["schemas"];
    let requested = &schemas["ProjectSettingsDto"];
    let required = requested["required"].as_array().unwrap();
    assert_eq!(
        required.len(),
        requested["properties"].as_object().unwrap().len() - 1
    );
    for field in [
        "trigger_label",
        "in_progress_state",
        "done_state",
        "target_branch",
        "workflow_files",
        "merge_method",
        "delete_merged_branch",
        "public_recursive_submodules",
        "machine",
        "codex_model",
        "reasoning_effort",
        "agent_instructions",
        "bootstrap",
        "app_start",
        "validation",
        "app_stop",
        "evidence_policy",
        "retention_days",
        "concurrency",
        "secrets",
    ] {
        assert!(
            required.contains(&serde_json::json!(field)),
            "missing required field {field}"
        );
    }
    assert_eq!(requested["additionalProperties"], false);
    assert!(
        schemas["ReplaceSettingsRequest"]["required"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("expected_settings_number"))
    );
    for schema in ["SecretReferenceDto", "SettingsRevisionResponse"] {
        let properties = schemas[schema]["properties"].as_object().unwrap();
        for forbidden in [
            "plaintext",
            "ciphertext",
            "token",
            "password",
            "secret_value",
        ] {
            assert!(!properties.contains_key(forbidden));
        }
    }
    for prefix in [
        "/api/v1/organizations/{organization_id}/projects/{project_id}",
        "/api/v1/admin/organizations/{organization_id}/projects/{project_id}",
    ] {
        let update = &document["paths"][format!("{prefix}/settings")]["patch"];
        for header in ["If-Match", "X-CSRF-Token"] {
            assert!(
                update["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == header && p["required"] == true)
            );
        }
        for status in ["400", "412", "422", "428"] {
            assert!(update["responses"].get(status).is_some());
        }
        assert!(
            update["responses"]["422"]["headers"]
                .get("X-Linex-Validation-Field")
                .is_some()
        );
        let history = &document["paths"][format!("{prefix}/settings/history")]["get"];
        for query in ["cursor", "limit"] {
            assert!(
                history["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == query && p["in"] == "query")
            );
        }
        if prefix.contains("/admin/") {
            assert!(
                update["parameters"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|p| p["name"] == "X-Linex-Admin-Reason" && p["required"] == true)
            );
        }
    }
}

#[test]
fn task_stream_contracts_are_typed_and_operational_fields_exclude_source() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let paths = &document["paths"];
    let prefix = "/api/v1/organizations/{organization_id}/tasks/{task_id}";
    for (suffix, schema) in [
        ("stream", "TaskStreamData"),
        ("details/stream", "DeveloperTaskStreamData"),
    ] {
        let stream = &paths[format!("{prefix}/{suffix}")]["get"];
        assert!(
            stream["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry["in"] == "header" && entry["name"] == "Last-Event-ID")
        );
        assert_eq!(
            stream["responses"]["200"]["content"]["text/event-stream"]["schema"]["$ref"],
            format!("#/components/schemas/{schema}")
        );
    }

    let schemas = &document["components"]["schemas"];
    for name in ["TaskResponse", "TaskEventResponse"] {
        let properties = schemas[name]["properties"].as_object().unwrap();
        for name in [
            "instruction",
            "description",
            "actor_user_id",
            "author",
            "command_id",
            "snapshot",
            "result_id",
            "merge_head",
            "settings_revision_id",
        ] {
            assert!(
                !properties.contains_key(name),
                "unsafe operational property {name}"
            );
        }
    }
    assert!(
        schemas["DeveloperTaskResponse"]["properties"]
            .get("author")
            .is_some()
    );
    let admin = &paths["/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/cancel"]
        ["post"];
    assert!(
        admin["parameters"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["in"] == "header"
                && entry["name"] == "X-Linex-Admin-Reason"
                && entry["required"] == true)
    );
}

#[test]
fn commands_that_refresh_plane_report_the_connection_limit() {
    let document: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let paths = &document["paths"];
    for audience in ["", "/admin"] {
        for action in [
            "start", "continue", "steer", "retry", "restart", "cancel", "merge",
        ] {
            let route = format!(
                "/api/v1{audience}/organizations/{{organization_id}}/tasks/{{task_id}}/commands/{action}"
            );
            let responses = &paths[route]["post"]["responses"];
            if matches!(action, "cancel" | "merge") {
                assert!(responses.get("429").is_none());
            } else {
                let limited = &responses["429"];
                assert_eq!(
                    limited["headers"]["Retry-After"]["schema"]["type"],
                    "string"
                );
                assert_eq!(
                    limited["content"]["application/json"]["schema"]["$ref"],
                    "#/components/schemas/ApiErrorEnvelope"
                );
            }
        }
    }
}

#[test]
fn secret_values_are_write_only_in_generated_operations() {
    let contract: Value = serde_json::from_str(&openapi::canonical_json().unwrap()).unwrap();
    let schemas = &contract["components"]["schemas"];
    let inputs = schemas["SecretValueInput"]["oneOf"].as_array().unwrap();
    for field in ["username", "password", "value"] {
        let field = inputs
            .iter()
            .find_map(|input| input["properties"].get(field))
            .unwrap();
        assert_eq!(field["writeOnly"], true);
    }
    for schema in [
        "OrganizationSecretResponse",
        "ProjectSecretGrantResponse",
        "SecretVersionResponse",
        "RegistryCredentialTestResponse",
    ] {
        for field in [
            "username",
            "password",
            "value",
            "algorithm",
            "ciphertext",
            "nonce",
            "key_version",
        ] {
            assert!(schemas[schema]["properties"].get(field).is_none());
        }
    }
    let admin = &contract["paths"]["/api/v1/admin/organizations/{organization_id}/secrets"];
    for method in ["get", "post"] {
        assert!(
            admin[method]["parameters"]
                .as_array()
                .unwrap()
                .iter()
                .any(|field| {
                    field["name"] == "X-Linex-Admin-Reason" && field["required"] == true
                })
        );
    }
}
