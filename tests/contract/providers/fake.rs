//! Behavioral adapters compiled only by integration tests. No environment/config
//! selector, network, clock reads, durable policy or product route exists here.
use super::*;
use linex_application::ports::BoxFuture;
use linex_domain::ProviderEffectId;
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    num::NonZeroU64,
    sync::{Arc, Mutex, MutexGuard},
};

#[derive(Clone, Default)]
pub struct FakeFactory;
impl FixtureFactory for FakeFactory {
    type Port = BehavioralProvider;
    type Control = Control;
    fn fresh(&self) -> Fixture<Self::Port, Self::Control> {
        Self::with_data(FixtureData::synthetic())
    }
}
impl FakeFactory {
    pub fn with_data(data: FixtureData) -> Fixture<BehavioralProvider, Control> {
        let state = Arc::new(Mutex::new(State::seed(&data)));
        Fixture {
            port: BehavioralProvider(state.clone()),
            control: Control(state),
            data,
        }
    }
}
#[derive(Clone)]
pub struct BehavioralProvider(Arc<Mutex<State>>);
#[derive(Clone)]
pub struct Control(Arc<Mutex<State>>);
impl BehavioralProvider {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
enum Binding {
    Tenant(ResourceScope),
    Compute(ExternalId),
    Agent(InvocationScope),
}
#[derive(Clone, Debug, Eq, PartialEq)]
enum EffectInput {
    Comment(CommentRequest),
    Create(MachineSelection),
    DeleteMachine(ComputeResource),
    Invoke(AgentInvocation),
    Cancel(ExternalId),
    Publish(ReadyPublicationRequest),
    Merge(MergePullRequestRequest),
    Put(PutObject),
    DeleteObject(ObjectKey),
}
struct Cursor {
    binding: ResourceScope,
    resource: Option<ExternalId>,
    operation: Operation,
    offset: usize,
    epoch: u64,
    limit: PageLimit,
}
struct State {
    now: UtcTimestamp,
    tickets: BTreeMap<Resource, WorkItem>,
    ticket_reads: BTreeMap<Resource, VecDeque<WorkItem>>,
    repositories: BTreeMap<Resource, Repository>,
    branches: BTreeMap<(Resource, RefName), CommitId>,
    publications: HashMap<(Resource, ProviderEffectId), PublishedPullRequest>,
    delay_publication: bool,
    pending_publication: Option<ReadyPublicationRequest>,
    merge_requirements: HashMap<(Resource, NonZeroU64), MergeRequirements>,
    merges: HashMap<(Resource, NonZeroU64, ProviderEffectId), ObservedMerge>,
    merge_fences: HashMap<(Resource, NonZeroU64, ProviderEffectId), i64>,
    next_head_observation: Option<CommitId>,
    next_pr_head_observation: Option<CommitId>,
    collaboration: BTreeMap<Resource, Vec<Collaboration>>,
    head: CommitId,
    ticket_requested_version: Option<VersionLabel>,
    ticket_observed_version: Option<VersionLabel>,
    git_requested_version: Option<VersionLabel>,
    git_observed_version: Option<VersionLabel>,
    git_read_request_id: Option<ExternalId>,
    deduplication: EffectDeduplication,
    scopes: Vec<ResourceScope>,
    selection: MachineSelection,
    available: bool,
    machines: BTreeMap<ComputeResource, MachineObservation>,
    compute_actions: BTreeMap<(ExternalId, ExternalId), (ComputeResource, EffectReceipt)>,
    invocations: BTreeMap<(InvocationScope, ExternalId), (AgentInvocation, AgentObservation)>,
    objects: BTreeMap<(ResourceScope, ObjectKey), StoredObject>,
    effects: HashMap<(Operation, Binding, ProviderEffectId), (EffectInput, EffectReceipt)>,
    faults: HashMap<Operation, VecDeque<Fault>>,
    calls: HashMap<Operation, usize>,
    cursors: HashMap<Continuation, Cursor>,
    epoch: u64,
    sequence: u64,
}

#[derive(Default)]
struct MergeRequirements {
    approval: Option<PullRequestApproval>,
    checks_satisfied: bool,
    protections_satisfied: bool,
}
fn kind(op: Operation) -> ProviderKind {
    match op {
        Operation::TicketProjects
        | Operation::TicketLabels
        | Operation::TicketStates
        | Operation::TicketLabelCreate
        | Operation::TicketWebhookVerify
        | Operation::TicketList
        | Operation::TicketRead
        | Operation::TicketComment
        | Operation::TicketCommentRead => ProviderKind::Ticket,
        Operation::GitList
        | Operation::GitRead
        | Operation::GitHead
        | Operation::GitPublish
        | Operation::GitPullRequestRead
        | Operation::GitMergeRequirements
        | Operation::GitMerge
        | Operation::GitMergeRead
        | Operation::GitComment
        | Operation::GitCommentRead
        | Operation::GitCollaboration
        | Operation::GitInstallationAuthorization
        | Operation::GitInstallationRead => ProviderKind::Git,
        Operation::ComputeAvailability
        | Operation::ComputeCreate
        | Operation::ComputeObserve
        | Operation::ComputeActionObserve
        | Operation::ComputeDelete => ProviderKind::Compute,
        Operation::AgentInvoke | Operation::AgentObserve | Operation::AgentCancel => {
            ProviderKind::Agent
        }
        _ => ProviderKind::Object,
    }
}
fn metadata(op: Operation) -> ProviderMetadata {
    ProviderMetadata {
        provider: kind(op),
        operation: op,
        request_id: Some(external("synthetic-request")),
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate: RateObservation::default(),
    }
}
fn failure(op: Operation, kind: FailureKind) -> ProviderFailure {
    let mut metadata = metadata(op);
    if kind == FailureKind::Throttled {
        metadata.rate = RateObservation {
            remaining: Some(0),
            reset_at: Some(timestamp()),
            retry_after_seconds: Some(17),
        };
    }
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata),
    }
}
#[allow(
    clippy::unnecessary_wraps,
    reason = "response helper uses the common port return type"
)]
fn observed<T>(op: Operation, value: T) -> ProviderResult<T> {
    Ok(Observation {
        value,
        metadata: metadata(op),
    })
}
fn finish<T>(op: Operation, value: T, lost: bool, receipt: &EffectReceipt) -> ProviderResult<T> {
    let mut metadata = metadata(op);
    metadata.action_id = Some(receipt.provider_id.clone());
    if lost {
        Err(ProviderFailure {
            kind: FailureKind::Transient,
            certainty: EffectCertainty::Unknown,
            metadata: Box::new(metadata),
        })
    } else {
        Ok(Observation { value, metadata })
    }
}
impl State {
    fn seed(data: &FixtureData) -> Self {
        let mut tickets = BTreeMap::new();
        let mut repositories = BTreeMap::new();
        for n in 0..data.scopes.len() {
            for id in ["a", "b", "c"] {
                let resource = data.resource(n, id);
                tickets.insert(
                    resource.clone(),
                    WorkItem {
                        resource: resource.clone(),
                        title: text(&format!("scope-{n}-{id}")),
                        list_metadata:
                            linex_application::workflow::queries::TicketListMetadata::default(),
                        description: Some(text("synthetic description")),
                        state: WorkItemState::Open,
                        assignees: vec![],
                        labels: vec![data.ticket_label.clone()],
                        observation: ObservationIdentity {
                            delivery_id: Some(external("delivery-a")),
                            resource_version: Some(version("2")),
                            provider_updated_at: Some(timestamp()),
                        },
                    },
                );
                repositories.insert(
                    resource.clone(),
                    Repository {
                        resource,
                        default_ref: data.git_default_ref.clone(),
                    },
                );
            }
        }
        Self {
            tickets,
            ticket_reads: BTreeMap::new(),
            repositories,
            branches: BTreeMap::new(),
            publications: HashMap::new(),
            merge_requirements: HashMap::new(),
            delay_publication: false,
            pending_publication: None,
            merge_fences: HashMap::new(),
            merges: HashMap::new(),
            next_head_observation: None,
            next_pr_head_observation: None,
            collaboration: BTreeMap::new(),
            head: data.expected_head.clone(),
            ticket_requested_version: data.ticket_requested_version.clone(),
            ticket_observed_version: data.ticket_observed_version.clone(),
            git_requested_version: data.git_requested_version.clone(),
            git_observed_version: data.git_observed_version.clone(),
            git_read_request_id: data.git_read_request_id.clone(),
            deduplication: data.deduplication,
            scopes: data.scopes.clone(),
            selection: data.selection.clone(),
            available: true,
            machines: BTreeMap::new(),
            compute_actions: BTreeMap::new(),
            invocations: BTreeMap::new(),
            objects: BTreeMap::new(),
            effects: HashMap::new(),
            faults: HashMap::new(),
            calls: HashMap::new(),
            cursors: HashMap::new(),
            epoch: 0,
            now: timestamp(),
            sequence: 0,
        }
    }
    fn tenant(
        &self,
        ctx: TenantContext,
        scope: &ResourceScope,
        op: Operation,
    ) -> Result<(), ProviderFailure> {
        if ctx.organization_id() != scope.organization_id {
            return Err(failure(op, FailureKind::Denied));
        }
        if !self.scopes.contains(scope) {
            return Err(failure(op, FailureKind::Missing));
        }
        Ok(())
    }
    fn start(&mut self, op: Operation) -> Result<bool, ProviderFailure> {
        *self.calls.entry(op).or_default() += 1;
        match self.faults.entry(op).or_default().pop_front() {
            Some(Fault::Reject(kind)) => {
                let mut error = failure(op, kind);
                if kind == FailureKind::Throttled {
                    error.metadata.rate.reset_at = Some(self.now);
                }
                Err(error)
            }
            Some(Fault::LoseResponse) => Ok(true),
            None => Ok(false),
        }
    }
    fn receipt(
        &mut self,
        op: Operation,
        binding: Binding,
        effect: ProviderEffectId,
        input: EffectInput,
    ) -> Result<EffectReceipt, ProviderFailure> {
        let key = (op, binding, effect);
        if let Some((prior, receipt)) = self.effects.get(&key) {
            if *prior != input {
                return Err(failure(op, FailureKind::Conflict));
            }
            if self.deduplication != EffectDeduplication::NotGuaranteed {
                return Ok(receipt.clone());
            }
        }
        self.sequence += 1;
        let receipt = EffectReceipt {
            effect_id: effect,
            provider_id: external(&format!("effect-{}", self.sequence)),
            deduplication: self.deduplication,
        };
        self.effects.insert(key, (input, receipt.clone()));
        Ok(receipt)
    }
    fn page<T: Clone>(
        &mut self,
        scope: &ResourceScope,
        resource: Option<ExternalId>,
        op: Operation,
        page: &PageRequest,
        rows: &[T],
    ) -> ProviderResult<ProviderPage<T>> {
        let offset = if let Some(token) = &page.continuation {
            let cursor = self
                .cursors
                .get(token)
                .ok_or_else(|| failure(op, FailureKind::InvalidContinuation))?;
            if cursor.binding != *scope
                || cursor.resource != resource
                || cursor.operation != op
                || cursor.limit != page.limit
            {
                return Err(failure(op, FailureKind::InvalidContinuation));
            }
            if cursor.epoch != self.epoch {
                return Err(failure(op, FailureKind::ExpiredContinuation));
            }
            cursor.offset
        } else {
            0
        };
        let end = (offset + page.limit.get()).min(rows.len());
        if offset > rows.len() {
            return Err(failure(op, FailureKind::InvalidContinuation));
        }
        let next = if end < rows.len() {
            self.sequence += 1;
            let token = Continuation::new(format!("cursor-{}", self.sequence)).unwrap();
            self.cursors.insert(
                token.clone(),
                Cursor {
                    binding: scope.clone(),
                    resource,
                    operation: op,
                    offset: end,
                    epoch: self.epoch,
                    limit: page.limit,
                },
            );
            Some(token)
        } else {
            None
        };
        observed(
            op,
            ProviderPage {
                items: rows[offset..end].to_vec(),
                next,
            },
        )
    }
    fn comment(
        &mut self,
        ctx: TenantContext,
        request: CommentRequest,
        op: Operation,
    ) -> ProviderResult<EffectReceipt> {
        self.tenant(ctx, &request.resource.scope, op)?;
        let exists = if kind(op) == ProviderKind::Ticket {
            self.tickets.contains_key(&request.resource)
        } else {
            self.repositories.contains_key(&request.resource)
        };
        if !exists {
            return Err(failure(op, FailureKind::Missing));
        }
        let lost = self.start(op)?;
        let receipt = self.receipt(
            op,
            Binding::Tenant(request.resource.scope.clone()),
            request.effect_id,
            EffectInput::Comment(request),
        )?;
        finish(op, receipt.clone(), lost, &receipt)
    }
    fn comment_read(
        &mut self,
        ctx: TenantContext,
        resource: &Resource,
        effect: ProviderEffectId,
        op: Operation,
        effect_op: Operation,
    ) -> ProviderResult<EffectReceipt> {
        self.tenant(ctx, &resource.scope, op)?;
        self.start(op)?;
        let Some((EffectInput::Comment(request), receipt)) =
            self.effects
                .get(&(effect_op, Binding::Tenant(resource.scope.clone()), effect))
        else {
            return Err(failure(op, FailureKind::Missing));
        };
        if request.resource != *resource {
            return Err(failure(op, FailureKind::Missing));
        }
        finish(op, receipt.clone(), false, receipt)
    }
}
impl Control {
    pub fn delay_next_publication(&self) {
        self.0.lock().unwrap().delay_publication = true;
    }

