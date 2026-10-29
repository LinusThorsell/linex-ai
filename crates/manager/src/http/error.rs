//! Stable public HTTP error projection.

use axum::{
    Json,
    http::{HeaderValue, StatusCode, header},
    response::{IntoResponse, Response},
};
use linex_application::DiagnosticError;
use linex_domain::{CorrelationId, ErrorCode, PublicError};
use serde::Serialize;
use utoipa::ToSchema;

/// Compatibility-stable public error codes known to this Manager version.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCodeDto {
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
    #[serde(rename = "oauth_flow_invalid")]
    OAuthFlowInvalid,
    #[serde(rename = "oauth_provider_denied")]
    OAuthProviderDenied,
    #[serde(rename = "oauth_email_verification_required")]
    OAuthEmailVerificationRequired,
    AccountSuspended,
    #[serde(rename = "oauth_scope_invalid")]
    OAuthScopeInvalid,
    #[serde(rename = "oauth_provider_unavailable")]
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

impl From<ErrorCode> for ErrorCodeDto {
    fn from(value: ErrorCode) -> Self {
        match value {
            ErrorCode::InvalidRequest => Self::InvalidRequest,
            ErrorCode::AuthenticationRequired => Self::AuthenticationRequired,
            ErrorCode::CsrfValidationFailed => Self::CsrfValidationFailed,
            ErrorCode::Forbidden => Self::Forbidden,
            ErrorCode::TenantContextRequired => Self::TenantContextRequired,
            ErrorCode::NotFound => Self::NotFound,
            ErrorCode::RevisionConflict => Self::RevisionConflict,
            ErrorCode::InvalidTransition => Self::InvalidTransition,
            ErrorCode::ProjectNotReady => Self::ProjectNotReady,
            ErrorCode::ProviderPermissionMissing => Self::ProviderPermissionMissing,
            ErrorCode::ProviderRateLimited => Self::ProviderRateLimited,
            ErrorCode::CredentialUnhealthy => Self::CredentialUnhealthy,
            ErrorCode::SecretUnavailable => Self::SecretUnavailable,
            ErrorCode::CapacityUnavailable => Self::CapacityUnavailable,
            ErrorCode::WorkerLost => Self::WorkerLost,
            ErrorCode::ExecutionTimeout => Self::ExecutionTimeout,
            ErrorCode::ValidationFailed => Self::ValidationFailed,
            ErrorCode::PolicyViolation => Self::PolicyViolation,
            ErrorCode::SyncFailed => Self::SyncFailed,
            ErrorCode::OAuthFlowInvalid => Self::OAuthFlowInvalid,
            ErrorCode::OAuthProviderDenied => Self::OAuthProviderDenied,
            ErrorCode::OAuthEmailVerificationRequired => Self::OAuthEmailVerificationRequired,
            ErrorCode::AccountSuspended => Self::AccountSuspended,
            ErrorCode::OAuthScopeInvalid => Self::OAuthScopeInvalid,
            ErrorCode::OAuthProviderUnavailable => Self::OAuthProviderUnavailable,
            ErrorCode::RateLimited => Self::RateLimited,
            ErrorCode::MethodNotAllowed => Self::MethodNotAllowed,
            ErrorCode::ServiceUnavailable => Self::ServiceUnavailable,
            ErrorCode::InternalError => Self::InternalError,
            ErrorCode::OrganizationSuspended => Self::OrganizationSuspended,
            ErrorCode::EligibleAccountNotFound => Self::EligibleAccountNotFound,
            ErrorCode::MembershipExists => Self::MembershipExists,
            ErrorCode::FinalOwnerRequired => Self::FinalOwnerRequired,
            ErrorCode::AdministratorLockoutPrevented => Self::AdministratorLockoutPrevented,
            ErrorCode::PreconditionRequired => Self::PreconditionRequired,
            ErrorCode::IdempotencyKeyRequired => Self::IdempotencyKeyRequired,
            ErrorCode::IdempotencyKeyReused => Self::IdempotencyKeyReused,
            ErrorCode::ProjectRoleAssignmentExists => Self::ProjectRoleAssignmentExists,
            ErrorCode::ProjectRoleNotAssignable => Self::ProjectRoleNotAssignable,
        }
    }
}

/// Safe inner public error payload.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
pub struct ApiErrorBody {
    #[schema(value_type = String, example = "not_found")]
    pub code: ErrorCodeDto,
    pub message: &'static str,
    #[schema(value_type = String, format = "uuid", example = "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9")]
    pub request_id: CorrelationId,
}

/// Stable nested public error envelope.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, ToSchema)]
pub struct ApiErrorEnvelope {
    pub error: ApiErrorBody,
}

