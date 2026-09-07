//! Application-owned tenancy records, commands, and stable failures.

use linex_domain::{
    AdministrativeReason, MembershipId, NormalizedEmail, OrganizationId, OrganizationName,
    OrganizationRole, OrganizationState, ProjectId, ProjectRole, ProjectRoleAssignmentId, Revision,
    UserId, UserState, UtcTimestamp,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TenancyFailure {
    Forbidden,
    NotFound,
    OrganizationSuspended,
    EligibleAccountNotFound,
    MembershipExists,
    FinalOwnerRequired,
    AdministratorLockoutPrevented,
    RevisionConflict,
    InvalidTransition,
    IdempotencyKeyReused,
    Unavailable,
    Internal,
    ProjectRoleAssignmentExists,
    ProjectRoleNotAssignable,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRoleAssignmentRecord {
    pub id: ProjectRoleAssignmentId,
    pub organization_id: OrganizationId,
    pub project_id: ProjectId,
    pub organization_membership_id: MembershipId,
    pub user_id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub role: ProjectRole,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ProjectRolePagePosition {
    pub created_at: UtcTimestamp,
    pub id: ProjectRoleAssignmentId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AddProjectRoleCommand {
    pub assignment_id: ProjectRoleAssignmentId,
    pub membership_id: MembershipId,
    pub role: ProjectRole,
    pub idempotency: IdempotencyInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProjectRoleCreation {
    pub assignment: ProjectRoleAssignmentRecord,
    pub replayed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrganizationRecord {
    pub id: OrganizationId,
    pub display_name: String,
    pub state: OrganizationState,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
    pub created_by: UserId,
    pub suspended_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurrentOrganizationRecord {
    pub organization: OrganizationRecord,
    pub membership_id: MembershipId,
    pub role: OrganizationRole,
    pub membership_revision: Revision,
    pub membership_created_at: UtcTimestamp,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MembershipRecord {
    pub id: MembershipId,
    pub organization_id: OrganizationId,
    pub user_id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub role: OrganizationRole,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub user_state: UserState,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserRecord {
    pub id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub state: UserState,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
    pub suspended_at: Option<UtcTimestamp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Page<T> {
    pub items: Vec<T>,
    pub has_more: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OrganizationPagePosition {
    pub created_at: UtcTimestamp,
    pub id: OrganizationId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MembershipPagePosition {
    pub created_at: UtcTimestamp,
    pub id: MembershipId,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct IdempotencyInput {
    pub key_hash: [u8; 32],
    pub request_fingerprint: [u8; 32],
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateOrganizationCommand {
    pub organization_id: OrganizationId,
    pub display_name: OrganizationName,
    pub first_membership_id: MembershipId,
    pub first_owner_email: NormalizedEmail,
    pub idempotency: IdempotencyInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AddMembershipCommand {
    pub membership_id: MembershipId,
    pub email: NormalizedEmail,
    pub role: OrganizationRole,
    pub idempotency: IdempotencyInput,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OrganizationCreation {
    pub organization: OrganizationRecord,
    pub first_owner: MembershipRecord,
    pub replayed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MembershipCreation {
    pub membership: MembershipRecord,
    pub replayed: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AdminAccessReason(pub AdministrativeReason);

impl AdminAccessReason {
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}