    pub fn complete_delayed_publication(&self) {
        let mut state = self.0.lock().unwrap();
        let request = state.pending_publication.take().unwrap();
        state.apply_publication(request).unwrap();
    }

    pub fn set_pull_request_refs(
        &self,
        repository: &Resource,
        number: NonZeroU64,
        head: CommitId,
        target: RefName,
    ) {
        let mut state = self.0.lock().unwrap();
        let pr = state
            .publications
            .values_mut()
            .find(|pr| &pr.repository == repository && pr.number == number)
            .unwrap();
        pr.head = head;
        pr.target = target;
    }

    pub fn merge_request(
        &self,
        repository: &Resource,
        effect: ProviderEffectId,
    ) -> Option<MergePullRequestRequest> {
        let state = self.0.lock().unwrap();
        match state.effects.get(&(
            Operation::GitMerge,
            Binding::Tenant(repository.scope.clone()),
            effect,
        )) {
            Some((EffectInput::Merge(request), _)) => Some(request.clone()),
            _ => None,
        }
    }

    pub fn ticket_comment_body(
        &self,
        resource: &Resource,
        effect: ProviderEffectId,
    ) -> Option<UntrustedText> {
        let state = self.0.lock().unwrap();
        let (EffectInput::Comment(comment), _) = state.effects.get(&(
            Operation::TicketComment,
            Binding::Tenant(resource.scope.clone()),
            effect,
        ))?
        else {
            return None;
        };
        (comment.resource == *resource).then(|| comment.body.clone())
    }

