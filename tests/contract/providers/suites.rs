//! Expectations use only port responses and the public fixture protocol.
#![allow(
    clippy::too_many_lines,
    reason = "sequential public-port scenarios keep their setup and independent oracle together"
)]
use super::*;
use linex_domain::ProviderEffectId;
use sha2::{Digest, Sha256};
use std::{
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
};

#[derive(Debug, Eq, PartialEq)]
pub struct ContractViolation(pub &'static str);
pub type ContractResult = Result<(), ContractViolation>;
macro_rules! require {
    ($condition:expr, $message:literal) => {
        if !$condition {
            return Err(ContractViolation($message));
        }
    };
}
fn ok<T>(r: ProviderResult<T>) -> Result<Observation<T>, ContractViolation> {
    r.map_err(|_| ContractViolation("expected successful observation"))
}
fn denied<T>(
    r: ProviderResult<T>,
    kind: FailureKind,
) -> Result<ProviderFailure, ContractViolation> {
    let Err(e) = r else {
        return Err(ContractViolation("failure was suppressed"));
    };
    require!(e.kind == kind, "wrong failure category");
    require!(
        e.certainty == EffectCertainty::Rejected,
        "rejection reported as uncertain"
    );
    if kind == FailureKind::Throttled {
        require!(
            e.metadata.rate.remaining == Some(0)
                && e.metadata.rate.reset_at == Some(timestamp())
                && e.metadata.rate.retry_after_seconds == Some(17),
            "rate observations lost"
        );
    }
    Ok(e)
}
fn uncertain<T>(r: ProviderResult<T>) -> Result<ProviderFailure, ContractViolation> {
    let Err(e) = r else {
        return Err(ContractViolation("ambiguous effect reported as success"));
    };
    require!(
        e.certainty == EffectCertainty::Unknown && e.kind == FailureKind::Transient,
        "lost response classified as rejection"
    );
    require!(
        e.metadata.action_id.is_some(),
        "available action identity lost"
    );
    Ok(e)
}
fn meta<T>(r: &Observation<T>, provider: ProviderKind, op: Operation) -> ContractResult {
    require!(
        r.metadata.provider == provider && r.metadata.operation == op,
        "metadata operation lost"
    );
    require!(
        r.metadata.request_id.is_some(),
        "available request identity lost"
    );
    Ok(())
}
const FAILURES: [FailureKind; 7] = [
    FailureKind::Denied,
    FailureKind::Missing,
    FailureKind::Throttled,
    FailureKind::Transient,
    FailureKind::Permanent,
    FailureKind::InvalidData,
    FailureKind::Unsupported,
];
fn repeated_effect(first: &EffectReceipt, repeated: &EffectReceipt) -> bool {
    first.effect_id == repeated.effect_id
        && first.deduplication == repeated.deduplication
        && (first.deduplication == EffectDeduplication::NotGuaranteed || first == repeated)
}
fn page(limit: u8, continuation: Option<Continuation>) -> PageRequest {
    PageRequest {
        limit: PageLimit::new(limit).unwrap(),
        continuation,
    }
}
fn comment(data: &FixtureData, effect_id: ProviderEffectId) -> CommentRequest {
    CommentRequest {
        resource: data.resource(0, "a"),
        effect_id,
        body: text("synthetic outbound comment"),
    }
}

/// Bounded traversal also fails closed on loops, invented rows or dropped pages.
async fn traversal<'a, T>(
    mut list: impl FnMut(
        PageRequest,
    ) -> linex_application::BoxFuture<'a, ProviderResult<ProviderPage<T>>>,
    expected: &[T],
) -> ContractResult
where
    T: Clone + PartialEq,
{
    let mut continuation = None;
    let mut all = vec![];
    let mut done = false;
    for _ in 0..10 {
        let response = ok(list(page(2, continuation)).await)?;
        require!(response.value.items.len() <= 2, "page bound exceeded");
        all.extend(response.value.items);
        continuation = response.value.next;
        if continuation.is_none() {
            done = true;
            break;
        }
    }
    require!(done, "pagination did not terminate");
    require!(all == expected, "pagination lost or invented rows");
    Ok(())
}

/// M3.2 read/list subset; full Ticket conformance still includes deferred effects.
pub async fn ticket_reads<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: TicketProvider,
{
    let Fixture { port, data, .. } = factory.fresh();
    ticket_reads_port(&port, &data).await.map(|_| ())
}

