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

/// A cleanup batch bound accepted by both application policy and adapter SQL.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CleanupBatchSize(u16);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct InvalidCleanupBatchSize;

impl CleanupBatchSize {
    pub const MAXIMUM: u16 = 1_000;
    pub const STANDARD: Self = Self(Self::MAXIMUM);

    /// Validates the bounded cleanup work requested from an adapter.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidCleanupBatchSize`] for zero or a value above 1,000.
    pub const fn new(value: u16) -> Result<Self, InvalidCleanupBatchSize> {
        if value == 0 || value > Self::MAXIMUM {
            Err(InvalidCleanupBatchSize)
        } else {
            Ok(Self(value))
        }
    }

    #[must_use]
    pub const fn get(self) -> i32 {
        self.0 as i32
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum IdempotencyOperation {
    OrganizationCreate,
    MembershipAdd,
    ProjectRoleAddOwner,
    ProjectRoleAddAdministrator,
}

impl IdempotencyOperation {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OrganizationCreate => "organization.create",
            Self::MembershipAdd => "membership.add",
            Self::ProjectRoleAddOwner => "project_role.add.owner",
            Self::ProjectRoleAddAdministrator => "project_role.add.admin",
        }
    }
}

/// Stable facts read before and after the user row is locked during admission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EligibleUserFacts {
    pub id: UserId,
    pub github_login: String,
    pub display_name: Option<String>,
    pub state: UserState,
}

/// Admit exactly one stable, active account without revealing why other
/// candidates were rejected.
///
/// # Errors
///
/// Returns [`TenancyFailure::EligibleAccountNotFound`] unless both snapshots
/// contain the same sole active account and its locked state is active.
pub fn decide_email_admission(
    initial: &[EligibleUserFacts],
    locked_state: Option<UserState>,
    confirmed: &[EligibleUserFacts],
) -> Result<EligibleUserFacts, TenancyFailure> {
    let [initial] = initial else {
        return Err(TenancyFailure::EligibleAccountNotFound);
    };
    if locked_state != Some(UserState::Active) {
        return Err(TenancyFailure::EligibleAccountNotFound);
    }
    let [confirmed] = confirmed else {
        return Err(TenancyFailure::EligibleAccountNotFound);
    };
    if confirmed.id != initial.id || confirmed.state != UserState::Active {
        return Err(TenancyFailure::EligibleAccountNotFound);
    }
    Ok(confirmed.clone())
}

/// Enforce the operation-time project assignment rule formerly implemented by
/// a trigger. Suspended Member assignments remain stored but cannot be added or
/// changed while the account is suspended.
///
/// # Errors
///
/// Returns [`TenancyFailure::ProjectRoleNotAssignable`] for an Owner membership
/// and [`TenancyFailure::NotFound`] for a suspended target.
pub fn decide_project_role_assignment_target(
    membership_role: OrganizationRole,
    user_state: UserState,
) -> Result<(), TenancyFailure> {
    if membership_role != OrganizationRole::Member {
        return Err(TenancyFailure::ProjectRoleNotAssignable);
    }
    if user_state != UserState::Active {
        return Err(TenancyFailure::NotFound);
    }
    Ok(())
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MembershipMutationDecision {
    pub revoke_project_assignments: bool,
}

/// Decide a membership role change/removal while the caller holds the
/// organization and target membership locks and has counted Owners there.
///
/// # Errors
///
/// Returns [`TenancyFailure::InvalidTransition`] when the role is unchanged or
/// [`TenancyFailure::FinalOwnerRequired`] when the mutation would remove the
/// organization's sole Owner.
pub fn decide_membership_mutation(
    current_role: OrganizationRole,
    next_role: Option<OrganizationRole>,
    owner_count: u64,
) -> Result<MembershipMutationDecision, TenancyFailure> {
    if next_role == Some(current_role) {
        return Err(TenancyFailure::InvalidTransition);
    }
    if current_role == OrganizationRole::Owner
        && next_role != Some(OrganizationRole::Owner)
        && owner_count <= 1
    {
        return Err(TenancyFailure::FinalOwnerRequired);
    }
    Ok(MembershipMutationDecision {
        revoke_project_assignments: next_role.is_none()
            || (current_role == OrganizationRole::Member
                && next_role == Some(OrganizationRole::Owner)),
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn eligible(id: UserId, state: UserState) -> EligibleUserFacts {
        EligibleUserFacts {
            id,
            github_login: "octocat".to_owned(),
            display_name: Some("Octo Cat".to_owned()),
            state,
        }
    }

    #[test]
    fn cleanup_batch_size_rejects_zero_and_values_over_the_sql_bound() {
        assert_eq!(CleanupBatchSize::new(0), Err(InvalidCleanupBatchSize));
        assert_eq!(CleanupBatchSize::new(1).expect("one").get(), 1);
        assert_eq!(CleanupBatchSize::STANDARD.get(), 1_000);
        assert_eq!(CleanupBatchSize::new(1_001), Err(InvalidCleanupBatchSize));
    }

    #[test]
    fn email_admission_requires_one_stable_active_account() {
        let user = UserId::generate();
        let other = UserId::generate();
        let active = eligible(user, UserState::Active);
        assert_eq!(
            decide_email_admission(
                core::slice::from_ref(&active),
                Some(UserState::Active),
                core::slice::from_ref(&active),
            ),
            Ok(active.clone())
        );
        for result in [
            decide_email_admission(&[], Some(UserState::Active), &[]),
            decide_email_admission(
                &[active.clone(), eligible(other, UserState::Active)],
                Some(UserState::Active),
                core::slice::from_ref(&active),
            ),
            decide_email_admission(
                core::slice::from_ref(&active),
                Some(UserState::Suspended),
                core::slice::from_ref(&active),
            ),
            decide_email_admission(
                core::slice::from_ref(&active),
                Some(UserState::Active),
                &[eligible(other, UserState::Active)],
            ),
        ] {
            assert_eq!(result, Err(TenancyFailure::EligibleAccountNotFound));
        }
    }

    #[test]
    fn project_assignment_policy_requires_an_active_member() {
        assert_eq!(
            decide_project_role_assignment_target(OrganizationRole::Member, UserState::Active),
            Ok(())
        );
        assert_eq!(
            decide_project_role_assignment_target(OrganizationRole::Owner, UserState::Active),
            Err(TenancyFailure::ProjectRoleNotAssignable)
        );
        assert_eq!(
            decide_project_role_assignment_target(OrganizationRole::Member, UserState::Suspended),
            Err(TenancyFailure::NotFound)
        );
    }

    #[test]
    fn membership_policy_preserves_final_owner_and_assignment_cleanup() {
        assert_eq!(
            decide_membership_mutation(OrganizationRole::Owner, None, 1),
            Err(TenancyFailure::FinalOwnerRequired)
        );
        assert_eq!(
            decide_membership_mutation(OrganizationRole::Member, Some(OrganizationRole::Owner), 1,),
            Ok(MembershipMutationDecision {
                revoke_project_assignments: true,
            })
        );
        assert_eq!(
            decide_membership_mutation(OrganizationRole::Owner, Some(OrganizationRole::Member), 2,),
            Ok(MembershipMutationDecision {
                revoke_project_assignments: false,
            })
        );
    }
}