    pub fn set_merge_requirements(
        &self,
        repository: &Resource,
        number: NonZeroU64,
        approval: Option<PullRequestApproval>,
        checks_satisfied: bool,
        protections_satisfied: bool,
    ) {
        self.0.lock().unwrap().merge_requirements.insert(
            (repository.clone(), number),
            MergeRequirements {
                approval,
                checks_satisfied,
                protections_satisfied,
            },
        );
    }

    pub fn compute_create_action(
        &self,
        account: &ExternalId,
        effect: ProviderEffectId,
    ) -> Option<ExternalId> {
        self.0
            .lock()
            .unwrap()
            .effects
            .get(&(
                Operation::ComputeCreate,
                Binding::Compute(account.clone()),
                effect,
            ))
            .map(|(_, receipt)| receipt.provider_id.clone())
    }

    pub fn substitute_next_git_head(&self, head: CommitId) {
        self.0.lock().unwrap().next_head_observation = Some(head);
    }

    pub fn substitute_next_pr_head(&self, head: CommitId) {
        self.0.lock().unwrap().next_pr_head_observation = Some(head);
    }

    pub fn calls(&self, operation: Operation) -> usize {
        self.0
            .lock()
            .unwrap()
            .calls
            .get(&operation)
            .copied()
            .unwrap_or(0)
    }
}
impl FixtureControl for Control {
    fn set_time(&self, now: UtcTimestamp) {
        self.0.lock().unwrap().now = now;
    }
    fn fail_next(&self, op: Operation, fault: Fault) {
        self.0
            .lock()
            .unwrap()
            .faults
            .entry(op)
            .or_default()
            .push_back(fault);
    }
    fn expire_continuations(&self) {
        self.0.lock().unwrap().epoch += 1;
    }
    fn machine_availability(&self, available: bool) {
        self.0.lock().unwrap().available = available;
    }
    fn complete_machine(&self, r: &ComputeResource) {
        let mut s = self.0.lock().unwrap();
        let m = s.machines.get_mut(r).unwrap();
        m.state = match m.state {
            MachineState::Creating => MachineState::Running,
            MachineState::Deleting => MachineState::Deleted,
            other => other,
        };
    }
    fn complete_agent(&self, scope: &InvocationScope, id: &ExternalId, outcome: AgentOutcome) {
        let mut s = self.0.lock().unwrap();
        let (input, observation) = s.invocations.get_mut(&(scope.clone(), id.clone())).unwrap();
        if observation.outcome != AgentOutcome::Pending {
            return;
        }
        let too_large = if let AgentOutcome::Completed(claims) = &outcome {
            claims.summary.as_str().len()
                + claims.tests.as_str().len()
                + claims
                    .claimed_commit
                    .as_ref()
                    .map_or(0, |s| s.as_str().len())
                > input.max_output_bytes as usize
        } else {
            false
        };
        observation.outcome = if too_large {
            AgentOutcome::MalformedOutput
        } else {
            outcome
        };
    }
    fn ticket_observations(&self, r: &Resource, rows: Vec<WorkItem>) {
        self.0
            .lock()
            .unwrap()
            .ticket_reads
            .insert(r.clone(), rows.into());
    }
    fn collaboration_observations(&self, r: &Resource, rows: Vec<Collaboration>) {
        let mut state = self.0.lock().unwrap();
        state.collaboration.insert(r.clone(), rows);
        state.epoch += 1;
    }
}
impl TicketProvider for BehavioralProvider {
    fn list_work_items<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        Box::pin(async move {
            let op = Operation::TicketList;
            let mut s = self.state();
            s.tenant(ctx, scope, op)?;
            s.start(op)?;
            let rows: Vec<_> = s
                .tickets
                .values()
                .filter(|x| x.resource.scope == *scope)
                .cloned()
                .collect();
            s.page(scope, None, op, &page, &rows)
        })
    }
    fn read_work_item<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        Box::pin(async move {
            let op = Operation::TicketRead;
            let mut s = self.state();
            s.tenant(ctx, &r.scope, op)?;
            s.start(op)?;
            let row = s
                .ticket_reads
                .get_mut(r)
                .and_then(VecDeque::pop_front)
                .or_else(|| s.tickets.get(r).cloned())
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            if row.resource != *r || row.labels.len() > 100 || row.assignees.len() > 100 {
                return Err(failure(op, FailureKind::InvalidData));
            }
            let mut result = observed(op, row)?;
            result.metadata.delivery_id = result.value.observation.delivery_id.clone();
            result
                .metadata
                .requested_version
                .clone_from(&s.ticket_requested_version);
            result
                .metadata
                .observed_version
                .clone_from(&s.ticket_observed_version);
            Ok(result)
        })
    }
    fn post_comment(
        &self,
        ctx: TenantContext,
        r: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move { self.state().comment(ctx, r, Operation::TicketComment) })
    }
    fn observe_comment<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            self.state().comment_read(
                ctx,
                r,
                e,
                Operation::TicketCommentRead,
                Operation::TicketComment,
            )
        })
    }
}
impl GitProvider for BehavioralProvider {
    fn list_repositories<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Repository>>> {
        Box::pin(async move {
            let op = Operation::GitList;
            let mut s = self.state();
            s.tenant(ctx, scope, op)?;
            s.start(op)?;
            let rows: Vec<_> = s
                .repositories
                .values()
                .filter(|x| x.resource.scope == *scope)
                .cloned()
                .collect();
            s.page(scope, None, op, &page, &rows)
        })
    }
    fn read_repository<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<Repository>> {
        Box::pin(async move {
            let op = Operation::GitRead;
            let mut s = self.state();
            s.tenant(ctx, &r.scope, op)?;
            s.start(op)?;
            let mut result = observed(
                op,
                s.repositories
                    .get(r)
                    .cloned()
                    .ok_or_else(|| failure(op, FailureKind::Missing))?,
            )?;
            result
                .metadata
                .requested_version
                .clone_from(&s.git_requested_version);
            result
                .metadata
                .request_id
                .clone_from(&s.git_read_request_id);
            result
                .metadata
                .observed_version
                .clone_from(&s.git_observed_version);
            Ok(result)
        })
    }
    fn observe_head<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
        reference: &'a RefName,
    ) -> BoxFuture<'a, ProviderResult<RemoteHead>> {
        Box::pin(async move {
            let op = Operation::GitHead;
            let mut s = self.state();
            s.tenant(ctx, &r.scope, op)?;
            s.start(op)?;
            let repo = s
                .repositories
                .get(r)
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            let commit = s
                .branches
                .get(&(r.clone(), reference.clone()))
                .cloned()
                .or_else(|| (repo.default_ref == *reference).then(|| s.head.clone()))
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            let commit = s.next_head_observation.take().unwrap_or(commit);
            let mut result = observed(
                op,
                RemoteHead {
                    repository: r.clone(),
                    reference: reference.clone(),
                    commit,
                },
            )?;
            result
                .metadata
                .requested_version
                .clone_from(&s.git_requested_version);
            result
                .metadata
                .observed_version
                .clone_from(&s.git_observed_version);
            Ok(result)
        })
    }
    fn post_comment(
        &self,
        ctx: TenantContext,
        r: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move { self.state().comment(ctx, r, Operation::GitComment) })
    }
    fn observe_comment<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            self.state()
                .comment_read(ctx, r, e, Operation::GitCommentRead, Operation::GitComment)
        })
    }
    fn list_collaboration<'a>(
        &'a self,
        ctx: TenantContext,
        r: &'a Resource,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Collaboration>>> {
        Box::pin(async move {
            let op = Operation::GitCollaboration;
            let mut s = self.state();
            s.tenant(ctx, &r.scope, op)?;
            s.start(op)?;
            if !s.repositories.contains_key(r) {
                return Err(failure(op, FailureKind::Missing));
            }
            let rows = s.collaboration.get(r).cloned().unwrap_or_default();
            if rows.iter().any(|row| row.repository != *r) {
                return Err(failure(op, FailureKind::InvalidData));
            }
            s.page(&r.scope, Some(r.id.clone()), op, &page, &rows)
        })
    }
}
impl State {
    fn apply_publication(
        &mut self,
        request: ReadyPublicationRequest,
    ) -> Result<EffectReceipt, ProviderFailure> {
        let receipt = self.receipt(
            Operation::GitPublish,
            Binding::Tenant(request.repository.scope.clone()),
            request.effect_id,
            EffectInput::Publish(request.clone()),
        )?;
        let id = receipt
            .provider_id
            .as_str()
            .strip_prefix("effect-")
            .unwrap()
            .parse()
            .unwrap();
        self.branches.insert(
            (request.repository.clone(), request.branch.clone()),
            request.head.clone(),
        );
        self.publications.insert(
            (request.repository.clone(), request.effect_id),
            PublishedPullRequest {
                repository: request.repository,
                branch: request.branch,
                target: request.target,
                number: NonZeroU64::new(id).unwrap(),
                head: request.head,
                ready: true,
            },
        );
        Ok(receipt)
    }
}

