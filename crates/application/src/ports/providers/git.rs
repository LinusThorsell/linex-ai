use super::{
    CommentRequest, EffectReceipt, ExternalId, ObservationIdentity, PageRequest, ProviderPage,
    ProviderResult, RefName, Resource, ResourceScope, UntrustedText,
};
use crate::{TenantContext, ports::BoxFuture};
use linex_domain::ProviderEffectId;

/// Object identity, not a branch name or an agent assertion. Supports SHA-1 and
/// SHA-256 Git repositories, preserving the exact lowercase object identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommitId(String);
impl CommitId {
    /// # Errors
    /// Rejects noncanonical or abbreviated object IDs.
    pub fn new(value: impl Into<String>) -> Result<Self, super::InvalidProviderValue> {
        let value = value.into();
        if ![40, 64].contains(&value.len())
            || !value
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(super::InvalidProviderValue);
        }
        Ok(Self(value))
    }
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Repository {
    pub resource: Resource,
    pub default_ref: RefName,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RemoteHead {
    pub repository: Resource,
    pub reference: RefName,
    pub commit: CommitId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Collaboration {
    pub repository: Resource,
    pub id: ExternalId,
    pub actor_id: ExternalId,
    pub body: UntrustedText,
    pub head: CommitId,
    pub identity: ObservationIdentity,
}

pub trait GitProvider: Send + Sync {
    fn list_repositories<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Repository>>>;
    fn read_repository<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<Repository>>;
    fn observe_head<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        reference: &'a RefName,
    ) -> BoxFuture<'a, ProviderResult<RemoteHead>>;
    fn post_comment(
        &self,
        context: TenantContext,
        request: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>>;
    fn observe_comment<'a>(
        &'a self,
        context: TenantContext,
        resource: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>>;
    fn list_collaboration<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Collaboration>>>;
}