async fn ticket_reads_port<P: TicketProvider>(
    port: &P,
    d: &FixtureData,
) -> Result<Vec<WorkItem>, ContractViolation> {
    let ctx = d.context(0);
    let mut expected = vec![];
    for id in ["a", "b", "c"] {
        let row = ok(port.read_work_item(ctx, &d.resource(0, id)).await)?;
        meta(&row, ProviderKind::Ticket, Operation::TicketRead)?;
        require!(
            row.value.resource == d.resource(0, id)
                && row.value.title == text(&format!("scope-0-{id}")),
            "ticket normalization or scope lost"
        );
        require!(
            row.value.description == Some(text("synthetic description"))
                && row.value.state == WorkItemState::Open
                && row.value.assignees.is_empty()
                && row.value.labels == vec![d.ticket_label.clone()],
            "work item fields lost"
        );
        require!(
            row.metadata.observed_version == d.ticket_observed_version
                && row.metadata.requested_version == d.ticket_requested_version,
            "known or unknown version fabricated"
        );
        expected.push(row.value);
    }
    traversal(|p| port.list_work_items(ctx, &d.scopes[0], p), &expected).await?;
    Ok(expected)
}

pub async fn ticket<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: TicketProvider,
{
    let Fixture {
        port,
        control,
        data: d,
    } = factory.fresh();
    let ctx = d.context(0);
    let r = d.resource(0, "a");
    let expected = ticket_reads_port(&port, &d).await?;
    let first = ok(port.list_work_items(ctx, &d.scopes[0], page(2, None)).await)?.value;
    let token = first
        .next
        .ok_or(ContractViolation("first page lost continuation"))?;
    for scope in [1, 2] {
        denied(
            port.list_work_items(
                d.context(scope),
                &d.scopes[scope],
                page(2, Some(token.clone())),
            )
            .await,
            FailureKind::InvalidContinuation,
        )?;
    }
    denied(
        port.list_work_items(ctx, &d.scopes[0], page(1, Some(token.clone())))
            .await,
        FailureKind::InvalidContinuation,
    )?;
    denied(
        port.list_work_items(
            ctx,
            &d.scopes[0],
            page(2, Some(Continuation::new("invalid").unwrap())),
        )
        .await,
        FailureKind::InvalidContinuation,
    )?;
    control.expire_continuations();
    denied(
        port.list_work_items(ctx, &d.scopes[0], page(2, Some(token)))
            .await,
        FailureKind::ExpiredContinuation,
    )?;
    for scope in [1, 2] {
        let foreign = ok(port
            .read_work_item(d.context(scope), &d.resource(scope, "a"))
            .await)?;
        require!(
            foreign.value.title == text(&format!("scope-{scope}-a")),
            "tenant/connection isolation lost"
        );
    }
    denied(
        port.read_work_item(ctx, &d.resource(2, "a")).await,
        FailureKind::Denied,
    )?;
    denied(
        port.read_work_item(ctx, &d.resource(0, "guessed")).await,
        FailureKind::Missing,
    )?;
    let mut missing_scope = d.scopes[0].clone();
    missing_scope.namespace = external("guessed-namespace");
    denied(
        port.list_work_items(ctx, &missing_scope, PageRequest::default())
            .await,
        FailureKind::Missing,
    )?;
    for kind in FAILURES {
        control.fail_next(Operation::TicketRead, Fault::Reject(kind));
        denied(port.read_work_item(ctx, &r).await, kind)?;
        ok(port.read_work_item(ctx, &r).await)?;
        let req = comment(&d, ProviderEffectId::generate());
        control.fail_next(Operation::TicketComment, Fault::Reject(kind));
        denied(port.post_comment(ctx, req.clone()).await, kind)?;
        denied(
            port.observe_comment(ctx, &r, req.effect_id).await,
            FailureKind::Missing,
        )?;
    }
    let req = comment(&d, ProviderEffectId::generate());
    let receipt = ok(port.post_comment(ctx, req.clone()).await)?;
    meta(&receipt, ProviderKind::Ticket, Operation::TicketComment)?;
    require!(
        receipt.value.effect_id == req.effect_id,
        "effect identity lost"
    );
    let repeated = ok(port.post_comment(ctx, req.clone()).await)?.value;
    require!(
        repeated_effect(&receipt.value, &repeated),
        "repeated comment identity changed"
    );
    require!(
        ok(port.observe_comment(ctx, &r, req.effect_id).await)?.value == repeated,
        "comment not independently observable"
    );
    for scope in [1, 2] {
        denied(
            port.observe_comment(d.context(scope), &d.resource(scope, "a"), req.effect_id)
                .await,
            FailureKind::Missing,
        )?;
    }
    let mut changed = req.clone();
    changed.body = text("changed audit meaning");
    denied(port.post_comment(ctx, changed).await, FailureKind::Conflict)?;
    denied(
        port.post_comment(d.context(2), req).await,
        FailureKind::Denied,
    )?;
    let req = comment(&d, ProviderEffectId::generate());
    control.fail_next(Operation::TicketComment, Fault::LoseResponse);
    let lost = uncertain(port.post_comment(ctx, req.clone()).await)?;
    let reconciled = ok(port.observe_comment(ctx, &r, req.effect_id).await)?;
    require!(
        lost.metadata.action_id == Some(reconciled.value.provider_id),
        "lost comment identity changed"
    );
    let newer = expected[0].clone();
    let mut stale = newer.clone();
    stale.observation.resource_version = Some(version("1"));
    stale.title = text("stale title");
    control.ticket_observations(&r, vec![newer.clone(), newer.clone(), stale.clone()]);
    for expected in [newer.clone(), newer, stale] {
        let actual = ok(port.read_work_item(ctx, &r).await)?;
        require!(
            actual.metadata.delivery_id == expected.observation.delivery_id
                && actual.value == expected,
            "duplicate or stale observation facts lost"
        );
    }
    let mut foreign = expected[0].clone();
    foreign.resource = d.resource(2, "a");
    control.ticket_observations(&r, vec![foreign]);
    denied(port.read_work_item(ctx, &r).await, FailureKind::InvalidData)?;
    Ok(())
}

