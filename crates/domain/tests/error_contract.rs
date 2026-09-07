use core::str::FromStr;

use linex_domain::{CorrelationId, ErrorCode, PublicError, UnknownErrorCode};

const EXPECTED_CODES: [&str; 39] = [
    "invalid_request",
    "authentication_required",
    "csrf_validation_failed",
    "forbidden",
    "tenant_context_required",
    "not_found",
    "revision_conflict",
    "invalid_transition",
    "project_not_ready",
    "provider_permission_missing",
    "provider_rate_limited",
    "credential_unhealthy",
    "secret_unavailable",
    "capacity_unavailable",
    "worker_lost",
    "execution_timeout",
    "validation_failed",
    "policy_violation",
    "sync_failed",
    "oauth_flow_invalid",
    "oauth_provider_denied",
    "oauth_email_verification_required",
    "account_suspended",
    "oauth_scope_invalid",
    "oauth_provider_unavailable",
    "rate_limited",
    "method_not_allowed",
    "service_unavailable",
    "internal_error",
    "organization_suspended",
    "eligible_account_not_found",
    "membership_exists",
    "final_owner_required",
    "administrator_lockout_prevented",
    "precondition_required",
    "idempotency_key_required",
    "idempotency_key_reused",
    "project_role_assignment_exists",
    "project_role_not_assignable",
];

#[test]
fn initial_error_code_strings_are_exact_stable_and_round_trip() {
    assert_eq!(ErrorCode::ALL.map(ErrorCode::as_str), EXPECTED_CODES);

    for (code, expected) in ErrorCode::ALL.into_iter().zip(EXPECTED_CODES) {
        assert_eq!(code.to_string(), expected);
        assert_eq!(ErrorCode::from_str(expected), Ok(code));
        assert_eq!(
            serde_json::to_string(&code).expect("code serializes"),
            format!("\"{expected}\"")
        );
        assert_eq!(
            serde_json::from_str::<ErrorCode>(&format!("\"{expected}\""))
                .expect("known code deserializes"),
            code
        );
    }

    assert_eq!(
        ErrorCode::from_str("new_unknown_code"),
        Err(UnknownErrorCode)
    );
    assert!(serde_json::from_str::<ErrorCode>("\"new_unknown_code\"").is_err());
}

#[test]
fn public_error_serializes_only_stable_safe_fields() {
    let correlation_id = "01890e02-6c9b-7cc6-b5c6-11c0e09ea9a9"
        .parse::<CorrelationId>()
        .expect("fixture is canonical UUIDv7");
    let error = PublicError::new(ErrorCode::SecretUnavailable, correlation_id);
    let value = serde_json::to_value(error).expect("public error serializes");

    assert_eq!(value["code"], "secret_unavailable");
    assert_eq!(value["message"], "A required secret is unavailable.");
    assert_eq!(value["correlation_id"], correlation_id.to_string());
    assert_eq!(value.as_object().expect("object").len(), 3);
    assert_eq!(error.code(), ErrorCode::SecretUnavailable);
    assert_eq!(error.correlation_id(), correlation_id);
    assert_eq!(error.message(), ErrorCode::SecretUnavailable.safe_message());
}

#[test]
fn safe_messages_are_present_and_do_not_embed_runtime_context() {
    for code in ErrorCode::ALL {
        let message = code.safe_message();
        assert!(!message.is_empty());
        assert!(!message.contains('{'));
        assert!(!message.contains('}'));
    }
}