impl GitPublicationProvider for BehavioralProvider {
    fn publish_ready(
        &self,
        context: TenantContext,
        request: ReadyPublicationRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let operation = Operation::GitPublish;
            let mut state = self.state();
            state.tenant(context, &request.repository.scope, operation)?;
            let repository = state
                .repositories
                .get(&request.repository)
                .ok_or_else(|| failure(operation, FailureKind::Missing))?;
            if request.branch == request.target || request.target != repository.default_ref {
                return Err(failure(operation, FailureKind::InvalidInput));
            }
            let lost = state.start(operation)?;
            if state.delay_publication {
                state.delay_publication = false;
                assert!(state.pending_publication.replace(request).is_none());
                let mut error = failure(operation, FailureKind::Transient);
                error.certainty = EffectCertainty::Unknown;
                return Err(error);
            }
            let receipt = state.apply_publication(request)?;
            finish(operation, receipt.clone(), lost, &receipt)
        })
    }

    fn observe_publication<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<PublishedPullRequest>> {
        Box::pin(async move {
            let operation = Operation::GitPullRequestRead;
            let mut state = self.state();
            state.tenant(context, &repository.scope, operation)?;
            state.start(operation)?;
            let mut result = state
                .publications
                .get(&(repository.clone(), effect))
                .cloned()
                .ok_or_else(|| failure(operation, FailureKind::Missing))?;
            if let Some(head) = state.next_pr_head_observation.take() {
                result.head = head;
            }
            observed(operation, result)
        })
    }
}
impl GitReviewProvider for BehavioralProvider {
    fn observe_merge_requirements<'a>(
        &'a self,
        context: TenantContext,
        repository: &'a Resource,
        number: NonZeroU64,
    ) -> BoxFuture<'a, ProviderResult<PullRequestMergeCheck>> {
        Box::pin(async move {
            let operation = Operation::GitMergeRequirements;
            let mut state = self.state();
            state.tenant(context, &repository.scope, operation)?;
            state.start(operation)?;
            let pull_request = state
                .publications
                .values()
                .find(|pr| &pr.repository == repository && pr.number == number)
                .cloned()
                .ok_or_else(|| failure(operation, FailureKind::Missing))?;
            let default = MergeRequirements::default();
            let requirements = state
                .merge_requirements
                .get(&(repository.clone(), number))
                .unwrap_or(&default);
            observed(
                operation,
                PullRequestMergeCheck {
                    pull_request,
                    approval: requirements.approval.clone(),
                    checks_satisfied: requirements.checks_satisfied,
                    protections_satisfied: requirements.protections_satisfied,
                },
            )
        })
    }
}

