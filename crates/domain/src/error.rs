//! Stable public-safe errors, separate from internal diagnostics.

use core::{fmt, str::FromStr};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer, de::Error as _, ser::SerializeStruct,
};
use thiserror::Error;

use crate::CorrelationId;

/// A stable public-safe error code.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ErrorCode {
    InvalidRequest,
    AuthenticationRequired,
    CsrfValidationFailed,
    Forbidden,
    TenantContextRequired,
    NotFound,
    RevisionConflict,
    InvalidTransition,
    ProjectNotReady,
    ProviderPermissionMissing,
    ProviderRateLimited,
    CredentialUnhealthy,
    SecretUnavailable,
    CapacityUnavailable,
    WorkerLost,
    ExecutionTimeout,
    ValidationFailed,
    PolicyViolation,
    SyncFailed,
    OAuthFlowInvalid,
    OAuthProviderDenied,
    OAuthEmailVerificationRequired,
    AccountSuspended,
    OAuthScopeInvalid,
    OAuthProviderUnavailable,
    RateLimited,
    MethodNotAllowed,
    ServiceUnavailable,
    InternalError,
    OrganizationSuspended,
    EligibleAccountNotFound,
    MembershipExists,
    FinalOwnerRequired,
    AdministratorLockoutPrevented,
    PreconditionRequired,
    IdempotencyKeyRequired,
    IdempotencyKeyReused,
    ProjectRoleAssignmentExists,
    ProjectRoleNotAssignable,
}

impl ErrorCode {
    /// Every stable code known to this version, in compatibility order.
    pub const ALL: [Self; 39] = [
        Self::InvalidRequest,
        Self::AuthenticationRequired,
        Self::CsrfValidationFailed,
        Self::Forbidden,
        Self::TenantContextRequired,
        Self::NotFound,
        Self::RevisionConflict,
        Self::InvalidTransition,
        Self::ProjectNotReady,
        Self::ProviderPermissionMissing,
        Self::ProviderRateLimited,
        Self::CredentialUnhealthy,
        Self::SecretUnavailable,
        Self::CapacityUnavailable,
        Self::WorkerLost,
        Self::ExecutionTimeout,
        Self::ValidationFailed,
        Self::PolicyViolation,
        Self::SyncFailed,
        Self::OAuthFlowInvalid,
        Self::OAuthProviderDenied,
        Self::OAuthEmailVerificationRequired,
        Self::AccountSuspended,
        Self::OAuthScopeInvalid,
        Self::OAuthProviderUnavailable,
        Self::RateLimited,
        Self::MethodNotAllowed,
        Self::ServiceUnavailable,
        Self::InternalError,
        Self::OrganizationSuspended,
        Self::EligibleAccountNotFound,
        Self::MembershipExists,
        Self::FinalOwnerRequired,
        Self::AdministratorLockoutPrevented,
        Self::PreconditionRequired,
        Self::IdempotencyKeyRequired,
        Self::IdempotencyKeyReused,
        Self::ProjectRoleAssignmentExists,
        Self::ProjectRoleNotAssignable,
    ];

