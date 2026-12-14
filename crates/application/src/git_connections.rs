//! Git installation policy. Routing identity is never connection authority.
//!
//! Endpoint spellings, request/response payloads and credentials stay in adapters.
pub mod discovery;
pub mod lifecycle;
pub mod service;
pub mod state;

use crate::{
    TenancyFailure,
    ports::providers::{InstallationSnapshot, InstalledRepository},
};

/// A read-only collaborator must not delegate the App's write authority to a
/// Linex organization. Retain only repositories the connecting actor administers.
/// # Errors
/// Refuses a complete snapshot with no administrable selected repository.
pub fn authorized_repository_selection(
    snapshot: &InstallationSnapshot,
) -> Result<Vec<InstalledRepository>, TenancyFailure> {
    let repositories: Vec<_> = snapshot
        .repositories
        .iter()
        .filter(|selection| selection.actor_can_administer)
        .map(|selection| selection.repository.clone())
        .collect();
    if repositories.is_empty() {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(repositories)
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RepositoryReadinessFailure {
    MissingPermissions(Vec<PermissionRequirement>),
    Archived,
    Disabled,
    Empty,
    InitializationUnknown,
}

/// Metadata health is read-only. Application policy evaluates installed grant
/// requirements without a provider write or project workflow implementation.
/// # Errors
/// Returns the exact safe readiness failure for this repository and grant.
pub fn repository_readiness(
    repository: &InstalledRepository,
    granted: &[PermissionRequirement],
    workflow_edits: bool,
    initialized: Option<bool>,
) -> Result<(), RepositoryReadinessFailure> {
    let missing = missing_repository_permissions(granted, workflow_edits);
    if !missing.is_empty() {
        return Err(RepositoryReadinessFailure::MissingPermissions(missing));
    }
    if repository.disabled {
        return Err(RepositoryReadinessFailure::Disabled);
    }
    if repository.archived {
        return Err(RepositoryReadinessFailure::Archived);
    }
    match initialized {
        Some(false) => return Err(RepositoryReadinessFailure::Empty),
        None => return Err(RepositoryReadinessFailure::InitializationUnknown),
        Some(true) => {}
    }
    if repository.default_ref.is_none() {
        return Err(RepositoryReadinessFailure::InitializationUnknown);
    }
    Ok(())
}

/// Permission categories used by repository operations, independent of transport.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum RepositoryPermission {
    Metadata,
    Contents,
    PullRequests,
    Issues,
    Checks,
    CommitStatuses,
    Actions,
    Workflows,
}
impl RepositoryPermission {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Metadata => "metadata",
            Self::Contents => "contents",
            Self::PullRequests => "pull_requests",
            Self::Issues => "issues",
            Self::Checks => "checks",
            Self::CommitStatuses => "commit_statuses",
            Self::Actions => "actions",
            Self::Workflows => "workflows",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PermissionLevel {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionRequirement {
    pub permission: RepositoryPermission,
    pub level: PermissionLevel,
}

/// The reviewed v1 App grant; token requests always reduce this grant further.
pub const APP_PERMISSIONS: [PermissionRequirement; 8] = [
    PermissionRequirement {
        permission: RepositoryPermission::Metadata,
        level: PermissionLevel::Read,
    },
    PermissionRequirement {
        permission: RepositoryPermission::Contents,
        level: PermissionLevel::Write,
    },
    PermissionRequirement {
        permission: RepositoryPermission::PullRequests,
        level: PermissionLevel::Write,
    },
    PermissionRequirement {
        permission: RepositoryPermission::Issues,
        level: PermissionLevel::Write,
    },
    PermissionRequirement {
        permission: RepositoryPermission::Checks,
        level: PermissionLevel::Read,
    },
    PermissionRequirement {
        permission: RepositoryPermission::CommitStatuses,
        level: PermissionLevel::Read,
    },
    PermissionRequirement {
        permission: RepositoryPermission::Actions,
        level: PermissionLevel::Read,
    },
    PermissionRequirement {
        permission: RepositoryPermission::Workflows,
        level: PermissionLevel::Write,
    },
];

/// M3.3's only installation-token operation. This is deliberately closed;
/// collaboration consumers add independently reviewed subsets in M8.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RepositoryAccessOperation {
    InspectMetadata,
    InspectSetup,
}

impl RepositoryAccessOperation {
    #[must_use]
    pub const fn permissions(self) -> &'static [PermissionRequirement] {
        match self {
            Self::InspectMetadata => &[PermissionRequirement {
                permission: RepositoryPermission::Metadata,
                level: PermissionLevel::Read,
            }],
            Self::InspectSetup => &[
                PermissionRequirement {
                    permission: RepositoryPermission::Metadata,
                    level: PermissionLevel::Read,
                },
                PermissionRequirement {
                    permission: RepositoryPermission::Contents,
                    level: PermissionLevel::Read,
                },
            ],
        }
    }
}

/// Required grant for future project readiness, without creating project policy
/// or performing a provider write. Workflow permission is conditional (§10.1).
#[must_use]
pub fn missing_repository_permissions(
    granted: &[PermissionRequirement],
    workflow_edits: bool,
) -> Vec<PermissionRequirement> {
    APP_PERMISSIONS
        .iter()
        .copied()
        .filter(|required| workflow_edits || required.permission != RepositoryPermission::Workflows)
        .filter(|required| {
            !granted.iter().any(|actual| {
                actual.permission == required.permission && actual.level >= required.level
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::providers::{
        ExternalId, RefName, RepositorySelection, Resource, ResourceScope, UntrustedText,
    };
    use linex_domain::{OrganizationId, ProviderConnectionId};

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
            display_name: UntrustedText::new("example/repo").unwrap(),
            archived: false,
            disabled: false,
        };
        InstallationSnapshot {
            scope,
            account_id: ExternalId::new("88").unwrap(),
            account_name: UntrustedText::new("example").unwrap(),
            permissions: APP_PERMISSIONS.to_vec(),
            repositories: vec![RepositorySelection {
                repository,
                actor_can_administer: false,
            }],
        }
    }

    #[test]
    fn readable_installations_do_not_delegate_app_write_authority() {
        let mut snapshot = snapshot();
        assert_eq!(
            authorized_repository_selection(&snapshot),
            Err(TenancyFailure::Forbidden)
        );
        let mut authorized = snapshot.repositories[0].clone();
        authorized.repository.resource.id = ExternalId::new("789").unwrap();
        authorized.actor_can_administer = true;
        snapshot.repositories.push(authorized.clone());
        assert_eq!(
            authorized_repository_selection(&snapshot).unwrap(),
            vec![authorized.repository]
        );
    }

    #[test]
    fn readiness_distinguishes_missing_grants_archived_disabled_and_empty_repositories() {
        let snapshot = snapshot();
        let mut repository = snapshot.repositories[0].repository.clone();
        assert_eq!(
            repository_readiness(&repository, &APP_PERMISSIONS, false, Some(true)),
            Ok(())
        );
        assert!(
            matches!(repository_readiness(&repository, &[], false, Some(true)), Err(RepositoryReadinessFailure::MissingPermissions(missing)) if missing.len() == 7)
        );
        repository.archived = true;
        assert_eq!(
            repository_readiness(&repository, &APP_PERMISSIONS, false, Some(true)),
            Err(RepositoryReadinessFailure::Archived)
        );
        repository.disabled = true;
        assert_eq!(
            repository_readiness(&repository, &APP_PERMISSIONS, false, Some(true)),
            Err(RepositoryReadinessFailure::Disabled)
        );
        repository.archived = false;
        repository.disabled = false;
        // GitHub can report main even with no commits.
        assert!(repository.default_ref.is_some());
        assert_eq!(
            repository_readiness(&repository, &APP_PERMISSIONS, false, None),
            Err(RepositoryReadinessFailure::InitializationUnknown)
        );
        assert_eq!(
            repository_readiness(&repository, &APP_PERMISSIONS, false, Some(false)),
            Err(RepositoryReadinessFailure::Empty)
        );
    }

    #[test]
    fn metadata_health_never_requests_repository_write_or_workflows() {
        assert_eq!(
            RepositoryAccessOperation::InspectMetadata.permissions(),
            &[PermissionRequirement {
                permission: RepositoryPermission::Metadata,
                level: PermissionLevel::Read,
            }]
        );
    }

    #[test]
    fn readiness_reports_each_missing_permission_at_its_required_level() {
        for permission in APP_PERMISSIONS {
            let mut actual = APP_PERMISSIONS.to_vec();
            actual.retain(|p| p.permission != permission.permission);
            assert_eq!(
                missing_repository_permissions(&actual, true),
                vec![permission]
            );
            if permission.level == PermissionLevel::Write {
                actual.push(PermissionRequirement {
                    level: PermissionLevel::Read,
                    ..permission
                });
                assert_eq!(
                    missing_repository_permissions(&actual, true),
                    vec![permission]
                );
            }
        }
        assert!(missing_repository_permissions(&APP_PERMISSIONS, true).is_empty());
    }

    #[test]
    fn workflows_are_required_only_when_project_explicitly_allows_edits() {
        let actual: Vec<_> = APP_PERMISSIONS
            .into_iter()
            .filter(|p| p.permission != RepositoryPermission::Workflows)
            .collect();
        assert!(missing_repository_permissions(&actual, false).is_empty());
        assert_eq!(
            missing_repository_permissions(&actual, true),
            vec![PermissionRequirement {
                permission: RepositoryPermission::Workflows,
                level: PermissionLevel::Write,
            }]
        );
    }
}