impl GitMergeProvider for BehavioralProvider {
    fn merge_pull_request(
        &self,
        context: TenantContext,
        request: MergePullRequestRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let operation = Operation::GitMerge;
            let mut state = self.state();
            state.tenant(context, &request.repository.scope, operation)?;
            let lost = state.start(operation)?;
            let key = (
                request.repository.clone(),
                request.number,
                request.effect_id,
            );
            if state
                .merge_fences
                .get(&key)
                .is_some_and(|fence| request.fence < *fence)
            {
                return Err(failure(operation, FailureKind::Conflict));
            }
            let pr = state
                .publications
                .values()
                .find(|pr| pr.repository == request.repository && pr.number == request.number)
                .ok_or_else(|| failure(operation, FailureKind::Missing))?;
            let requirements = state
                .merge_requirements
                .get(&(request.repository.clone(), request.number))
                .ok_or_else(|| failure(operation, FailureKind::Conflict))?;
            if !pr.ready
                || pr.head != request.expected_head
                || pr.target != request.expected_target
                || !requirements.checks_satisfied
                || !requirements.protections_satisfied
                || !requirements
                    .approval
                    .as_ref()
                    .is_some_and(|approval| approval.eligible_human && approval.head == pr.head)
            {
                return Err(failure(operation, FailureKind::Conflict));
            }
            let receipt = state.receipt(
                operation,
                Binding::Tenant(request.repository.scope.clone()),
                request.effect_id,
                EffectInput::Merge(request.clone()),
            )?;
            state.merges.insert(
                key,
                ObservedMerge {
                    repository: request.repository,
                    number: request.number,
                    head: request.expected_head,
                    target: request.expected_target,
                    receipt: receipt.clone(),
                },
            );
            finish(operation, receipt.clone(), lost, &receipt)
        })
    }

    fn observe_merge<'a>(
        &'a self,
        context: TenantContext,
        request: &'a MergePullRequestRequest,
    ) -> BoxFuture<'a, ProviderResult<MergeEffectObservation>> {
        Box::pin(async move {
            let operation = Operation::GitMergeRead;
            let mut state = self.state();
            state.tenant(context, &request.repository.scope, operation)?;
            state.start(operation)?;
            let key = (
                request.repository.clone(),
                request.number,
                request.effect_id,
            );
            if let Some(result) = state.merges.get(&key) {
                return observed(operation, MergeEffectObservation::Applied(result.clone()));
            }
            if !state
                .publications
                .values()
                .any(|pr| pr.repository == request.repository && pr.number == request.number)
            {
                return Err(failure(operation, FailureKind::Missing));
            }
            let fence = state.merge_fences.entry(key).or_default();
            *fence = (*fence).max(request.fence);
            observed(
                operation,
                MergeEffectObservation::Unapplied(request.clone()),
            )
        })
    }
}

