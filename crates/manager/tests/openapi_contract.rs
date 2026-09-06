use std::collections::BTreeSet;

use linex_manager::openapi;
use serde_json::Value;

#[test]
fn openapi_generation_is_byte_identical_and_contains_only_real_operations() {
    let first = openapi::canonical_json().unwrap();
    let second = openapi::canonical_json().unwrap();

    assert_eq!(first.as_bytes(), second.as_bytes());
    assert!(first.ends_with('\n'));
    assert!(!first.ends_with("\n\n"));

    let document: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(document["openapi"], "3.1.0");
    let paths = document["paths"].as_object().unwrap();
    assert_eq!(
        paths.keys().cloned().collect::<BTreeSet<_>>(),
        BTreeSet::from([
            "/api/v1/auth/github/authorizations".to_owned(),
            "/api/v1/auth/github/callback".to_owned(),
            "/api/v1/auth/github/completion".to_owned(),
            "/api/v1/me".to_owned(),
            "/health/live".to_owned(),
            "/health/ready".to_owned(),
        ])
    );
    assert!(document["paths"].get("/api/v1").is_none());
    assert_eq!(
        document["paths"]["/api/v1/auth/github/callback"]["get"]["responses"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect::<BTreeSet<_>>(),
        BTreeSet::from(["303".to_owned()])
    );
    for operation in ["authorizations", "completion"] {
        let path = format!("/api/v1/auth/github/{operation}");
        let retry =
            &document["paths"][path.as_str()]["post"]["responses"]["429"]["headers"]["Retry-After"];
        assert_eq!(retry["schema"]["type"], "integer");
    }

    let mut operation_ids = BTreeSet::new();
    for path in paths.values() {
        for operation in path.as_object().unwrap().values() {
            let operation_id = operation["operationId"].as_str().unwrap();
            assert!(operation_ids.insert(operation_id));
            for response in operation["responses"].as_object().unwrap().values() {
                assert_eq!(
                    response["headers"]["X-Request-ID"]["schema"]["type"],
                    "string"
                );
            }
        }
    }

    assert!(
        document["components"]["schemas"]
            .get("ApiErrorEnvelope")
            .is_some()
    );
    assert_eq!(
        document["components"]["schemas"]["ApiErrorBody"]["properties"]["code"]["type"],
        "string"
    );
    assert!(
        document["components"]["schemas"]
            .get("ErrorCodeDto")
            .is_none()
    );
    assert!(!first.contains("LINEX_TEST_SECRET"));
}
