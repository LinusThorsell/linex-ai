//! Independent setup reads. Tokens stay in the provider adapter and are reduced
//! to Metadata/Contents read on exactly the selected repository.
use super::{
    CommitId, GitInstallationAccess, InstalledRepository, ProviderFailure, ProviderResult, RefName,
    Resource,
};
use crate::{BoxFuture, TenantContext, git_connections::PermissionRequirement};
use std::sync::Arc;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitSetupInspection {
    pub repository: InstalledRepository,
    pub permissions: Vec<PermissionRequirement>,
    pub reference: RefName,
    pub commit: CommitId,
    /// Complete observation of active repository/organization rulesets.
    /// Classic branch protection is not covered by this read-only permission.
    pub ruleset_signatures_required: bool,
}
pub trait GitSetupProvider: Send + Sync {
    fn inspect_setup<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        reference: Option<&'a RefName>,
    ) -> BoxFuture<'a, ProviderResult<GitSetupInspection>>;
}
pub trait GitSetupFactory: Send + Sync {
    /// # Errors
    /// Invalid platform configuration fails without returning credentials.
    fn create_setup(
        &self,
        access: Arc<dyn GitInstallationAccess>,
    ) -> Result<Arc<dyn GitSetupProvider>, ProviderFailure>;
}
