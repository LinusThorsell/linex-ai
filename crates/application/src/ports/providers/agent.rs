use super::{EffectReceipt, ExternalId, ProviderResult, ResourceScope, UntrustedText};
use crate::{TenantContext, ports::BoxFuture};
use linex_domain::{ExecutionId, ProjectId, ProviderEffectId, TaskId};

/// Routing for a previously authorized invocation; this does NOT implement the
/// worker generation/capability protocol or authorize a worker endpoint.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InvocationScope {
    pub provider: ResourceScope,
    pub project_id: ProjectId,
    pub task_id: TaskId,
    pub execution_id: ExecutionId,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentInvocation {
    pub scope: InvocationScope,
    pub effect_id: ProviderEffectId,
    pub input: UntrustedText,
    pub max_output_bytes: u32,
}

/// All fields are advisory claims. No conversion to validation, push, merge or
/// authoritative execution results exists. M7 owns the fuller structured schema.
///
/// ```compile_fail,E0308
/// use linex_application::ports::providers::{AgentClaims, RemoteHead};
/// fn observe_remote(_: RemoteHead) {}
/// fn promote_claim(claim: AgentClaims) { observe_remote(claim); }
/// ```
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentClaims {
    pub summary: UntrustedText,
    pub tests: UntrustedText,
    pub claimed_commit: Option<UntrustedText>,
    pub claimed_push: bool,
    pub claimed_merge: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AgentOutcome {
    Pending,
    Completed(AgentClaims),
    ProcessFailed { exit_code: Option<i32> },
    ProviderFailed(super::FailureKind),
    MalformedOutput,
    Canceled,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentObservation {
    pub invocation: EffectReceipt,
    pub outcome: AgentOutcome,
    pub diagnostic_id: Option<ExternalId>,
}

pub trait AgentProvider: Send + Sync {
    fn invoke(
        &self,
        context: TenantContext,
        invocation: AgentInvocation,
    ) -> BoxFuture<'_, ProviderResult<AgentObservation>>;
    fn observe<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a InvocationScope,
        invocation_id: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>>;
    fn cancel<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a InvocationScope,
        invocation_id: &'a ExternalId,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>>;
}
