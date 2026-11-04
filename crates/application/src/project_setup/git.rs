//! Git setup policy: provider observations are validated before persistence.
use crate::{
    TenancyFailure,
    git_connections::{PermissionRequirement, missing_repository_permissions},
    ports::providers::{CommitId, GitSetupInspection, RefName, Resource},
};
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitSetupResult {
    pub reference: RefName,
    pub commit: CommitId,
    pub archived: bool,
    pub disabled: bool,
    pub missing_permissions: Vec<PermissionRequirement>,
    pub ruleset_signatures_required: bool,
}
impl GitSetupResult {
    #[must_use]
    pub fn ready(&self) -> bool {
        !self.archived
            && !self.disabled
            && self.missing_permissions.is_empty()
            && !self.ruleset_signatures_required
    }
}
/// # Errors
/// Foreign repositories and substituted branch names cannot qualify a project.
pub fn validate(
    resource: &Resource,
    configured: Option<&RefName>,
    workflow_edits: bool,
    observation: GitSetupInspection,
) -> Result<GitSetupResult, TenancyFailure> {
    if observation.repository.resource != *resource
        || configured.or(observation.repository.default_ref.as_ref())
            != Some(&observation.reference)
    {
        return Err(TenancyFailure::Forbidden);
    }
    Ok(GitSetupResult {
        reference: observation.reference,
        commit: observation.commit,
        archived: observation.repository.archived,
        disabled: observation.repository.disabled,
        missing_permissions: missing_repository_permissions(
            &observation.permissions,
            workflow_edits,
        ),
        ruleset_signatures_required: observation.ruleset_signatures_required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        git_connections::{APP_PERMISSIONS, RepositoryPermission},
        ports::providers::{ExternalId, InstalledRepository, ResourceScope, UntrustedText},
    };
    use linex_domain::{OrganizationId, ProviderConnectionId};
    fn observed() -> GitSetupInspection {
        GitSetupInspection {
            repository: InstalledRepository {
                resource: Resource {
                    scope: ResourceScope {
                        organization_id: OrganizationId::generate(),
                        connection_id: ProviderConnectionId::generate(),
                        namespace: ExternalId::new("123").unwrap(),
                    },
                    id: ExternalId::new("456").unwrap(),
                },
                default_ref: Some(RefName::new("main").unwrap()),
                display_name: UntrustedText::new("example/repository").unwrap(),
                archived: false,
                disabled: false,
            },
            reference: RefName::new("main").unwrap(),
            commit: CommitId::new("d".repeat(40)).unwrap(),
            permissions: APP_PERMISSIONS.to_vec(),
            ruleset_signatures_required: false,
        }
    }
    #[test]
    fn exact_identity_branch_and_conditional_permissions_qualify_only_real_observations() {
        let initial = observed();
        let resource = initial.repository.resource.clone();
        assert!(
            validate(&resource, None, false, initial.clone())
                .unwrap()
                .ready()
        );
        let mut no_workflows = initial.clone();
        no_workflows
            .permissions
            .retain(|p| p.permission != RepositoryPermission::Workflows);
        assert!(
            validate(&resource, None, false, no_workflows.clone())
                .unwrap()
                .ready()
        );
        assert!(
            !validate(&resource, None, true, no_workflows)
                .unwrap()
                .ready()
        );
        for permission in APP_PERMISSIONS
            .into_iter()
            .filter(|p| p.permission != RepositoryPermission::Workflows)
        {
            let mut missing = initial.clone();
            missing
                .permissions
                .retain(|p| p.permission != permission.permission);
            let result = validate(&resource, None, false, missing).unwrap();
            assert!(!result.ready());
            assert!(result.missing_permissions.contains(&permission));
        }
        for n in 0..3 {
            let mut blocked = initial.clone();
            match n {
                0 => blocked.repository.archived = true,
                1 => blocked.repository.disabled = true,
                _ => blocked.ruleset_signatures_required = true,
            }
            assert!(!validate(&resource, None, false, blocked).unwrap().ready());
        }
        let configured = RefName::new("release").unwrap();
        assert!(validate(&resource, Some(&configured), false, initial.clone()).is_err());
        let mut explicit = initial.clone();
        explicit.reference = configured.clone();
        assert!(
            validate(&resource, Some(&configured), false, explicit)
                .unwrap()
                .ready()
        );
        for n in 0..3 {
            let mut foreign = initial.clone();
            match n {
                0 => foreign.repository.resource.scope.organization_id = OrganizationId::generate(),
                1 => {
                    foreign.repository.resource.scope.connection_id =
                        ProviderConnectionId::generate();
                }
                _ => foreign.repository.resource.id = ExternalId::new("789").unwrap(),
            }
            assert!(validate(&resource, None, false, foreign).is_err());
        }
    }
}
