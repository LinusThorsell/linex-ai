//! Deterministic `OpenAPI` emission from Rust transport contracts.

use crate::http::github_connections::authorization::discovery::{
    GitDiscoveryResponse, GitInstallationChoice, StartGitDiscoveryRequest,
    StartGitDiscoveryResponse,
};
use crate::http::github_connections::{
    ConnectGitInstallationRequest, GitAuthorizationResponse, GitCheckRequest,
    GitConnectionPageResponse, GitConnectionResponse, GitOperationResponse, GitPermissionResponse,
    GitRepositoryPageResponse, GitRepositoryResponse, RefreshGitInstallationRequest,
};
use crate::http::plane_connections::{
    CreatePlaneConnectionRequest, PlaneConnectionPageResponse, PlaneConnectionResponse,
    PlaneDiscoveredProjectResponse, PlaneOperationKind, PlaneOperationResponse,
    RequestPlaneOperationRequest,
};
use crate::http::project_management::choices::{
    ProjectChoiceProvider, ProjectProviderChoicePageResponse, ProjectProviderChoiceResponse,
};
use crate::http::project_management::{
    ChangeProjectStateRequest, CreateProjectRequest, DeleteProjectRequest, EditProjectRequest,
    ProjectConfigurationResponse, ProjectLifecycleDto, ProjectMappingsDto, ProjectPageResponse,
    ProjectStateChange, ProjectSummaryResponse, RecoverableProjectResponse,
};
use utoipa::OpenApi;

use crate::http::{
    auth::{
        CreateGitHubAuthorizationRequest, CreateGitHubAuthorizationResponse, CsrfTokenResponse,
        CurrentUserResponse, LoginCompletionResponse, LoginCompletionStatus, LogoutRequest,
        OrganizationAccessDto, VerifiedEmailStatusDto,
    },
    error::{ApiErrorBody, ApiErrorEnvelope},
    health::{HealthResponse, HealthStatus},
    organizations::{
        AddMembershipRequest, AdminConfigurationResponse, AdminMembershipPageResponse,
        AdminMembershipResponse, ChangeMembershipRequest, CreateOrganizationRequest,
        CurrentOrganizationPageResponse, CurrentOrganizationResponse, MembershipPageResponse,
        MembershipResponse, OrganizationCreationResponse, OrganizationPageResponse,
        OrganizationResponse, OrganizationRoleDto, OrganizationStateDto, RenameOrganizationRequest,
        TransitionRequest, UserResponse, UserStateDto,
    },
    project_roles::{
        AddProjectRoleRequest, ChangeProjectRoleRequest, ProjectRoleAssignmentPageResponse,
        ProjectRoleAssignmentResponse, ProjectRoleDto,
    },
    projects::ViewerProjectResponse,
};