impl ComputeProvider for BehavioralProvider {
    fn observe_action<'a>(
        &'a self,
        _ctx: ComputeContext,
        account: &'a ExternalId,
        action_id: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        Box::pin(async move {
            let op = Operation::ComputeActionObserve;
            let mut s = self.state();
            s.start(op)?;
            let (resource, receipt) = s
                .compute_actions
                .get(&(account.clone(), action_id.clone()))
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            let mut value = s
                .machines
                .get(resource)
                .cloned()
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            value.action = receipt.clone();
            finish(op, value, false, receipt)
        })
    }
    fn availability<'a>(
        &'a self,
        _ctx: ComputeContext,
        selection: &'a MachineSelection,
    ) -> BoxFuture<'a, ProviderResult<MachineAvailability>> {
        Box::pin(async move {
            let op = Operation::ComputeAvailability;
            let mut s = self.state();
            s.start(op)?;
            if *selection != s.selection {
                return Err(failure(op, FailureKind::Missing));
            }
            observed(
                op,
                MachineAvailability {
                    selection: selection.clone(),
                    available: s.available,
                    cpu_count: 4,
                    memory_mib: 8192,
                },
            )
        })
    }
    fn create<'a>(
        &'a self,
        _ctx: ComputeContext,
        selection: &'a MachineSelection,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        Box::pin(async move {
            let op = Operation::ComputeCreate;
            let mut s = self.state();
            if *selection != s.selection {
                return Err(failure(op, FailureKind::Missing));
            }
            let lost = s.start(op)?;
            let receipt = s.receipt(
                op,
                Binding::Compute(selection.account.clone()),
                effect,
                EffectInput::Create(selection.clone()),
            )?;
            let r = ComputeResource {
                account: selection.account.clone(),
                server_id: external(&format!("server-{}", receipt.provider_id.as_str())),
            };
            s.compute_actions.insert(
                (r.account.clone(), receipt.provider_id.clone()),
                (r.clone(), receipt.clone()),
            );
            let mut value = s
                .machines
                .entry(r.clone())
                .or_insert_with(|| MachineObservation {
                    resource: r,
                    state: MachineState::Creating,
                    action: receipt.clone(),
                })
                .clone();
            value.action = receipt.clone();
            finish(op, value, lost, &receipt)
        })
    }
    fn observe<'a>(
        &'a self,
        _ctx: ComputeContext,
        r: &'a ComputeResource,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        Box::pin(async move {
            let op = Operation::ComputeObserve;
            let mut s = self.state();
            s.start(op)?;
            let value = s
                .machines
                .get(r)
                .cloned()
                .ok_or_else(|| failure(op, FailureKind::Missing))?;
            finish(op, value.clone(), false, &value.action)
        })
    }
    fn delete<'a>(
        &'a self,
        _ctx: ComputeContext,
        r: &'a ComputeResource,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        Box::pin(async move {
            let op = Operation::ComputeDelete;
            let mut s = self.state();
            if !s.machines.contains_key(r) {
                return Err(failure(op, FailureKind::Missing));
            }
            let lost = s.start(op)?;
            let receipt = s.receipt(
                op,
                Binding::Compute(r.account.clone()),
                effect,
                EffectInput::DeleteMachine(r.clone()),
            )?;
            s.compute_actions.insert(
                (r.account.clone(), receipt.provider_id.clone()),
                (r.clone(), receipt.clone()),
            );
            let m = s.machines.get_mut(r).unwrap();
            if m.state != MachineState::Deleted {
                m.state = MachineState::Deleting;
            }
            m.action = receipt.clone();
            finish(op, m.clone(), lost, &receipt)
        })
    }
}
impl AgentProvider for BehavioralProvider {
    fn invoke(
        &self,
        ctx: TenantContext,
        input: AgentInvocation,
    ) -> BoxFuture<'_, ProviderResult<AgentObservation>> {
        Box::pin(async move {
            let op = Operation::AgentInvoke;
            let mut s = self.state();
            s.tenant(ctx, &input.scope.provider, op)?;
            if input.max_output_bytes == 0 || input.max_output_bytes > 65_536 {
                return Err(failure(op, FailureKind::InvalidInput));
            }
            let lost = s.start(op)?;
            let receipt = s.receipt(
                op,
                Binding::Agent(input.scope.clone()),
                input.effect_id,
                EffectInput::Invoke(input.clone()),
            )?;
            let value = s
                .invocations
                .entry((input.scope.clone(), receipt.provider_id.clone()))
                .or_insert_with(|| {
                    (
                        input,
                        AgentObservation {
                            invocation: receipt.clone(),
                            outcome: AgentOutcome::Pending,
                            diagnostic_id: Some(external("restricted-diagnostic")),
                        },
                    )
                })
                .1
                .clone();
            finish(op, value, lost, &receipt)
        })
    }
    fn observe<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a InvocationScope,
        id: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>> {
        Box::pin(async move {
            let op = Operation::AgentObserve;
            let mut s = self.state();
            s.tenant(ctx, &scope.provider, op)?;
            s.start(op)?;
            let value = &s
                .invocations
                .get(&(scope.clone(), id.clone()))
                .ok_or_else(|| failure(op, FailureKind::Missing))?
                .1;
            finish(op, value.clone(), false, &value.invocation)
        })
    }
    fn cancel<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a InvocationScope,
        id: &'a ExternalId,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>> {
        Box::pin(async move {
            let op = Operation::AgentCancel;
            let mut s = self.state();
            s.tenant(ctx, &scope.provider, op)?;
            let key = (scope.clone(), id.clone());
            if !s.invocations.contains_key(&key) {
                return Err(failure(op, FailureKind::Missing));
            }
            let lost = s.start(op)?;
            let receipt = s.receipt(
                op,
                Binding::Agent(scope.clone()),
                effect,
                EffectInput::Cancel(id.clone()),
            )?;
            let row = &mut s.invocations.get_mut(&key).unwrap().1;
            if row.outcome == AgentOutcome::Pending {
                row.outcome = AgentOutcome::Canceled;
            }
            finish(op, row.clone(), lost, &receipt)
        })
    }
}
impl ObjectStore for BehavioralProvider {
    fn put(
        &self,
        ctx: TenantContext,
        input: PutObject,
    ) -> BoxFuture<'_, ProviderResult<ObjectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectPut;
            let mut s = self.state();
            s.tenant(ctx, &input.scope, op)?;
            let lost = s.start(op)?;
            let key = (input.scope.clone(), input.key);
            let metadata = ObjectMetadata {
                size: input.bytes.as_bytes().len() as u64,
                sha256: Sha256::digest(input.bytes.as_bytes()).into(),
            };
            if let Some(old) = s.objects.get(&key)
                && old.metadata != metadata
            {
                return Err(failure(op, FailureKind::Conflict));
            }
            let repeated = s.effects.contains_key(&(
                op,
                Binding::Tenant(input.scope.clone()),
                input.effect_id,
            ));
            let receipt = s.receipt(
                op,
                Binding::Tenant(input.scope.clone()),
                input.effect_id,
                EffectInput::Put(input.clone()),
            )?;
            if !repeated {
                s.objects.insert(
                    key,
                    StoredObject {
                        metadata: metadata.clone(),
                        bytes: input.bytes,
                    },
                );
            }
            finish(
                op,
                ObjectReceipt {
                    effect: receipt.clone(),
                    metadata,
                },
                lost,
                &receipt,
            )
        })
    }
    fn metadata<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<ObjectMetadata>> {
        Box::pin(async move {
            let op = Operation::ObjectMetadata;
            let mut s = self.state();
            s.tenant(ctx, scope, op)?;
            s.start(op)?;
            observed(
                op,
                s.objects
                    .get(&(scope.clone(), key))
                    .ok_or_else(|| failure(op, FailureKind::Missing))?
                    .metadata
                    .clone(),
            )
        })
    }
    fn read<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<StoredObject>> {
        Box::pin(async move {
            let op = Operation::ObjectRead;
            let mut s = self.state();
            s.tenant(ctx, scope, op)?;
            s.start(op)?;
            observed(
                op,
                s.objects
                    .get(&(scope.clone(), key))
                    .cloned()
                    .ok_or_else(|| failure(op, FailureKind::Missing))?,
            )
        })
    }
    fn delete<'a>(
        &'a self,
        ctx: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
        effect: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectDelete;
            let mut s = self.state();
            s.tenant(ctx, scope, op)?;
            let lost = s.start(op)?;
            let effect_key = (op, Binding::Tenant(scope.clone()), effect);
            if !s.effects.contains_key(&effect_key)
                && !s.objects.contains_key(&(scope.clone(), key))
            {
                return Err(failure(op, FailureKind::Missing));
            }
            let receipt = s.receipt(
                op,
                Binding::Tenant(scope.clone()),
                effect,
                EffectInput::DeleteObject(key),
            )?;
            s.objects.remove(&(scope.clone(), key));
            finish(op, receipt.clone(), lost, &receipt)
        })
    }
}
