use super::*;
use crate::{
    AuthFailure,
    ports::providers::{InstalledRepository, RefName, RepositorySelection, UntrustedText},
};
use linex_domain::OrganizationId;

struct Random;
impl SecureRandom for Random {
    fn bytes(&self, count: usize) -> Result<ProtocolSecret, AuthFailure> {
        Ok(ProtocolSecret::new(vec![0; count]))
    }
}
fn snapshot() -> InstallationSnapshot {
    let scope = ResourceScope {
        organization_id: OrganizationId::generate(),
        connection_id: ProviderConnectionId::generate(),
        namespace: ExternalId::new("123").unwrap(),
    };
    let repository = InstalledRepository {
        resource: Resource {
            scope: scope.clone(),
            id: ExternalId::new("456").unwrap(),
        },
        default_ref: Some(RefName::new("main").unwrap()),
        display_name: UntrustedText::new("example/repository").unwrap(),
        archived: false,
        disabled: false,
    };
    InstallationSnapshot {
        scope,
        account_id: ExternalId::new("88").unwrap(),
        account_name: UntrustedText::new("example").unwrap(),
        permissions: super::super::APP_PERMISSIONS.to_vec(),
        repositories: vec![RepositorySelection {
            repository,
            actor_can_administer: true,
        }],
    }
}
fn observation(value: RepositoryInspection) -> Observation<RepositoryInspection> {
    Observation {
        value,
        metadata: *failure(FailureKind::Denied).metadata,
    }
}
#[test]
fn association_requires_exact_scope_independent_actor_authority_and_unique_identifiers() {
    let original = snapshot();
    let scope = original.scope.clone();
    let accepted = validate_snapshot(original.clone(), &scope).unwrap();
    assert_eq!(accepted.account_id(), 88);
    assert_eq!(accepted.repositories().len(), 1);
    let mut unowned = original.clone();
    unowned.repositories[0].actor_can_administer = false;
    assert!(matches!(
        validate_snapshot(unowned, &scope),
        Err(TenancyFailure::Forbidden)
    ));
    let mut foreign = original.clone();
    foreign.repositories[0]
        .repository
        .resource
        .scope
        .connection_id = ProviderConnectionId::generate();
    assert!(validate_snapshot(foreign, &scope).is_err());
    let mut duplicate = original.clone();
    duplicate
        .repositories
        .push(duplicate.repositories[0].clone());
    assert!(validate_snapshot(duplicate, &scope).is_err());
    let mut duplicate = original.clone();
    duplicate.permissions.push(duplicate.permissions[0]);
    assert!(validate_snapshot(duplicate, &scope).is_err());
    let mut malformed = original;
    malformed.account_id = ExternalId::new("088").unwrap();
    assert!(validate_snapshot(malformed, &scope).is_err());
}
#[test]
fn metadata_truth_cannot_substitute_another_repository_or_hide_missing_permissions() {
    let snapshot = snapshot();
    let repository = snapshot.repositories[0].repository.clone();
    let expected = repository.resource.clone();
    let inspection = RepositoryInspection {
        initialized: Some(true),
        repository,
        permissions: snapshot.permissions,
    };
    assert_eq!(
        check_outcome(Ok(observation(inspection.clone())), &expected, 1, &Random)
            .unwrap()
            .health,
        GitHealthCode::Ready
    );
    let mut foreign = inspection.clone();
    foreign.repository.resource.id = ExternalId::new("999").unwrap();
    let result = check_outcome(Ok(observation(foreign)), &expected, 1, &Random).unwrap();
    assert_eq!(result.health, GitHealthCode::InvalidResponse);
    assert!(result.repository.is_none());
    let mut missing = inspection;
    missing.permissions.clear();
    let result = check_outcome(Ok(observation(missing)), &expected, 1, &Random).unwrap();
    assert_eq!(result.health, GitHealthCode::PermissionMissing);
    assert_eq!(result.missing_permissions.len(), 7);
}
#[test]
fn denied_or_missing_authority_invalidates_only_the_checked_repository_and_limits_are_bounded() {
    let resource = snapshot().repositories.remove(0).repository.resource;
    for kind in [FailureKind::Denied, FailureKind::Missing] {
        let result = check_outcome(Err(failure(kind)), &resource, 1, &Random).unwrap();
        assert!(result.invalidate_repository);
        assert!(result.retry_seconds.is_none());
    }
    let result =
        check_outcome(Err(failure(FailureKind::Throttled)), &resource, 1, &Random).unwrap();
    assert_eq!(result.retry_seconds, Some(60));
    assert!(!result.invalidate_repository);
    let exhausted =
        check_outcome(Err(failure(FailureKind::Throttled)), &resource, 4, &Random).unwrap();
    assert!(exhausted.retry_seconds.is_none());
    assert_eq!(exhausted.health, GitHealthCode::RateLimited);
}

#[test]
fn configured_default_branch_does_not_establish_repository_initialization() {
    let snapshot = snapshot();
    let repository = snapshot.repositories[0].repository.clone();
    assert!(repository.default_ref.is_some());
    let expected = repository.resource.clone();
    for (initialized, health) in [
        (None, GitHealthCode::Unchecked),
        (Some(false), GitHealthCode::Empty),
        (Some(true), GitHealthCode::Ready),
    ] {
        let result = check_outcome(
            Ok(observation(RepositoryInspection {
                repository: repository.clone(),
                permissions: snapshot.permissions.clone(),
                initialized,
            })),
            &expected,
            1,
            &Random,
        )
        .unwrap();
        assert_eq!(result.health, health);
        assert_eq!(
            result.operation_state(),
            if initialized == Some(false) {
                crate::connections::ConnectionOperationState::Failed
            } else {
                crate::connections::ConnectionOperationState::Succeeded
            }
        );
    }
}
