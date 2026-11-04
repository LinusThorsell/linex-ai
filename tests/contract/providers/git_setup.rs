//! Applicable setup inspection contract, with adapter-owned independent oracles.
use linex_application::{
    TenantContext,
    git_connections::PermissionRequirement,
    ports::providers::{CommitId, GitSetupProvider, Operation, ProviderKind, RefName, Resource},
};
pub struct InspectionOracle {
    pub repository: Resource,
    pub reference: RefName,
    pub commit: CommitId,
    pub permissions: Vec<PermissionRequirement>,
    pub signatures_required: bool,
}
pub async fn inspection(
    provider: &impl GitSetupProvider,
    context: TenantContext,
    configured: Option<&RefName>,
    expected: &InspectionOracle,
) {
    let observed = provider
        .inspect_setup(context, &expected.repository, configured)
        .await
        .unwrap();
    assert_eq!(observed.metadata.provider, ProviderKind::Git);
    assert_eq!(observed.metadata.operation, Operation::GitSetupRead);
    assert_eq!(observed.value.repository.resource, expected.repository);
    assert_eq!(observed.value.reference, expected.reference);
    assert_eq!(observed.value.commit, expected.commit);
    assert_eq!(observed.value.permissions, expected.permissions);
    assert_eq!(
        observed.value.ruleset_signatures_required,
        expected.signatures_required
    );
}