#[derive(OpenApi)]
#[openapi(
    info(
        title = "Linex Manager API",
        version = "1.0.0",
        description = "Versioned public Manager contract and operational health endpoints",
        license(name = "PolyForm Shield License 1.0.0", url = "https://polyformproject.org/licenses/shield/1.0.0/")
    ),
    paths(
        crate::http::health::liveness,
        crate::http::health::readiness,
        crate::http::auth::create_authorization,
        crate::http::auth::callback,
        crate::http::auth::consume_completion,
        crate::http::auth::me,
        crate::http::auth::csrf_token,
        crate::http::auth::logout
        ,crate::http::organizations::list_current_organizations
        ,crate::http::organizations::get_organization
        ,crate::http::organizations::rename_organization
        ,crate::http::organizations::list_members
        ,crate::http::organizations::add_member
        ,crate::http::organizations::change_member
        ,crate::http::organizations::remove_member
        ,crate::http::organizations::admin_configuration
        ,crate::http::organizations::list_admin_organizations
        ,crate::http::organizations::create_organization
        ,crate::http::organizations::get_admin_organization
        ,crate::http::organizations::rename_admin_organization
        ,crate::http::organizations::suspend_organization
        ,crate::http::organizations::reactivate_organization
        ,crate::http::organizations::list_admin_members
        ,crate::http::organizations::add_admin_member
        ,crate::http::organizations::change_admin_member
        ,crate::http::organizations::remove_admin_member
        ,crate::http::organizations::get_admin_user
        ,crate::http::organizations::suspend_user
        ,crate::http::organizations::reactivate_user
        ,crate::http::project_roles::list_project_roles
        ,crate::http::project_roles::add_project_role
        ,crate::http::project_roles::change_project_role
        ,crate::http::project_roles::remove_project_role
        ,crate::http::project_roles::list_admin_project_roles
        ,crate::http::project_roles::add_admin_project_role
        ,crate::http::project_roles::change_admin_project_role
        ,crate::http::project_roles::remove_admin_project_role
        ,crate::http::projects::get_project
        ,crate::http::github_lifecycle::delivery
        ,crate::http::github_connections::list
        ,crate::http::github_connections::read
        ,crate::http::github_connections::repositories
        ,crate::http::github_connections::remove
        ,crate::http::github_connections::request_check
        ,crate::http::github_connections::operation
        ,crate::http::github_connections::authorization::connect
        ,crate::http::github_connections::authorization::refresh
        ,crate::http::github_connections::authorization::callback
        ,crate::http::github_connections::authorization::discovery::start
        ,crate::http::github_connections::authorization::discovery::read
        ,crate::http::plane_connections::list_plane_connections
        ,crate::http::plane_connections::create_plane_connection
        ,crate::http::plane_connections::read_plane_connection
        ,crate::http::plane_connections::remove_plane_connection
        ,crate::http::plane_connections::request_plane_operation
        ,crate::http::plane_connections::read_plane_operation
        ,crate::http::secrets::list
        ,crate::http::secrets::create
        ,crate::http::secrets::replace
        ,crate::http::secrets::remove
        ,crate::http::secrets::versions
        ,crate::http::secrets::revoke_version
        ,crate::http::secrets::test_registry_credential
        ,crate::http::secrets::grants
        ,crate::http::secrets::grant
        ,crate::http::secrets::revoke_grant
        ,crate::http::codex_credentials::read
        ,crate::http::codex_credentials::connect_key
        ,crate::http::codex_credentials::remove
        ,crate::http::codex_credentials::test_credential
        ,crate::http::codex_credentials::start_device
        ,crate::http::codex_credentials::latest_attempt
        ,crate::http::codex_credentials::read_attempt
        ,crate::http::codex_credentials::project_health
        ,crate::http::project_management::list
        ,crate::http::project_management::create
        ,crate::http::project_management::read
        ,crate::http::project_management::edit
        ,crate::http::project_management::change_state
        ,crate::http::project_management::delete
        ,crate::http::project_management::recovery
        ,crate::http::project_management::restore
        ,crate::http::project_management::choices::list
        ,crate::http::project_settings::read
        ,crate::http::project_settings::replace
        ,crate::http::project_setup::read
        ,crate::http::project_setup::start
        ,crate::http::project_setup::operation
        ,crate::http::project_setup::replace_webhook
        ,crate::http::plane_webhook::delivery
        ,crate::http::project_settings::history
        ,crate::http::tasks::list
        ,crate::http::tasks::admin_list
        ,crate::http::tasks::detail
        ,crate::http::tasks::developer_detail
        ,crate::http::tasks::admin_detail
        ,crate::http::tasks::timeline
        ,crate::http::tasks::developer_timeline
        ,crate::http::tasks::admin_timeline
        ,crate::http::tasks::stream::viewer
        ,crate::http::tasks::stream::developer
        ,crate::http::tasks::stream::administrator
        ,crate::http::tasks::commands::cancel
        ,crate::http::tasks::commands::merge
        ,crate::http::tasks::commands::start
        ,crate::http::tasks::commands::continue_task
        ,crate::http::tasks::commands::steer
        ,crate::http::tasks::commands::retry
        ,crate::http::tasks::commands::restart
        ,crate::http::tasks::commands::operation
    ),
    components(schemas(
        ProjectChoiceProvider,ProjectProviderChoiceResponse,ProjectProviderChoicePageResponse,
        ProjectSummaryResponse,ProjectLifecycleDto,ProjectMappingsDto,ProjectConfigurationResponse,RecoverableProjectResponse,CreateProjectRequest,EditProjectRequest,ProjectStateChange,ChangeProjectStateRequest,DeleteProjectRequest,ProjectPageResponse,
        ApiErrorBody,
        ApiErrorEnvelope,
        HealthResponse,
        HealthStatus,
        CreateGitHubAuthorizationRequest,
        CreateGitHubAuthorizationResponse,
        LoginCompletionResponse,
        LoginCompletionStatus,
        CurrentUserResponse,
        CsrfTokenResponse,
        LogoutRequest,
        VerifiedEmailStatusDto,
        OrganizationAccessDto,
        OrganizationStateDto,
        OrganizationRoleDto,
        UserStateDto,
        OrganizationResponse,
        CurrentOrganizationResponse,
        MembershipResponse,
        AdminMembershipResponse,
        UserResponse,
        OrganizationPageResponse,
        CurrentOrganizationPageResponse,
        MembershipPageResponse,
        AdminMembershipPageResponse,
        RenameOrganizationRequest,
        AddMembershipRequest,
        ChangeMembershipRequest,
        CreateOrganizationRequest,
        TransitionRequest,
        OrganizationCreationResponse,
        AdminConfigurationResponse
        ,ProjectRoleDto
        ,ProjectRoleAssignmentResponse
        ,ProjectRoleAssignmentPageResponse
        ,AddProjectRoleRequest
        ,ChangeProjectRoleRequest
        ,ViewerProjectResponse
        ,PlaneConnectionResponse
        ,PlaneConnectionPageResponse
        ,PlaneOperationResponse
        ,PlaneDiscoveredProjectResponse
        ,CreatePlaneConnectionRequest
        ,RequestPlaneOperationRequest
        ,PlaneOperationKind
        ,GitConnectionResponse
        ,GitConnectionPageResponse
        ,GitRepositoryResponse
        ,GitRepositoryPageResponse
        ,GitPermissionResponse
        ,GitOperationResponse
        ,GitAuthorizationResponse
        ,GitDiscoveryResponse
        ,GitInstallationChoice
        ,StartGitDiscoveryRequest
        ,StartGitDiscoveryResponse
        ,ConnectGitInstallationRequest
        ,RefreshGitInstallationRequest
        ,GitCheckRequest
    )),
    tags(
        (name = "health", description = "Manager process and traffic-admission health"),
        (name = "authentication", description = "Browser-bound GitHub OAuth identity"),
        (name = "organizations", description = "Authenticated user organization selection"),
        (name = "memberships", description = "Organization membership management"),
        (name = "project-roles", description = "Organization Owner project-role administration"),
        (name = "projects", description = "Capability-scoped project projections"),
        (name = "platform-administration", description = "Durably audited platform administration")
    )
)]
struct ManagerApi;

