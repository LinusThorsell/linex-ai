//! Authorization-plane-specific persistence boundaries for tenancy behavior.

use linex_domain::{
    AdministrativeReason, MembershipId, OrganizationId, OrganizationName, OrganizationRole,
    OrganizationState, Revision, UserId, UserState,
};

use crate::{
    AddMembershipCommand, AuthenticatedUserContext, BoxFuture, CreateOrganizationCommand,
    CurrentOrganizationRecord, MembershipAuthorization, MembershipCreation, MembershipPagePosition,
    MembershipRecord, OrganizationCreation, OrganizationMemberContext, OrganizationOwnerContext,
    OrganizationPagePosition, OrganizationRecord, Page, PlatformAdminContext, TenancyFailure,
    UserRecord,
};

pub trait UserSelfTenancyRepository: Send + Sync {
    fn membership_authorization(
        &self,
        authenticated: AuthenticatedUserContext,
        organization_id: OrganizationId,
    ) -> BoxFuture<'_, Result<MembershipAuthorization, TenancyFailure>>;

    fn list_current_organizations(
        &self,
        authenticated: AuthenticatedUserContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<CurrentOrganizationRecord>, TenancyFailure>>;
}

/// Ordinary tenant persistence has no platform-administration methods.
///
/// ```compile_fail,E0599
/// use linex_application::TenantOrganizationRepository;
/// fn cross_tenant(repository: &dyn TenantOrganizationRepository) {
///     repository.list_admin_organizations();
/// }
/// ```
pub trait TenantOrganizationRepository: Send + Sync {
    fn get_organization(
        &self,
        member: OrganizationMemberContext,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>>;

    fn list_members(
        &self,
        member: OrganizationMemberContext,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>>;

    fn rename_organization_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>>;

    fn add_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>>;

    fn change_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>>;

    fn remove_membership_as_owner(
        &self,
        owner: OrganizationOwnerContext,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}

pub trait PlatformGlobalAdministrationRepository: Send + Sync {
    fn audit_configuration_read(
        &self,
        admin: PlatformAdminContext,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;

    fn list_admin_organizations(
        &self,
        admin: PlatformAdminContext,
        after: Option<OrganizationPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<OrganizationRecord>, TenancyFailure>>;

    fn create_organization(
        &self,
        admin: PlatformAdminContext,
        command: CreateOrganizationCommand,
    ) -> BoxFuture<'_, Result<OrganizationCreation, TenancyFailure>>;

    fn get_admin_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>>;

    fn transition_user(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        user_id: UserId,
        expected: Revision,
        state: UserState,
        configured_admin_ids: &[i64],
    ) -> BoxFuture<'_, Result<UserRecord, TenancyFailure>>;
}

pub trait PlatformOrganizationAdministrationRepository: Send + Sync {
    fn get_admin_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>>;

    fn rename_organization_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        display_name: OrganizationName,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>>;

    fn transition_organization(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        expected: Revision,
        state: OrganizationState,
    ) -> BoxFuture<'_, Result<OrganizationRecord, TenancyFailure>>;

    fn list_admin_members(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        after: Option<MembershipPagePosition>,
        limit: u16,
    ) -> BoxFuture<'_, Result<Page<MembershipRecord>, TenancyFailure>>;

    fn add_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        command: AddMembershipCommand,
    ) -> BoxFuture<'_, Result<MembershipCreation, TenancyFailure>>;

    fn change_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
        role: OrganizationRole,
    ) -> BoxFuture<'_, Result<MembershipRecord, TenancyFailure>>;

    fn remove_membership_as_admin(
        &self,
        admin: PlatformAdminContext,
        reason: &AdministrativeReason,
        membership_id: MembershipId,
        expected: Revision,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>>;
}