pub async fn git<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: GitProvider,
{
    let Fixture {
        port,
        control,
        data: d,
    } = factory.fresh();
    let ctx = d.context(0);
    let r = d.resource(0, "a");
    let mut expected = vec![];
    for id in ["a", "b", "c"] {
        let resource = d.resource(0, id);
        let row = git_read::repository_read(
            port.read_repository(ctx, &resource),
            &git_read::ReadExpectation {
                resource: resource.clone(),
                default_ref: Some(d.git_default_ref.clone()),
                operation: Operation::GitRead,
                request_id: d.git_read_request_id.clone(),
                requested_version: d.git_requested_version.clone(),
                observed_version: d.git_observed_version.clone(),
            },
            |r| (&r.resource, Some(&r.default_ref)),
        )
        .await
        .map_err(ContractViolation)?;
        meta(&row, ProviderKind::Git, Operation::GitRead)?;
        require!(
            row.value.resource == d.resource(0, id),
            "repository scope lost"
        );
        expected.push(row.value);
    }
    traversal(|p| port.list_repositories(ctx, &d.scopes[0], p), &expected).await?;
    let token = ok(port
        .list_repositories(ctx, &d.scopes[0], page(2, None))
        .await)?
    .value
    .next
    .unwrap();
    for scope in [1, 2] {
        denied(
            port.list_repositories(
                d.context(scope),
                &d.scopes[scope],
                page(2, Some(token.clone())),
            )
            .await,
            FailureKind::InvalidContinuation,
        )?;
        require!(
            ok(port
                .read_repository(d.context(scope), &d.resource(scope, "a"))
                .await)?
            .value
            .resource
                == d.resource(scope, "a"),
            "repository connection isolation lost"
        );
    }
    denied(
        port.list_repositories(
            ctx,
            &d.scopes[0],
            page(2, Some(Continuation::new("invalid").unwrap())),
        )
        .await,
        FailureKind::InvalidContinuation,
    )?;
    control.expire_continuations();
    denied(
        port.list_repositories(ctx, &d.scopes[0], page(2, Some(token)))
            .await,
        FailureKind::ExpiredContinuation,
    )?;
    denied(
        port.read_repository(ctx, &d.resource(2, "a")).await,
        FailureKind::Denied,
    )?;
    denied(
        port.read_repository(ctx, &d.resource(0, "guess")).await,
        FailureKind::Missing,
    )?;
    let reference = d.git_default_ref.clone();
    let head = ok(port.observe_head(ctx, &r, &reference).await)?;
    require!(
        head.value.repository == r
            && head.value.reference == reference
            && head.value.commit == d.expected_head,
        "exact remote head lost"
    );
    require!(
        head.metadata.observed_version == d.git_observed_version
            && head.metadata.requested_version == d.git_requested_version,
        "Git version observation lost or fabricated"
    );
    denied(
        port.observe_head(ctx, &r, &RefName::new("missing").unwrap())
            .await,
        FailureKind::Missing,
    )?;
    for kind in FAILURES {
        control.fail_next(Operation::GitRead, Fault::Reject(kind));
        denied(port.read_repository(ctx, &r).await, kind)?;
        ok(port.read_repository(ctx, &r).await)?;
        let req = comment(&d, ProviderEffectId::generate());
        control.fail_next(Operation::GitComment, Fault::Reject(kind));
        denied(port.post_comment(ctx, req.clone()).await, kind)?;
        denied(
            port.observe_comment(ctx, &r, req.effect_id).await,
            FailureKind::Missing,
        )?;
    }
    let req = comment(&d, ProviderEffectId::generate());
    let receipt = ok(port.post_comment(ctx, req.clone()).await)?;
    meta(&receipt, ProviderKind::Git, Operation::GitComment)?;
    denied(
        port.post_comment(d.context(2), req.clone()).await,
        FailureKind::Denied,
    )?;
    require!(
        receipt.value.effect_id == req.effect_id
            && repeated_effect(
                &receipt.value,
                &ok(port.post_comment(ctx, req.clone()).await)?.value
            ),
        "Git effect identity lost"
    );
    for scope in [1, 2] {
        denied(
            port.observe_comment(d.context(scope), &d.resource(scope, "a"), req.effect_id)
                .await,
            FailureKind::Missing,
        )?;
    }
    let mut changed = req.clone();
    changed.resource = d.resource(0, "b");
    denied(port.post_comment(ctx, changed).await, FailureKind::Conflict)?;
    let req = comment(&d, ProviderEffectId::generate());
    control.fail_next(Operation::GitComment, Fault::LoseResponse);
    let lost = uncertain(port.post_comment(ctx, req.clone()).await)?;
    require!(
        lost.metadata.action_id
            == Some(
                ok(port.observe_comment(ctx, &r, req.effect_id).await)?
                    .value
                    .provider_id
            ),
        "Git uncertain effect cannot reconcile"
    );
    let row = Collaboration {
        repository: r.clone(),
        id: external("review-a"),
        actor_id: external("human-a"),
        body: text("synthetic collaboration"),
        head: head.value.commit,
        identity: ObservationIdentity {
            delivery_id: Some(external("delivery-a")),
            resource_version: Some(version("2")),
            provider_updated_at: Some(timestamp()),
        },
    };
    let empty = ok(port
        .list_collaboration(ctx, &r, PageRequest::default())
        .await)?
    .value;
    require!(
        empty.items.is_empty() && empty.next.is_none(),
        "empty collaboration listing fabricated data"
    );
    let mut stale = row.clone();
    stale.identity.resource_version = Some(version("1"));
    let rows = vec![row.clone(), row, stale];
    control.collaboration_observations(&r, rows.clone());
    traversal(|p| port.list_collaboration(ctx, &r, p), &rows).await?;
    let token = ok(port.list_collaboration(ctx, &r, page(2, None)).await)?
        .value
        .next
        .unwrap();
    denied(
        port.list_repositories(ctx, &d.scopes[0], page(2, Some(token.clone())))
            .await,
        FailureKind::InvalidContinuation,
    )?;
    denied(
        port.list_collaboration(ctx, &d.resource(0, "b"), page(2, Some(token.clone())))
            .await,
        FailureKind::InvalidContinuation,
    )?;
    control.expire_continuations();
    denied(
        port.list_collaboration(ctx, &r, page(2, Some(token))).await,
        FailureKind::ExpiredContinuation,
    )?;
    denied(
        port.list_collaboration(ctx, &d.resource(2, "a"), PageRequest::default())
            .await,
        FailureKind::Denied,
    )?;
    let mut foreign = rows[0].clone();
    foreign.repository = d.resource(2, "a");
    control.collaboration_observations(&r, vec![foreign]);
    denied(
        port.list_collaboration(ctx, &r, PageRequest::default())
            .await,
        FailureKind::InvalidData,
    )?;
    Ok(())
}