/// Return canonical pretty JSON with LF and exactly one terminal newline.
///
/// # Errors
///
/// Returns a serialization error if the in-memory contract cannot be encoded.
pub fn canonical_json() -> Result<String, serde_json::Error> {
    let mut document = serde_json::to_value(ManagerApi::openapi())?;
    add_plane_administration_contract(&mut document);
    enrich_browser_contract(&mut document);
    let mut output = serde_json::to_string_pretty(&document)?;
    output.push('\n');
    Ok(output)
}

// The same implemented handlers are mounted under two statically selected
// authority paths. Derive both contracts from their Rust DTO/handler annotations.
fn add_plane_administration_contract(document: &mut serde_json::Value) {
    let Some(paths) = document
        .get_mut("paths")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    let originals = paths
        .iter()
        .filter(|(p, _)| {
            p.starts_with("/api/v1/organizations/")
                && (p.contains("/connections/plane")
                    || p.contains("/connections/github")
                    || p.contains("/credentials/codex")
                    || p.contains("/secrets")
                    || (p.contains("/projects") && !p.ends_with("/codex-health"))
                    || (p.contains("/tasks/{task_id}/")
                        && (p.contains("/commands/") || p.contains("/operations/"))))
        })
        .map(|(p, v)| (p.clone(), v.clone()))
        .collect::<Vec<_>>();
    for (path, mut item) in originals {
        if let Some(operations) = item.as_object_mut() {
            for operation in operations.values_mut() {
                if let Some(id) = operation
                    .get("operationId")
                    .and_then(serde_json::Value::as_str)
                {
                    operation["operationId"] = serde_json::json!(format!("admin_{id}"));
                }
                operation["tags"] = serde_json::json!(["platform-administration"]);
            }
        }
        paths.insert(
            path.replacen("/api/v1/organizations/", "/api/v1/admin/organizations/", 1),
            item,
        );
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one deterministic postprocessor applies shared browser and conditional-response contracts to generated operations"
)]
fn enrich_browser_contract(document: &mut serde_json::Value) {
    let Some(paths) = document
        .get_mut("paths")
        .and_then(serde_json::Value::as_object_mut)
    else {
        return;
    };
    for (path, path_item) in paths {
        let Some(operations) = path_item.as_object_mut() else {
            continue;
        };
        for (method, operation) in operations {
            if !matches!(method.as_str(), "get" | "post" | "patch" | "delete" | "put") {
                continue;
            }
            let tenancy_route = path == "/api/v1/me/organizations"
                || path.starts_with("/api/v1/organizations/")
                || path.starts_with("/api/v1/projects/")
                || path.starts_with("/api/v1/admin/");
            if tenancy_route {
                add_error_response(operation, "401", "Authentication is required");
                add_error_response(operation, "503", "Authoritative persistence is unavailable");
                if path != "/api/v1/me/organizations" {
                    add_error_response(
                        operation,
                        "403",
                        "Current authority does not permit this operation",
                    );
                }
                let has_path_identifier = path.contains('{');
                let is_list = method == "get"
                    && (path.ends_with("/organizations")
                        || path.ends_with("/members")
                        || path.ends_with("/roles")
                        || path.ends_with("/projects")
                        || path == "/api/v1/me/organizations");
                if has_path_identifier || is_list || method != "get" {
                    add_error_response(operation, "400", "The bounded request is invalid");
                }
                if has_path_identifier {
                    add_error_response(
                        operation,
                        "404",
                        "The resource is unavailable or not found",
                    );
                }
                let validates_domain_input = (method == "post"
                    && (path == "/api/v1/admin/organizations"
                        || path.ends_with("/members")
                        || path.ends_with("/roles")
                        || path.contains("/connections/github")
                        || path.contains("/projects")))
                    || ((method == "patch" || method == "delete")
                        && (path.ends_with("{organization_id}") || path.contains("/projects")));
                if validates_domain_input {
                    add_error_response(operation, "422", "The bounded domain value is invalid");
                }
                let conditional = matches!(method.as_str(), "patch" | "delete" | "put")
                    || (method == "post"
                        && (path.ends_with("/suspend")
                            || path.ends_with("/reactivate")
                            || path.ends_with("/state")
                            || path.ends_with("/restore")
                            || path.ends_with("/setup/operations")
                            || path.contains("/credentials/codex")
                            || path.contains("/connections/github")
                                && (path.ends_with("/checks")
                                    || path.ends_with("/authorizations"))));
                if conditional {
                    add_error_response(operation, "412", "The supplied revision is stale");
                    add_error_response(operation, "428", "A current revision is required");
                }
                let can_conflict = (method == "post"
                    && (path == "/api/v1/admin/organizations"
                        || path.ends_with("/members")
                        || path.ends_with("/roles")
                        || path.contains("/connections/github")
                        || path.contains("/credentials/codex")
                        || path.ends_with("/suspend")
                        || path.ends_with("/reactivate")
                        || path.contains("/projects")))
                    || ((method == "patch" || method == "delete")
                        && (path.contains("{membership_id}")
                            || path.contains("{assignment_id}")
                            || path.contains("/projects")));
                if can_conflict {
                    add_error_response(
                        operation,
                        "409",
                        "The requested transition conflicts with current state",
                    );
                }
            }
            if let Some(responses) = operation
                .get_mut("responses")
                .and_then(serde_json::Value::as_object_mut)
            {
                for response in responses.values_mut() {
                    let response = response
                        .as_object_mut()
                        .expect("generated responses are objects");
                    let headers = response
                        .entry("headers")
                        .or_insert_with(|| serde_json::json!({}))
                        .as_object_mut()
                        .expect("generated response headers are objects");
                    headers.entry("X-Request-ID").or_insert_with(|| {
                        serde_json::json!({
                            "description": "Authoritative UUIDv7 request correlation identifier",
                            "required": true,
                            "schema": {"type": "string", "format": "uuid"}
                        })
                    });
                }
            }

            let unsafe_method = matches!(method.as_str(), "post" | "patch" | "delete" | "put");
            if unsafe_method && (tenancy_route || path == "/api/v1/auth/logout") {
                add_header_parameter(
                    operation,
                    "X-CSRF-Token",
                    true,
                    43,
                    43,
                    Some("^[A-Za-z0-9_-]{43}$"),
                );
            }
            let conditional = matches!(method.as_str(), "patch" | "delete")
                || (method == "post"
                    && (path.ends_with("/suspend")
                        || path.ends_with("/reactivate")
                        || path.ends_with("/state")
                        || path.ends_with("/restore")
                        || path.contains("/tasks/") && path.contains("/commands/")
                        || path.contains("/credentials/codex")
                        || path.contains("/connections/github")
                            && (path.ends_with("/checks") || path.ends_with("/authorizations"))));
            if conditional {
                add_header_parameter(
                    operation,
                    "If-Match",
                    true,
                    7,
                    32,
                    Some("^\\\"rev-[1-9][0-9]*\\\"$"),
                );
            }
            let idempotent_create = method == "post"
                && (path == "/api/v1/admin/organizations"
                    || path.ends_with("/members")
                    || path.ends_with("/roles")
                    || path.ends_with("/projects")
                    || path.ends_with("/setup/operations")
                    || path.ends_with("/credentials/codex/device-attempts")
                    || path.contains("/tasks/") && path.contains("/commands/")
                    || path.contains("/connections/github"));
            if idempotent_create {
                add_header_parameter(
                    operation,
                    "Idempotency-Key",
                    true,
                    16,
                    128,
                    Some("^[A-Za-z0-9._~-]+$"),
                );
            }
            let reason_required = path.starts_with("/api/v1/admin/")
                && (path.contains("{organization_id}") || path.contains("{user_id}"));
            if reason_required {
                add_header_parameter(operation, "X-Linex-Admin-Reason", true, 1, 500, None);
            }
        }
    }
}

