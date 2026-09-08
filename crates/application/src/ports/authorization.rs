//! Persistence boundary for current project authority and role administration.

use linex_domain::{
    AdministrativeReason, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision,
};

use crate::{
    AddProjectRoleCommand, AdminProjectAuthorityFacts, AuthenticatedUserContext,
    AuthorizationGrant, BoxFuture, DeveloperProjectProjection, ListProjectRoleAssignments,
    ManageProjectRoleAssignments, Page, PlatformAdminContext, ProjectAuthorityFacts,
    ProjectAuthorityFactsFactory, ProjectRoleAssignmentRecord, ProjectRoleCreation,
    ProjectRolePagePosition, TenancyFailure, ViewProjectOperationalStatus,
    ViewProjectSourceContent, ViewerProjectProjection,
};

pub trait ProjectAuthorizationRepository: Send + Sync {
    fn project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>>;

    /// Reloads all authority facts for a delayed high-impact effect.
    ///
    /// This is intentionally distinct from request-time authorization so an
    /// effect consumer cannot accidentally treat accepted historical evidence
    /// as current authority.
    fn recheck_project_authority<'a>(
        &'a self,
        authenticated: AuthenticatedUserContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<ProjectAuthorityFacts, TenancyFailure>>;
}

pub trait PlatformProjectAuthorizationRepository: Send + Sync {
    fn admin_project_authority<'a>(
        &'a self,
        admin: PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>>;

    /// Reloads project facts after the administrator has been authenticated
    /// and checked against the current numeric-ID allowlist again.
    fn recheck_admin_project_authority<'a>(
        &'a self,
        admin: PlatformAdminContext,
        project_id: ProjectId,
        factory: &'a ProjectAuthorityFactsFactory,
    ) -> BoxFuture<'a, Result<AdminProjectAuthorityFacts, TenancyFailure>>;
}

pub trait ProjectRoleRepository: Send + Sync {
    fn list_project_roles(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>>;

    fn add_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>>;

    fn change_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>>;

    fn remove_project_role(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub trait PlatformProjectRoleRepository: Send + Sync {
    fn list_project_roles_as_admin(
        &self,
        grant: AuthorizationGrant<ListProjectRoleAssignments>,
        reason: &AdministrativeReason,
        after: Option<ProjectRolePagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<ProjectRoleAssignmentRecord>, TenancyFailure>>;

    fn add_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        command: AddProjectRoleCommand,
    ) -> BoxFuture<'_, Result<ProjectRoleCreation, TenancyFailure>>;

    fn change_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
        role: ProjectRole,
    ) -> BoxFuture<'_, Result<ProjectRoleAssignmentRecord, TenancyFailure>>;

    fn remove_project_role_as_admin(
        &self,
        grant: AuthorizationGrant<ManageProjectRoleAssignments>,
        reason: &AdministrativeReason,
        assignment_id: ProjectRoleAssignmentId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub trait ProjectProjectionRepository: Send + Sync {
    fn viewer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectOperationalStatus>,
    ) -> BoxFuture<'_, Result<ViewerProjectProjection, TenancyFailure>>;

    fn developer_project(
        &self,
        grant: AuthorizationGrant<ViewProjectSourceContent>,
    ) -> BoxFuture<'_, Result<DeveloperProjectProjection, TenancyFailure>>;
}