pub async fn compute<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: ComputeProvider,
{
    let Fixture {
        port,
        control,
        data: d,
    } = factory.fresh();
    let ctx = d.platform;
    let selection = &d.selection;
    let available = ok(port.availability(ctx, selection).await)?;
    meta(
        &available,
        ProviderKind::Compute,
        Operation::ComputeAvailability,
    )?;
    require!(
        available.value.selection == *selection
            && available.value.available
            && available.value.cpu_count == 4
            && available.value.memory_mib == 8192,
        "machine observations lost"
    );
    control.machine_availability(false);
    let unavailable = ok(port.availability(ctx, selection).await)?.value;
    require!(
        !unavailable.available && unavailable.selection == *selection,
        "unavailable selection silently substituted"
    );
    control.machine_availability(true);
    require!(
        ComputeContext::from_administrator(d.scoped_admin).is_err(),
        "tenant administrator obtained platform compute authority"
    );
    let mut foreign = selection.clone();
    foreign.account = external("foreign-account");
    denied(port.availability(ctx, &foreign).await, FailureKind::Missing)?;
    for kind in FAILURES {
        control.fail_next(Operation::ComputeAvailability, Fault::Reject(kind));
        denied(port.availability(ctx, selection).await, kind)?;
        ok(port.availability(ctx, selection).await)?;
        control.fail_next(Operation::ComputeCreate, Fault::Reject(kind));
        denied(
            port.create(ctx, selection, ProviderEffectId::generate())
                .await,
            kind,
        )?;
    }
    let effect = ProviderEffectId::generate();
    let created = ok(port.create(ctx, selection, effect).await)?;
    meta(&created, ProviderKind::Compute, Operation::ComputeCreate)?;
    require!(
        created.value.state == MachineState::Creating && created.value.action.effect_id == effect,
        "create falsely completed"
    );
    require!(
        repeated_effect(
            &created.value.action,
            &ok(port.create(ctx, selection, effect).await)?.value.action
        ),
        "duplicate create changed identity"
    );
    let r = &created.value.resource;
    require!(
        ok(port.observe(ctx, r).await)?.metadata.action_id
            == Some(created.value.action.provider_id.clone()),
        "machine action metadata lost"
    );
    require!(
        ok(port
            .observe_action(ctx, &selection.account, &created.value.action.provider_id)
            .await)?
        .value
        .resource
            == *r,
        "provider action history lost"
    );
    denied(
        port.observe_action(
            ctx,
            &external("foreign-account"),
            &created.value.action.provider_id,
        )
        .await,
        FailureKind::Missing,
    )?;
    require!(
        ok(port.observe(ctx, r).await)?.value.state == MachineState::Creating,
        "completion used uncontrolled time"
    );
    let mut foreign = r.clone();
    foreign.account = external("foreign-account");
    denied(port.observe(ctx, &foreign).await, FailureKind::Missing)?;
    denied(
        port.delete(ctx, &foreign, ProviderEffectId::generate())
            .await,
        FailureKind::Missing,
    )?;
    let second = ok(port
        .create(ctx, selection, ProviderEffectId::generate())
        .await)?
    .value;
    control.complete_machine(&second.resource);
    require!(
        ok(port.observe(ctx, &second.resource).await)?.value.state == MachineState::Running
            && ok(port.observe(ctx, r).await)?.value.state == MachineState::Creating,
        "completion order not controlled"
    );
    control.complete_machine(r);
    require!(
        ok(port.observe(ctx, r).await)?.value.action == created.value.action,
        "provider create action lost"
    );
    let lost_effect = ProviderEffectId::generate();
    control.fail_next(Operation::ComputeCreate, Fault::LoseResponse);
    let lost = uncertain(port.create(ctx, selection, lost_effect).await)?;
    let reconciled = ok(port
        .observe_action(
            ctx,
            &selection.account,
            lost.metadata.action_id.as_ref().unwrap(),
        )
        .await)?
    .value;
    require!(
        lost.metadata.action_id == Some(reconciled.action.provider_id.clone())
            && ok(port.observe(ctx, &reconciled.resource).await)?.value == reconciled,
        "create ambiguity cannot reconcile"
    );
    for kind in FAILURES {
        control.fail_next(Operation::ComputeDelete, Fault::Reject(kind));
        denied(
            port.delete(ctx, r, ProviderEffectId::generate()).await,
            kind,
        )?;
        require!(
            ok(port.observe(ctx, r).await)?.value.state == MachineState::Running,
            "rejected delete took effect"
        );
    }
    let effect = ProviderEffectId::generate();
    control.fail_next(Operation::ComputeDelete, Fault::LoseResponse);
    let lost = uncertain(port.delete(ctx, r, effect).await)?;
    let deleting = ok(port.observe(ctx, r).await)?.value;
    require!(
        deleting.state == MachineState::Deleting
            && lost.metadata.action_id == Some(deleting.action.provider_id.clone()),
        "delete ambiguity lost"
    );
    require!(
        repeated_effect(
            &deleting.action,
            &ok(port.delete(ctx, r, effect).await)?.value.action
        ),
        "delete identity changed"
    );
    control.complete_machine(r);
    require!(
        ok(port.observe(ctx, r).await)?.value.state == MachineState::Deleted
            && ok(port.observe(ctx, &second.resource).await)?.value.state == MachineState::Running,
        "delete affected other machine"
    );
    Ok(())
}