fn add_error_response(operation: &mut serde_json::Value, status: &str, description: &str) {
    let operation = operation
        .as_object_mut()
        .expect("generated operations are objects");
    let responses = operation
        .entry("responses")
        .or_insert_with(|| serde_json::json!({}))
        .as_object_mut()
        .expect("generated responses are objects");
    responses.entry(status.to_owned()).or_insert_with(|| {
        serde_json::json!({
            "description": description,
            "content": {
                "application/json": {
                    "schema": {"$ref": "#/components/schemas/ApiErrorEnvelope"}
                }
            }
        })
    });
}

fn add_header_parameter(
    operation: &mut serde_json::Value,
    name: &str,
    required: bool,
    minimum: usize,
    maximum: usize,
    pattern: Option<&str>,
) {
    let operation = operation
        .as_object_mut()
        .expect("generated operations are objects");
    let parameters = operation
        .entry("parameters")
        .or_insert_with(|| serde_json::json!([]))
        .as_array_mut()
        .expect("generated parameters are arrays");
    if parameters
        .iter()
        .any(|parameter| parameter.get("name").and_then(serde_json::Value::as_str) == Some(name))
    {
        return;
    }
    let mut schema = serde_json::json!({
        "type": "string",
        "minLength": minimum,
        "maxLength": maximum
    });
    if let Some(pattern) = pattern {
        schema["pattern"] = serde_json::Value::String(pattern.to_owned());
    }
    parameters.push(serde_json::json!({
        "name": name,
        "in": "header",
        "required": required,
        "schema": schema
    }));
}