    /// Returns the compatibility-stable serialized code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::InvalidRequest => "invalid_request",
            Self::AuthenticationRequired => "authentication_required",
            Self::CsrfValidationFailed => "csrf_validation_failed",
            Self::Forbidden => "forbidden",
            Self::TenantContextRequired => "tenant_context_required",
            Self::NotFound => "not_found",
            Self::RevisionConflict => "revision_conflict",
            Self::InvalidTransition => "invalid_transition",
            Self::ProjectNotReady => "project_not_ready",
            Self::ProviderPermissionMissing => "provider_permission_missing",
            Self::ProviderRateLimited => "provider_rate_limited",
            Self::CredentialUnhealthy => "credential_unhealthy",
            Self::SecretUnavailable => "secret_unavailable",
            Self::CapacityUnavailable => "capacity_unavailable",
            Self::WorkerLost => "worker_lost",
            Self::ExecutionTimeout => "execution_timeout",
            Self::ValidationFailed => "validation_failed",
            Self::PolicyViolation => "policy_violation",
            Self::SyncFailed => "sync_failed",
            Self::OAuthFlowInvalid => "oauth_flow_invalid",
            Self::OAuthProviderDenied => "oauth_provider_denied",
            Self::OAuthEmailVerificationRequired => "oauth_email_verification_required",
            Self::AccountSuspended => "account_suspended",
            Self::OAuthScopeInvalid => "oauth_scope_invalid",
            Self::OAuthProviderUnavailable => "oauth_provider_unavailable",
            Self::RateLimited => "rate_limited",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::ServiceUnavailable => "service_unavailable",
            Self::InternalError => "internal_error",
            Self::OrganizationSuspended => "organization_suspended",
            Self::EligibleAccountNotFound => "eligible_account_not_found",
            Self::MembershipExists => "membership_exists",
            Self::FinalOwnerRequired => "final_owner_required",
            Self::AdministratorLockoutPrevented => "administrator_lockout_prevented",
            Self::PreconditionRequired => "precondition_required",
            Self::IdempotencyKeyRequired => "idempotency_key_required",
            Self::IdempotencyKeyReused => "idempotency_key_reused",
            Self::ProjectRoleAssignmentExists => "project_role_assignment_exists",
            Self::ProjectRoleNotAssignable => "project_role_not_assignable",
        }
    }

    /// Returns an approved message that contains no diagnostic detail.
    #[must_use]
    pub const fn safe_message(self) -> &'static str {
        match self {
            Self::InvalidRequest => "The request is invalid.",
            Self::AuthenticationRequired => "Authentication is required.",
            Self::CsrfValidationFailed => "The browser request could not be validated.",
            Self::Forbidden => "This operation is not permitted.",
            Self::TenantContextRequired => "An organization context is required.",
            Self::NotFound => "The requested resource was not found.",
            Self::RevisionConflict => "The resource changed; reload and try again.",
            Self::InvalidTransition => "The requested state change is not valid.",
            Self::ProjectNotReady => "The project is not ready for this operation.",
            Self::ProviderPermissionMissing => "A required provider permission is missing.",
            Self::ProviderRateLimited => "A provider rate limit is preventing this operation.",
            Self::CredentialUnhealthy => "A required credential is not healthy.",
            Self::SecretUnavailable => "A required secret is unavailable.",
            Self::CapacityUnavailable => "Capacity is currently unavailable.",
            Self::WorkerLost => "The assigned worker is unavailable.",
            Self::ExecutionTimeout => "The execution timed out.",
            Self::ValidationFailed => "Validation did not pass.",
            Self::PolicyViolation => "The result violates an execution policy.",
            Self::SyncFailed => "External synchronization did not complete.",
            Self::OAuthFlowInvalid => "The sign-in request is invalid or has expired.",
            Self::OAuthProviderDenied => "GitHub sign-in was not completed.",
            Self::OAuthEmailVerificationRequired => {
                "GitHub requires a verified primary email before sign-in."
            }
            Self::AccountSuspended => "This account is suspended.",
            Self::OAuthScopeInvalid => "GitHub did not grant the required identity permissions.",
            Self::OAuthProviderUnavailable => "GitHub sign-in is temporarily unavailable.",
            Self::RateLimited => "Too many requests were received; try again later.",
            Self::MethodNotAllowed => "The request method is not allowed.",
            Self::ServiceUnavailable => "The service is temporarily unavailable.",
            Self::InternalError => "The operation could not be completed.",
            Self::OrganizationSuspended => "This organization is suspended.",
            Self::EligibleAccountNotFound => "An eligible existing account was not found.",
            Self::MembershipExists => "That account is already a member.",
            Self::FinalOwnerRequired => "The organization must retain at least one Owner.",
            Self::AdministratorLockoutPrevented => {
                "The operation would leave no usable Platform Administrator."
            }
            Self::PreconditionRequired => "A current resource revision is required.",
            Self::IdempotencyKeyRequired => "An idempotency key is required.",
            Self::IdempotencyKeyReused => {
                "The idempotency key was already used for a different request."
            }
            Self::ProjectRoleAssignmentExists => {
                "That membership already has a role in this project."
            }
            Self::ProjectRoleNotAssignable => {
                "That membership cannot receive an explicit project role."
            }
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for ErrorCode {
    type Err = UnknownErrorCode;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|code| code.as_str() == value)
            .ok_or(UnknownErrorCode)
    }
}

impl Serialize for ErrorCode {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for ErrorCode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = String::deserialize(deserializer)?;
        value.parse().map_err(D::Error::custom)
    }
}

/// An input did not match a stable public error code.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
#[error("unknown public error code")]
pub struct UnknownErrorCode;

/// A public-safe error projection with no internal source or diagnostic detail.
#[derive(Clone, Copy, Eq, Error, PartialEq)]
#[error("{code}: {message} (correlation {correlation_id})")]
pub struct PublicError {
    code: ErrorCode,
    correlation_id: CorrelationId,
    message: &'static str,
}

impl fmt::Debug for PublicError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("PublicError")
            .field("code", &self.code.as_str())
            .field("correlation_id", &self.correlation_id)
            .field("message", &self.message)
            .finish()
    }
}

impl PublicError {
    /// Creates the safe projection for a stable error code.
    #[must_use]
    pub const fn new(code: ErrorCode, correlation_id: CorrelationId) -> Self {
        Self {
            code,
            correlation_id,
            message: code.safe_message(),
        }
    }

    #[must_use]
    pub const fn code(self) -> ErrorCode {
        self.code
    }

    #[must_use]
    pub const fn correlation_id(self) -> CorrelationId {
        self.correlation_id
    }

    #[must_use]
    pub const fn message(self) -> &'static str {
        self.message
    }
}

impl Serialize for PublicError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("PublicError", 3)?;
        state.serialize_field("code", &self.code)?;
        state.serialize_field("message", self.message)?;
        state.serialize_field("correlation_id", &self.correlation_id)?;
        state.end()
    }
}