/// Transport-owned error carrying only a safe public projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ApiError {
    public: PublicError,
    retry_after_seconds: Option<u32>,
    validation_field: Option<&'static str>,
}

impl ApiError {
    #[must_use]
    pub const fn new(code: ErrorCode, request_id: CorrelationId) -> Self {
        Self {
            public: PublicError::new(code, request_id),
            retry_after_seconds: None,
            validation_field: None,
        }
    }

    #[must_use]
    pub const fn with_retry_after(
        code: ErrorCode,
        request_id: CorrelationId,
        retry_after_seconds: u32,
    ) -> Self {
        Self {
            public: PublicError::new(code, request_id),
            retry_after_seconds: Some(retry_after_seconds),
            validation_field: None,
        }
    }

    /// A static field identifier supplements the unchanged safe error envelope.
    #[must_use]
    pub const fn with_validation_field(request_id: CorrelationId, field: &'static str) -> Self {
        Self {
            public: PublicError::new(ErrorCode::ValidationFailed, request_id),
            retry_after_seconds: None,
            validation_field: Some(field),
        }
    }

    #[must_use]
    pub const fn status(&self) -> StatusCode {
        match self.public.code() {
            ErrorCode::InvalidRequest
            | ErrorCode::OAuthFlowInvalid
            | ErrorCode::IdempotencyKeyRequired => StatusCode::BAD_REQUEST,
            ErrorCode::AuthenticationRequired | ErrorCode::OAuthProviderDenied => {
                StatusCode::UNAUTHORIZED
            }
            ErrorCode::Forbidden
            | ErrorCode::CsrfValidationFailed
            | ErrorCode::TenantContextRequired
            | ErrorCode::OAuthEmailVerificationRequired
            | ErrorCode::AccountSuspended
            | ErrorCode::OAuthScopeInvalid
            | ErrorCode::OrganizationSuspended => StatusCode::FORBIDDEN,
            ErrorCode::NotFound | ErrorCode::EligibleAccountNotFound => StatusCode::NOT_FOUND,
            ErrorCode::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            ErrorCode::RevisionConflict => StatusCode::PRECONDITION_FAILED,
            ErrorCode::PreconditionRequired => StatusCode::PRECONDITION_REQUIRED,
            ErrorCode::InvalidTransition
            | ErrorCode::ProjectNotReady
            | ErrorCode::MembershipExists
            | ErrorCode::FinalOwnerRequired
            | ErrorCode::AdministratorLockoutPrevented
            | ErrorCode::IdempotencyKeyReused
            | ErrorCode::ProjectRoleAssignmentExists => StatusCode::CONFLICT,
            ErrorCode::ProviderPermissionMissing
            | ErrorCode::ValidationFailed
            | ErrorCode::PolicyViolation
            | ErrorCode::ProjectRoleNotAssignable => StatusCode::UNPROCESSABLE_ENTITY,
            ErrorCode::ProviderRateLimited | ErrorCode::RateLimited => {
                StatusCode::TOO_MANY_REQUESTS
            }
            ErrorCode::CredentialUnhealthy
            | ErrorCode::SecretUnavailable
            | ErrorCode::CapacityUnavailable
            | ErrorCode::WorkerLost
            | ErrorCode::ServiceUnavailable => StatusCode::SERVICE_UNAVAILABLE,
            ErrorCode::ExecutionTimeout => StatusCode::GATEWAY_TIMEOUT,
            ErrorCode::SyncFailed | ErrorCode::OAuthProviderUnavailable => StatusCode::BAD_GATEWAY,
            ErrorCode::InternalError => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    #[must_use]
    pub fn envelope(self) -> ApiErrorEnvelope {
        ApiErrorEnvelope {
            error: ApiErrorBody {
                code: self.public.code().into(),
                message: self.public.message(),
                request_id: self.public.correlation_id(),
            },
        }
    }
}

impl From<DiagnosticError> for ApiError {
    fn from(value: DiagnosticError) -> Self {
        Self {
            public: value.into_public(),
            retry_after_seconds: None,
            validation_field: None,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        let retry_after_seconds = self.retry_after_seconds;
        let validation_field = self.validation_field;
        let mut response = (status, Json(self.envelope())).into_response();
        if let Some(field) = validation_field {
            response
                .headers_mut()
                .insert("X-Linex-Validation-Field", HeaderValue::from_static(field));
        }
        if status == StatusCode::TOO_MANY_REQUESTS
            && let Some(seconds) = retry_after_seconds
        {
            response.headers_mut().insert(
                header::RETRY_AFTER,
                HeaderValue::from_str(&seconds.to_string())
                    .expect("bounded numeric retry delay is an HTTP header value"),
            );
        }
        response
    }
}
