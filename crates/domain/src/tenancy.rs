//! Provider-neutral organization, membership, lifecycle, and revision values.

use core::{fmt, num::NonZeroI64};

use thiserror::Error;
use unicode_normalization::UnicodeNormalization;

use crate::{OrganizationId, UserId, UtcTimestamp};

const MAX_ORGANIZATION_NAME_BYTES: usize = 120;
const MAX_ADMIN_REASON_BYTES: usize = 500;

/// A tenant value failed its bounded canonical contract.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum TenancyValidationError {
    #[error("organization name is invalid")]
    InvalidOrganizationName,
    #[error("resource revision is invalid")]
    InvalidRevision,
    #[error("administrative reason is invalid")]
    InvalidAdministrativeReason,
}

/// Normalized, mutable organization display metadata.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct OrganizationName(String);

impl OrganizationName {
    /// Trims and NFC-normalizes a bounded organization name.
    ///
    /// # Errors
    ///
    /// Returns [`TenancyValidationError::InvalidOrganizationName`] for an
    /// empty, control-bearing, or longer-than-120-byte normalized name.
    pub fn new(value: &str) -> Result<Self, TenancyValidationError> {
        let normalized = value.trim().nfc().collect::<String>();
        if normalized.is_empty()
            || normalized.len() > MAX_ORGANIZATION_NAME_BYTES
            || normalized.chars().any(char::is_control)
        {
            return Err(TenancyValidationError::InvalidOrganizationName);
        }
        Ok(Self(normalized))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Required safe reason for protected cross-tenant access and actions.
#[derive(Clone, Eq, PartialEq)]
#[repr(transparent)]
pub struct AdministrativeReason(String);

impl AdministrativeReason {
    /// Trims and NFC-normalizes a bounded administrative reason.
    ///
    /// # Errors
    ///
    /// Returns [`TenancyValidationError::InvalidAdministrativeReason`] for an
    /// empty, control-bearing, or longer-than-500-byte normalized reason.
    pub fn new(value: &str) -> Result<Self, TenancyValidationError> {
        let normalized = value.trim().nfc().collect::<String>();
        if normalized.is_empty()
            || normalized.len() > MAX_ADMIN_REASON_BYTES
            || normalized.chars().any(char::is_control)
        {
            return Err(TenancyValidationError::InvalidAdministrativeReason);
        }
        Ok(Self(normalized))
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for AdministrativeReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("AdministrativeReason(<redacted>)")
    }
}

/// Positive optimistic-concurrency revision.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
#[repr(transparent)]
pub struct Revision(NonZeroI64);

impl Revision {
    /// Constructs a strictly positive resource revision.
    ///
    /// # Errors
    ///
    /// Returns [`TenancyValidationError::InvalidRevision`] for zero or a
    /// negative revision.
    pub fn new(value: i64) -> Result<Self, TenancyValidationError> {
        NonZeroI64::new(value)
            .filter(|value| value.get() > 0)
            .map(Self)
            .ok_or(TenancyValidationError::InvalidRevision)
    }

    #[must_use]
    pub const fn get(self) -> i64 {
        self.0.get()
    }
}

/// User account lifecycle independent of memberships.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UserState {
    Active,
    Suspended,
}

impl UserState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
        }
    }
}

/// Organization lifecycle independent of global identity sessions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrganizationState {
    Active,
    Suspended,
}

impl OrganizationState {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Suspended => "suspended",
        }
    }
}

/// Organization-wide role. Project capabilities remain M2.4 scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OrganizationRole {
    Owner,
    Member,
}

/// Explicit project role for a Member. Owners use implicit authority.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProjectRole {
    Operator,
    Developer,
    Viewer,
}

impl ProjectRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Developer => "developer",
            Self::Viewer => "viewer",
        }
    }

    /// Returns whether this role includes the requested role's abilities.
    #[must_use]
    pub const fn includes(self, required: Self) -> bool {
        matches!(
            (self, required),
            (Self::Operator, _)
                | (Self::Developer, Self::Developer | Self::Viewer)
                | (Self::Viewer, Self::Viewer)
        )
    }
}

impl OrganizationRole {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Owner => "owner",
            Self::Member => "member",
        }
    }

    #[must_use]
    pub const fn is_owner(self) -> bool {
        matches!(self, Self::Owner)
    }
}

/// Organization aggregate projection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Organization {
    pub id: OrganizationId,
    pub display_name: OrganizationName,
    pub state: OrganizationState,
    pub revision: Revision,
    pub created_at: UtcTimestamp,
    pub updated_at: UtcTimestamp,
    pub created_by: UserId,
    pub suspended_at: Option<UtcTimestamp>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn organization_name_is_trimmed_normalized_and_bounded() {
        assert_eq!(
            OrganizationName::new("  Cafe\u{301}  ").unwrap().as_str(),
            "Café"
        );
        assert!(OrganizationName::new("").is_err());
        assert!(OrganizationName::new("bad\nname").is_err());
        assert!(OrganizationName::new(&"x".repeat(121)).is_err());
    }

    #[test]
    fn administrative_reason_is_redacted() {
        let reason = AdministrativeReason::new(" support investigation ").unwrap();
        assert_eq!(reason.as_str(), "support investigation");
        assert_eq!(format!("{reason:?}"), "AdministrativeReason(<redacted>)");
    }

    #[test]
    fn revisions_are_strictly_positive() {
        assert_eq!(Revision::new(1).unwrap().get(), 1);
        assert!(Revision::new(0).is_err());
        assert!(Revision::new(-1).is_err());
    }

    #[test]
    fn project_roles_are_hierarchical() {
        assert!(ProjectRole::Operator.includes(ProjectRole::Developer));
        assert!(ProjectRole::Operator.includes(ProjectRole::Viewer));
        assert!(ProjectRole::Developer.includes(ProjectRole::Viewer));
        assert!(!ProjectRole::Developer.includes(ProjectRole::Operator));
        assert!(!ProjectRole::Viewer.includes(ProjectRole::Developer));
    }
}
