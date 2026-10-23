use linex_application::ports::providers::*;

#[test]
fn provider_values_reject_invalid_bounds_without_reflecting_inputs() {
    for limit in [0, 101, 255] {
        assert!(PageLimit::new(limit).is_err());
    }
    assert_eq!(PageLimit::default().get(), 25);
    assert_eq!(PageLimit::new(100).unwrap().get(), 100);
    assert!(ExternalId::new("").is_err());
    assert!(ExternalId::new("x".repeat(257)).is_err());
    assert!(ExternalId::new("synthetic-canary\0").is_err());
    assert!(Continuation::new("x".repeat(1025)).is_err());
    assert!(UntrustedText::new("x".repeat(32_769)).is_err());
    assert!(VersionLabel::new("x".repeat(129)).is_err());
    assert!(RestrictedDiagnostic::new(vec![0; 65_537]).is_err());
    assert!(RestrictedDiagnostic::new(vec![0; 65_536]).is_ok());
    assert!(CommitId::new("abc123").is_err());
    assert!(CommitId::new("A".repeat(40)).is_err());
    assert!(CommitId::new("a".repeat(64)).is_ok());
    assert!(CommitId::new("a".repeat(40)).is_ok());
    assert!(
        !format!("{:?}", ExternalId::new("synthetic-canary\0").unwrap_err())
            .contains("synthetic-canary")
    );
}