fn invocation(d: &FixtureData) -> AgentInvocation {
    AgentInvocation {
        scope: d.invocation.clone(),
        effect_id: ProviderEffectId::generate(),
        input: text("synthetic task input"),
        max_output_bytes: 65_536,
    }
}
fn claims() -> AgentClaims {
    AgentClaims {
        summary: text("claimed success"),
        tests: text("claimed tests passed"),
        claimed_commit: Some(text("claimed commit")),
        claimed_push: true,
        claimed_merge: true,
    }
}
pub async fn agent<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: AgentProvider,
{
    let Fixture {
        port,
        control,
        data: d,
    } = factory.fresh();
    let ctx = d.context(0);
    let scope = &d.invocation;
    denied(
        port.observe(ctx, scope, &external("missing")).await,
        FailureKind::Missing,
    )?;
    denied(
        port.invoke(d.context(2), invocation(&d)).await,
        FailureKind::Denied,
    )?;
    for kind in FAILURES {
        control.fail_next(Operation::AgentInvoke, Fault::Reject(kind));
        denied(port.invoke(ctx, invocation(&d)).await, kind)?;
    }
    for outcomes in [
        AgentOutcome::Completed(claims()),
        AgentOutcome::ProcessFailed {
            exit_code: Some(23),
        },
        AgentOutcome::ProviderFailed(FailureKind::Transient),
        AgentOutcome::MalformedOutput,
    ] {
        let input = invocation(&d);
        let start = ok(port.invoke(ctx, input.clone()).await)?;
        meta(&start, ProviderKind::Agent, Operation::AgentInvoke)?;
        require!(
            start.value.outcome == AgentOutcome::Pending
                && start.value.invocation.effect_id == input.effect_id,
            "invoke falsely completed"
        );
        let id = &start.value.invocation.provider_id;
        require!(
            repeated_effect(
                &start.value.invocation,
                &ok(port.invoke(ctx, input.clone()).await)?.value.invocation
            ),
            "duplicate invocation changed identity"
        );
        let mut changed = input;
        changed.input = text("changed context");
        denied(port.invoke(ctx, changed).await, FailureKind::Conflict)?;
        for n in [1, 2] {
            let mut foreign = scope.clone();
            foreign.provider = d.scopes[n].clone();
            denied(
                port.observe(d.context(n), &foreign, id).await,
                FailureKind::Missing,
            )?;
            denied(
                port.cancel(d.context(n), &foreign, id, ProviderEffectId::generate())
                    .await,
                FailureKind::Missing,
            )?;
        }
        denied(
            port.cancel(d.context(2), scope, id, ProviderEffectId::generate())
                .await,
            FailureKind::Denied,
        )?;
        let mut foreign = scope.clone();
        foreign.execution_id = ExecutionId::generate();
        denied(port.observe(ctx, &foreign, id).await, FailureKind::Missing)?;
        require!(
            ok(port.observe(ctx, scope, id).await)?.value.outcome == AgentOutcome::Pending,
            "agent used uncontrolled completion"
        );
        control.complete_agent(scope, id, outcomes.clone());
        require!(
            ok(port.observe(ctx, scope, id).await)?.metadata.action_id == Some(id.clone()),
            "invocation metadata lost"
        );
        let result = ok(port.observe(ctx, scope, id).await)?.value;
        require!(
            result.outcome == outcomes && result.diagnostic_id.is_some(),
            "agent outcome or diagnostic lost"
        );
        require!(
            ok(port.observe(ctx, scope, id).await)?.value == result,
            "duplicate agent observation changed"
        );
    }
    let first = ok(port.invoke(ctx, invocation(&d)).await)?.value;
    let second = ok(port.invoke(ctx, invocation(&d)).await)?.value;
    control.complete_agent(
        scope,
        &second.invocation.provider_id,
        AgentOutcome::ProcessFailed { exit_code: None },
    );
    require!(
        ok(port
            .observe(ctx, scope, &first.invocation.provider_id)
            .await)?
        .value
        .outcome
            == AgentOutcome::Pending,
        "invocations share completion state"
    );
    for kind in FAILURES {
        control.fail_next(Operation::AgentObserve, Fault::Reject(kind));
        denied(
            port.observe(ctx, scope, &first.invocation.provider_id)
                .await,
            kind,
        )?;
        control.fail_next(Operation::AgentCancel, Fault::Reject(kind));
        denied(
            port.cancel(
                ctx,
                scope,
                &first.invocation.provider_id,
                ProviderEffectId::generate(),
            )
            .await,
            kind,
        )?;
    }
    let effect = ProviderEffectId::generate();
    control.fail_next(Operation::AgentCancel, Fault::LoseResponse);
    uncertain(
        port.cancel(ctx, scope, &first.invocation.provider_id, effect)
            .await,
    )?;
    let canceled = ok(port
        .observe(ctx, scope, &first.invocation.provider_id)
        .await)?
    .value;
    require!(
        canceled.outcome == AgentOutcome::Canceled && canceled.diagnostic_id.is_some(),
        "cancel lost outcome/diagnostics"
    );
    require!(
        ok(port
            .cancel(ctx, scope, &first.invocation.provider_id, effect)
            .await)?
        .value
            == canceled,
        "cancel not repeatable"
    );
    control.complete_agent(
        scope,
        &first.invocation.provider_id,
        AgentOutcome::Completed(claims()),
    );
    require!(
        ok(port
            .observe(ctx, scope, &first.invocation.provider_id)
            .await)?
        .value
            == canceled,
        "late completion replaced cancellation"
    );
    let input = invocation(&d);
    control.fail_next(Operation::AgentInvoke, Fault::LoseResponse);
    let lost = uncertain(port.invoke(ctx, input).await)?;
    let independently_observed = ok(port
        .observe(ctx, scope, lost.metadata.action_id.as_ref().unwrap())
        .await)?
    .value;
    require!(
        lost.metadata.action_id == Some(independently_observed.invocation.provider_id.clone()),
        "invocation ambiguity lost"
    );
    for bound in [0, 65_537] {
        let mut input = invocation(&d);
        input.max_output_bytes = bound;
        denied(port.invoke(ctx, input).await, FailureKind::InvalidInput)?;
    }
    let mut input = invocation(&d);
    input.max_output_bytes = 1;
    let small = ok(port.invoke(ctx, input).await)?.value;
    control.complete_agent(
        scope,
        &small.invocation.provider_id,
        AgentOutcome::Completed(claims()),
    );
    require!(
        ok(port
            .observe(ctx, scope, &small.invocation.provider_id)
            .await)?
        .value
        .outcome
            == AgentOutcome::MalformedOutput,
        "agent output bound ignored"
    );
    Ok(())
}

