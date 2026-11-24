use super::{
    CommentRequest, EffectReceipt, ExternalId, ObservationIdentity, PageRequest, ProviderPage,
    ProviderResult, RefName, Resource, ResourceScope, UntrustedText,
};
use crate::{TenantContext, ports::BoxFuture};
use linex_domain::ProviderEffectId;
use std::num::NonZeroU64;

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

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReadyPublicationRequest {
    pub repository: Resource,
    pub branch: RefName,
    pub target: RefName,
    pub head: CommitId,
    pub effect_id: ProviderEffectId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedPullRequest {
    pub repository: Resource,
    pub branch: RefName,
    pub target: RefName,
    pub number: NonZeroU64,
    pub head: CommitId,
    pub ready: bool,
}

/// Trusted publication of an independently validated candidate. A mutation
/// receipt carries no proof of the branch, pull request or merge state.
pub trait GitPublicationProvider: Send + Sync {
    /// Rejection guarantees that no part of the publication was applied.
    /// A partial or possibly applied mutation has unknown certainty.
    fn publish_ready(
        &self,
        context: TenantContext,
        request: ReadyPublicationRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>>;

    /// Looks up an exact effect. A missing result cannot rule out a pending
    /// request that commits later.
    fn observe_publication<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<PublishedPullRequest>>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestApproval {
    pub reviewer: ExternalId,
    pub head: CommitId,
    pub eligible_human: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PullRequestMergeCheck {
    pub pull_request: PublishedPullRequest,
    pub approval: Option<PullRequestApproval>,
    pub checks_satisfied: bool,
    pub protections_satisfied: bool,
}

pub trait GitReviewProvider: Send + Sync {
    /// The current effective approval is independently resolved by the Git
    /// reader. Dismissed and superseded reviews cannot qualify.
    fn observe_merge_requirements<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        number: NonZeroU64,
    ) -> BoxFuture<'a, ProviderResult<PullRequestMergeCheck>>;
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MergePullRequestRequest {
    pub repository: Resource,
    pub number: NonZeroU64,
    pub expected_head: CommitId,
    pub expected_target: RefName,
    pub method: linex_domain::MergeMethod,
    pub effect_id: ProviderEffectId,
    pub fence: i64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ObservedMerge {
    pub repository: Resource,
    pub number: NonZeroU64,
    pub head: CommitId,
    pub target: RefName,
    pub receipt: EffectReceipt,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MergeEffectObservation {
    Applied(ObservedMerge),
    /// Independently confirmed non-application of the exact effect, with all
    /// earlier send fences permanently excluded from applying it later.
    Unapplied(MergePullRequestRequest),
    Unknown,
}

pub trait GitMergeProvider: GitReviewProvider {
    /// Applies only to the requested PR, head and target. A provider that can
    /// prove non-application must reject any send fence it has excluded.
    fn merge_pull_request(
        &self,
        context: TenantContext,
        request: MergePullRequestRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>>;

    fn observe_merge<'a>(
        &'a self,
        context: TenantContext,
        request: &'a MergePullRequestRequest,
    ) -> BoxFuture<'a, ProviderResult<MergeEffectObservation>>;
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
