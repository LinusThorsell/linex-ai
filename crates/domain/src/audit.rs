//! Minimum final-format append-only audit vocabulary.

use crate::{AuditEventId, CorrelationId, OrganizationId, UserId, UtcTimestamp};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditScope {
    PlatformGlobal,
    PlatformOrganization(OrganizationId),
    Organization(OrganizationId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditAction {
    PlatformConfigurationRead,
    PlatformOrganizationsList,
    OrganizationCreate,
    OrganizationReadAsAdmin,
    OrganizationRename,
    OrganizationSuspend,
    OrganizationReactivate,
    OrganizationMembersListAsAdmin,
    MembershipAdd,
    MembershipRoleChange,
    MembershipRemove,
    UserReadAsAdmin,
    UserSuspend,
    UserReactivate,
}

impl AuditAction {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlatformConfigurationRead => "platform.configuration.read",
            Self::PlatformOrganizationsList => "platform.organizations.list",
            Self::OrganizationCreate => "organization.create",
            Self::OrganizationReadAsAdmin => "organization.read_as_admin",
            Self::OrganizationRename => "organization.rename",
            Self::OrganizationSuspend => "organization.suspend",
            Self::OrganizationReactivate => "organization.reactivate",
            Self::OrganizationMembersListAsAdmin => "organization.members.list_as_admin",
            Self::MembershipAdd => "membership.add",
            Self::MembershipRoleChange => "membership.role_change",
            Self::MembershipRemove => "membership.remove",
            Self::UserReadAsAdmin => "user.read_as_admin",
            Self::UserSuspend => "user.suspend",
            Self::UserReactivate => "user.reactivate",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AuditTargetType {
    ConfigurationCollection,
    OrganizationCollection,
    MembershipCollection,
    Organization,
    Membership,
    User,
}

impl AuditTargetType {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ConfigurationCollection => "configuration_collection",
            Self::OrganizationCollection => "organization_collection",
            Self::MembershipCollection => "membership_collection",
            Self::Organization => "organization",
            Self::Membership => "membership",
            Self::User => "user",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditState {
    pub lifecycle_state: Option<&'static str>,
    pub role: Option<&'static str>,
    pub revision: Option<i64>,
    pub result_count: Option<u32>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AuditEvent {
    pub id: AuditEventId,
    pub actor_user_id: UserId,
    pub scope: AuditScope,
    pub action: AuditAction,
    pub target_type: AuditTargetType,
    pub target_id: Option<uuid::Uuid>,
    pub before: Option<AuditState>,
    pub after: Option<AuditState>,
    pub reason: Option<String>,
    pub correlation_id: CorrelationId,
    pub occurred_at: UtcTimestamp,
}