fn put(d: &FixtureData, scope: usize, key: ObjectKey) -> PutObject {
    PutObject {
        scope: d.scopes[scope].clone(),
        key,
        effect_id: ProviderEffectId::generate(),
        bytes: ObjectBytes::new(format!("synthetic-object-{scope}").into_bytes()).unwrap(),
    }
}
fn object_metadata(bytes: &ObjectBytes) -> ObjectMetadata {
    ObjectMetadata {
        size: bytes.as_bytes().len() as u64,
        sha256: Sha256::digest(bytes.as_bytes()).into(),
    }
}
pub async fn object<F: FixtureFactory>(factory: &F) -> ContractResult
where
    F::Port: ObjectStore,
{
    let Fixture {
        port,
        control,
        data: d,
    } = factory.fresh();
    let ctx = d.context(0);
    let scope = &d.scopes[0];
    let key = ObjectKey([19; 32]);
    denied(port.read(ctx, scope, key).await, FailureKind::Missing)?;
    for n in 0..3 {
        let input = put(&d, n, key);
        let result = ok(port.put(d.context(n), input.clone()).await)?;
        meta(&result, ProviderKind::Object, Operation::ObjectPut)?;
        require!(
            result.value.effect.effect_id == input.effect_id
                && result.value.metadata == object_metadata(&input.bytes),
            "object content identity incorrect"
        );
        require!(
            repeated_effect(
                &result.value.effect,
                &ok(port.put(d.context(n), input).await)?.value.effect
            ),
            "repeated put identity changed"
        );
    }
    for n in 0..3 {
        let row = ok(port.read(d.context(n), &d.scopes[n], key).await)?;
        require!(
            row.value.bytes == put(&d, n, key).bytes,
            "object scope lost"
        );
        require!(
            row.value.metadata == object_metadata(&row.value.bytes),
            "object read metadata incorrect"
        );
        require!(
            row.value.metadata == ok(port.metadata(d.context(n), &d.scopes[n], key).await)?.value,
            "object metadata disagrees"
        );
    }
    denied(
        port.read(d.context(2), scope, key).await,
        FailureKind::Denied,
    )?;
    denied(
        port.put(d.context(2), put(&d, 0, ObjectKey([20; 32])))
            .await,
        FailureKind::Denied,
    )?;
    denied(
        port.delete(d.context(2), scope, key, ProviderEffectId::generate())
            .await,
        FailureKind::Denied,
    )?;
    for kind in FAILURES {
        control.fail_next(Operation::ObjectRead, Fault::Reject(kind));
        denied(port.read(ctx, scope, key).await, kind)?;
        ok(port.read(ctx, scope, key).await)?;
        control.fail_next(Operation::ObjectMetadata, Fault::Reject(kind));
        denied(port.metadata(ctx, scope, key).await, kind)?;
        let input = put(&d, 0, ObjectKey([21; 32]));
        control.fail_next(Operation::ObjectPut, Fault::Reject(kind));
        denied(port.put(ctx, input.clone()).await, kind)?;
        denied(port.read(ctx, scope, input.key).await, FailureKind::Missing)?;
        control.fail_next(Operation::ObjectDelete, Fault::Reject(kind));
        denied(
            port.delete(ctx, scope, key, ProviderEffectId::generate())
                .await,
            kind,
        )?;
        ok(port.read(ctx, scope, key).await)?;
    }
    let input = put(&d, 0, ObjectKey([22; 32]));
    control.fail_next(Operation::ObjectPut, Fault::LoseResponse);
    uncertain(port.put(ctx, input.clone()).await)?;
    let stored = ok(port.read(ctx, scope, input.key).await)?.value;
    require!(
        stored.bytes == input.bytes
            && stored.metadata == object_metadata(&input.bytes)
            && stored.metadata == ok(port.metadata(ctx, scope, input.key).await)?.value,
        "uncertain put cannot reconcile"
    );
    let mut changed = input.clone();
    changed.bytes = ObjectBytes::new(vec![1]).unwrap();
    denied(port.put(ctx, changed).await, FailureKind::Conflict)?;
    let effect = ProviderEffectId::generate();
    control.fail_next(Operation::ObjectDelete, Fault::LoseResponse);
    let lost = uncertain(port.delete(ctx, scope, key, effect).await)?;
    denied(port.read(ctx, scope, key).await, FailureKind::Missing)?;
    let receipt = ok(port.delete(ctx, scope, key, effect).await)?.value;
    require!(
        receipt.effect_id == effect
            && (receipt.deduplication == EffectDeduplication::NotGuaranteed
                || lost.metadata.action_id == Some(receipt.provider_id)),
        "delete ambiguity identity lost"
    );
    ok(port.read(ctx, scope, input.key).await)?;
    for n in [1, 2] {
        ok(port.read(d.context(n), &d.scopes[n], key).await)?;
    }
    let mut max = put(&d, 0, ObjectKey([23; 32]));
    max.bytes = ObjectBytes::new(vec![7; MAX_OBJECT_BYTES]).unwrap();
    ok(port.put(ctx, max.clone()).await)?;
    let stored = ok(port.read(ctx, scope, max.key).await)?.value;
    require!(
        stored.bytes == max.bytes && stored.metadata == object_metadata(&max.bytes),
        "maximum chunk corrupted"
    );
    require!(
        ObjectBytes::new(vec![0; MAX_OBJECT_BYTES + 1]).is_err(),
        "object bound exceeded"
    );
    Ok(())
}

/// No sleeps or runtime requirement for immediately-ready behavioral fakes.
/// Network fixture factories should run these async suites on their own runtime.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut context = Context::from_waker(Waker::noop());
    let mut future = pin!(future);
    match future.as_mut().poll(&mut context) {
        Poll::Ready(value) => value,
        Poll::Pending => panic!("use an async runtime for a pending fixture"),
    }
}
pub fn run(future: impl Future<Output = ContractResult>) {
    block_on(future).unwrap();
}
