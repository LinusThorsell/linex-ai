//! Reusable, test-only contracts. Adapters include this module from integration
//! tests and supply a `FixtureFactory` with protocol-specific setup controls.
#![allow(
    dead_code,
    reason = "each adapter selects its applicable contract suite"
)]

pub mod adversarial;
pub mod fake;
pub mod git_read;
pub mod git_setup;
pub mod suites;
pub mod ticket_setup;

use linex_application::ports::providers::*;
use linex_application::{
    AuthenticatedIdentity, AuthenticatedUserContext, MembershipAuthorization, PlatformAdminContext,
    PlatformScope, TenantContext, authorize_organization_member, authorize_platform_administrator,
};
use linex_domain::{
    CorrelationId, ExecutionId, GitHubUserId, MembershipId, OrganizationId, OrganizationRole,
    OrganizationState, ProjectId, ProviderConnectionId, TaskId, UserId, UtcTimestamp,
    VerifiedEmailStatus,
};
use std::collections::BTreeSet;

pub fn external(value: &str) -> ExternalId {
    ExternalId::new(value).unwrap()
}
pub fn text(value: &str) -> UntrustedText {
    UntrustedText::new(value).unwrap()
}
pub fn version(value: &str) -> VersionLabel {
    VersionLabel::new(value).unwrap()
}
pub fn timestamp() -> UtcTimestamp {
    "2026-09-10T00:00:00Z".parse().unwrap()
}

/// Independent fixture oracle; no expectation reads fake private state.
#[derive(Clone)]
pub struct FixtureData {
    pub contexts: Vec<TenantContext>,
    pub scopes: Vec<ResourceScope>,
    pub platform: ComputeContext,
    pub scoped_admin: PlatformAdminContext,
    pub selection: MachineSelection,
    pub invocation: InvocationScope,
    pub resource_ids: [ExternalId; 3],
    pub missing_id: ExternalId,
    pub ticket_requested_version: Option<VersionLabel>,
    pub ticket_observed_version: Option<VersionLabel>,
    pub ticket_label: ExternalId,
    pub git_requested_version: Option<VersionLabel>,
    pub git_observed_version: Option<VersionLabel>,
    pub git_default_ref: RefName,
    pub git_read_request_id: Option<ExternalId>,
    pub expected_head: CommitId,
    pub deduplication: EffectDeduplication,
}
impl FixtureData {
    pub fn synthetic() -> Self {
        let organization_ids: Vec<OrganizationId> = (1..=2)
            .map(|n| format!("01900000-0000-7000-8000-{n:012}").parse().unwrap())
            .collect();
        let contexts = organization_ids
            .iter()
            .enumerate()
            .map(|(n, org)| {
                let user_id: UserId = format!("01900000-0000-7001-8000-{:012}", n + 1)
                    .parse()
                    .unwrap();
                let authenticated = AuthenticatedUserContext::from_authenticated_session(
                    user_id,
                    CorrelationId::generate(),
                );
                authorize_organization_member(
                    authenticated,
                    *org,
                    MembershipAuthorization {
                        user_id,
                        organization_id: *org,
                        membership_id: MembershipId::generate(),
                        role: OrganizationRole::Owner,
                        organization_state: OrganizationState::Active,
                    },
                )
                .unwrap()
                .tenant_context()
            })
            .collect();
        let scopes: Vec<_> = (0..3)
            .map(|n| ResourceScope {
                organization_id: organization_ids[usize::from(n == 2)],
                connection_id: format!("01900000-0000-7002-8000-{:012}", n + 1)
                    .parse::<ProviderConnectionId>()
                    .unwrap(),
                namespace: external("same-namespace"),
            })
            .collect();
        let user_id = UserId::generate();
        let auth = AuthenticatedUserContext::from_authenticated_session(
            user_id,
            CorrelationId::generate(),
        );
        let identity = AuthenticatedIdentity {
            user_id,
            github_user_id: GitHubUserId::new(42).unwrap(),
            login: "synthetic".into(),
            display_name: None,
            verified_email_status: VerifiedEmailStatus::Available,
        };
        let admins = BTreeSet::from([42]);
        let platform =
            authorize_platform_administrator(auth, &identity, &admins, PlatformScope::Global)
                .unwrap();
        let scoped_admin = authorize_platform_administrator(
            auth,
            &identity,
            &admins,
            PlatformScope::Organization(organization_ids[0]),
        )
        .unwrap();
        Self {
            contexts,
            invocation: InvocationScope {
                provider: scopes[0].clone(),
                project_id: ProjectId::generate(),
                task_id: TaskId::generate(),
                execution_id: ExecutionId::generate(),
            },
            scopes,
            platform: ComputeContext::from_administrator(platform).unwrap(),
            scoped_admin,
            selection: MachineSelection {
                account: external("platform-account"),
                machine_type: external("machine-4"),
                location: external("location-a"),
                image: external("image-a"),
            },
            resource_ids: [external("a"), external("b"), external("c")],
            missing_id: external("missing-resource"),
            ticket_requested_version: None,
            ticket_observed_version: Some(version("synthetic-ticket-v1")),
            ticket_label: external("trigger"),
            git_requested_version: None,
            git_observed_version: None,
            git_default_ref: RefName::new("main").unwrap(),
            git_read_request_id: Some(external("synthetic-request")),
            expected_head: CommitId::new("0123456789abcdef0123456789abcdef01234567").unwrap(),
            deduplication: EffectDeduplication::Reconciled,
        }
    }
    pub fn resource(&self, scope: usize, id: &str) -> Resource {
        let id = match id {
            "a" => self.resource_ids[0].clone(),
            "b" => self.resource_ids[1].clone(),
            "c" => self.resource_ids[2].clone(),
            _ => self.missing_id.clone(),
        };
        Resource {
            scope: self.scopes[scope].clone(),
            id,
        }
    }
    pub fn context(&self, scope: usize) -> TenantContext {
        self.contexts[usize::from(scope == 2)]
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Fault {
    Reject(FailureKind),
    LoseResponse,
}

/// Controls are fixture setup, never a second service path. A live fixture
/// factory implements these through its HTTP/CLI/S3 stub or dedicated account.
pub trait FixtureControl {
    fn set_time(&self, now: UtcTimestamp);
    fn fail_next(&self, operation: Operation, fault: Fault);
    fn expire_continuations(&self);
    fn machine_availability(&self, available: bool);
    fn complete_machine(&self, resource: &ComputeResource);
    fn complete_agent(&self, scope: &InvocationScope, id: &ExternalId, outcome: AgentOutcome);
    fn ticket_observations(&self, resource: &Resource, observations: Vec<WorkItem>);
    fn collaboration_observations(&self, repository: &Resource, observations: Vec<Collaboration>);
}

pub struct Fixture<P, C> {
    pub port: P,
    pub control: C,
    pub data: FixtureData,
}
pub trait FixtureFactory {
    type Port;
    type Control: FixtureControl;
    fn fresh(&self) -> Fixture<Self::Port, Self::Control>;
}
