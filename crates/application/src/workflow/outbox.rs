//! Versioned provider delivery. A lease permits coordination, never provider access.

use linex_domain::{
    Actor, CorrelationId, DomainEventId, OrganizationId, ProviderEffectId, SystemActor,
    UtcTimestamp, workflow::task::TaskIntent,
};

use crate::{
    BoxFuture, TenantContext,
    ports::providers::{
        CommentRequest, EffectCertainty, ExternalId, FailureKind, Operation, ProviderFailure,
        ProviderKind, RateObservation, Resource, TicketProvider, UntrustedText,
    },
};

use super::WorkflowFailure;

pub const EFFECT_VERSION: i32 = 1;
pub const MAX_ATTEMPTS: i16 = 5;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EffectKind {
    PlaneRunning,
    PlaneFeedback,
    PlaneReview,
    PlaneCompleted,
    PlaneFailed,
    PlaneClearTransient,
    PlaneClearRecoveryLabels,
    MergePullRequest,
}

impl EffectKind {
    #[must_use]
    pub const fn from_intent(intent: &TaskIntent) -> Option<Self> {
        Some(match intent {
            TaskIntent::PlaneRunning => Self::PlaneRunning,
            TaskIntent::PlaneFeedback => Self::PlaneFeedback,
            TaskIntent::PlaneReview => Self::PlaneReview,
            TaskIntent::PlaneCompleted => Self::PlaneCompleted,
            TaskIntent::PlaneFailed => Self::PlaneFailed,
            TaskIntent::PlaneClearTransient => Self::PlaneClearTransient,
            TaskIntent::PlaneClearRecoveryLabels => Self::PlaneClearRecoveryLabels,
            TaskIntent::MergePullRequest => Self::MergePullRequest,
            _ => return None,
        })
    }

    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PlaneRunning => "plane_running",
            Self::PlaneFeedback => "plane_feedback",
            Self::PlaneReview => "plane_review",
            Self::PlaneCompleted => "plane_completed",
            Self::PlaneFailed => "plane_failed",
            Self::PlaneClearTransient => "plane_clear_transient",
            Self::PlaneClearRecoveryLabels => "plane_clear_recovery_labels",
            Self::MergePullRequest => "merge_pull_request",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectRoute {
    pub organization: OrganizationId,
    pub id: ProviderEffectId,
}

impl EffectRoute {
    #[must_use]
    pub fn manager_context(self) -> TenantContext {
        TenantContext::new(
            self.organization,
            Actor::System(SystemActor::Manager),
            CorrelationId::generate(),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectLease {
    pub route: EffectRoute,
    pub owner: DomainEventId,
    pub fence: i64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AdmissionMode {
    Send,
    Observe,
}

/// The repository returns this only after checking the exact issuer, current
/// scope and live lease. Send admission atomically records the send marker.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompletionComment {
    pub resource: Resource,
    pub known_comment: Option<ExternalId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryCode {
    Transient,
    RateLimited,
    Forbidden,
    MissingScope,
    InvalidScope,
    Permanent,
    Unsupported,
    UnsupportedVersion,
    Obsolete,
    Uncertain,
    Exhausted,
    Released,
}

impl DeliveryCode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Transient => "transient",
            Self::RateLimited => "rate_limited",
            Self::Forbidden => "forbidden",
            Self::MissingScope => "missing_scope",
            Self::InvalidScope => "invalid_scope",
            Self::Permanent => "permanent",
            Self::Unsupported => "unsupported",
            Self::UnsupportedVersion => "unsupported_version",
            Self::Obsolete => "obsolete",
            Self::Uncertain => "uncertain",
            Self::Exhausted => "exhausted",
            Self::Released => "released",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DeliveryResult {
    Confirmed(ExternalId),
    MergeConfirmed(ExternalId),
    Rejected {
        code: DeliveryCode,
        rate: RateObservation,
    },
    Uncertain {
        code: DeliveryCode,
        rate: RateObservation,
        action: Option<ExternalId>,
    },
    /// Authority or currency prevented even an observation. Preserve evidence
    /// that an earlier attempt may have crossed the provider send boundary.
    Blocked(DeliveryCode),
    /// Releases a merge lease without consuming a mutation attempt. The current
    /// send marker is retained while checks or independent reads are pending.
    MergeWait {
        code: DeliveryCode,
        rate: RateObservation,
    },
}

impl DeliveryResult {
    #[must_use]
    pub fn retry_rate(&self) -> RateObservation {
        match self {
            Self::MergeWait {
                code: DeliveryCode::Released | DeliveryCode::Uncertain,
                rate,
            } => {
                let interval =
                    u32::try_from(super::reconciliation::RECONCILIATION_INTERVAL_SECONDS)
                        .unwrap_or(u32::MAX);
                RateObservation {
                    retry_after_seconds: Some(
                        rate.retry_after_seconds.unwrap_or_default().max(interval),
                    ),
                    ..rate.clone()
                }
            }
            Self::MergeWait { rate, .. }
            | Self::Rejected { rate, .. }
            | Self::Uncertain { rate, .. } => rate.clone(),
            _ => RateObservation::default(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DeliveryDisposition {
    Pending,
    Uncertain,
    Succeeded,
    DeadLetter,
    Obsolete,
    Deferred,
    Discarded,
}

impl DeliveryDisposition {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Uncertain => "uncertain",
            Self::Succeeded => "succeeded",
            Self::DeadLetter => "dead_letter",
            Self::Obsolete => "obsolete",
            Self::Deferred => "deferred",
            Self::Discarded => "discarded",
        }
    }
}

#[must_use]
pub fn retry_delay_seconds(id: ProviderEffectId, attempt: i16) -> i64 {
    let seed = id.as_uuid().as_bytes()[15];
    let exponent = u32::try_from(attempt.clamp(1, MAX_ATTEMPTS)).unwrap_or(1);
    (1_i64 << exponent) + i64::from(seed % 5)
}

/// Delays from the time observed under lock. Never replace a later provider
/// reset with an earlier local retry, including when both provider hints exist.
#[must_use]
pub fn retry_at(
    observed: UtcTimestamp,
    id: ProviderEffectId,
    attempt: i16,
    rate: &RateObservation,
) -> Option<UtcTimestamp> {
    let reset = rate
        .reset_at
        .map_or(i128::MIN, UtcTimestamp::unix_timestamp_micros);
    let now = observed.unix_timestamp_micros();
    let minimum = now + i128::from(retry_delay_seconds(id, attempt)) * 1_000_000;
    let hinted = now + i128::from(rate.retry_after_seconds.unwrap_or(0)) * 1_000_000;
    UtcTimestamp::from_unix_timestamp_micros(i64::try_from(minimum.max(hinted).max(reset)).ok()?)
        .ok()
}

#[must_use]
pub const fn classify_failure(kind: FailureKind) -> DeliveryCode {
    match kind {
        FailureKind::Denied => DeliveryCode::Forbidden,
        FailureKind::Missing => DeliveryCode::MissingScope,
        FailureKind::InvalidData | FailureKind::InvalidInput => DeliveryCode::InvalidScope,
        FailureKind::Throttled => DeliveryCode::RateLimited,
        FailureKind::Transient => DeliveryCode::Transient,
        FailureKind::Unsupported => DeliveryCode::Unsupported,
        FailureKind::Permanent
        | FailureKind::Conflict
        | FailureKind::InvalidContinuation
        | FailureKind::ExpiredContinuation => DeliveryCode::Permanent,
    }
}

#[must_use]
pub const fn retryable(code: DeliveryCode) -> bool {
    matches!(
        code,
        DeliveryCode::Transient
            | DeliveryCode::RateLimited
            | DeliveryCode::Uncertain
            | DeliveryCode::Released
    )
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Admission {
    Ready(CompletionComment),
    Blocked(DeliveryCode),
    LeaseLost,
}

pub trait OutboxRepository: Send + Sync {
    fn due_effects(&self) -> BoxFuture<'_, Result<Vec<EffectRoute>, WorkflowFailure>>;
    fn claim_effect(
        &self,
        route: EffectRoute,
        owner: DomainEventId,
    ) -> BoxFuture<'_, Result<Option<(EffectLease, AdmissionMode)>, WorkflowFailure>>;
    fn admit_effect(
        &self,
        lease: EffectLease,
        mode: AdmissionMode,
    ) -> BoxFuture<'_, Result<Admission, WorkflowFailure>>;
    fn record_comment_receipt(
        &self,
        lease: EffectLease,
        receipt: ExternalId,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
    fn finish_effect(
        &self,
        lease: EffectLease,
        result: DeliveryResult,
    ) -> BoxFuture<'_, Result<bool, WorkflowFailure>>;
}

fn send_failure(failure: ProviderFailure) -> DeliveryResult {
    let code = classify_failure(failure.kind);
    let metadata = *failure.metadata;
    if metadata.provider != ProviderKind::Ticket || metadata.operation != Operation::TicketComment {
        return DeliveryResult::Uncertain {
            code: DeliveryCode::Uncertain,
            rate: RateObservation::default(),
            action: None,
        };
    }
    if failure.certainty == EffectCertainty::Rejected && failure.kind != FailureKind::Conflict {
        DeliveryResult::Rejected {
            code,
            rate: metadata.rate,
        }
    } else {
        DeliveryResult::Uncertain {
            code: if code == DeliveryCode::RateLimited {
                code
            } else {
                DeliveryCode::Uncertain
            },
            rate: metadata.rate,
            action: metadata.action_id,
        }
    }
}

async fn observe(
    port: &(impl TicketProvider + ?Sized),
    lease: EffectLease,
    target: CompletionComment,
) -> DeliveryResult {
    match port
        .observe_comment(
            lease.route.manager_context(),
            &target.resource,
            lease.route.id,
        )
        .await
    {
        Ok(observation)
            if observation.metadata.provider == ProviderKind::Ticket
                && observation.metadata.operation == Operation::TicketCommentRead
                && observation.value.effect_id == lease.route.id
                && target
                    .known_comment
                    .as_ref()
                    .is_none_or(|known| known == &observation.value.provider_id) =>
        {
            DeliveryResult::Confirmed(observation.value.provider_id)
        }
        Err(failure)
            if failure.metadata.provider == ProviderKind::Ticket
                && failure.metadata.operation == Operation::TicketCommentRead =>
        {
            let code = classify_failure(failure.kind);
            DeliveryResult::Uncertain {
                code: if matches!(code, DeliveryCode::MissingScope | DeliveryCode::Transient) {
                    DeliveryCode::Uncertain
                } else {
                    code
                },
                rate: failure.metadata.rate,
                action: None,
            }
        }
        _ => DeliveryResult::Uncertain {
            code: DeliveryCode::Uncertain,
            rate: RateObservation::default(),
            action: None,
        },
    }
}

/// Drive one claimed version-one completion comment through the typed port.
///
/// # Errors
/// A durable repository failure leaves the lease recoverable.
pub async fn deliver_completion(
    repository: &impl OutboxRepository,
    port: &(impl TicketProvider + ?Sized),
    lease: EffectLease,
    mode: AdmissionMode,
) -> Result<bool, WorkflowFailure> {
    let admission = repository.admit_effect(lease, mode).await?;
    let target = match admission {
        Admission::Ready(target) => target,
        Admission::Blocked(code) => {
            return repository
                .finish_effect(lease, DeliveryResult::Blocked(code))
                .await;
        }
        Admission::LeaseLost => return Ok(false),
    };
    if mode == AdmissionMode::Observe {
        return repository
            .finish_effect(lease, observe(port, lease, target).await)
            .await;
    }
    let effect_id = lease.route.id;
    let body = UntrustedText::new(format!(
        "Linex verified that this task was completed.\n\n<!-- linex-effect:{effect_id} -->"
    ))
    .map_err(|_| crate::TenancyFailure::Internal)?;
    let response = port
        .post_comment(
            lease.route.manager_context(),
            CommentRequest {
                resource: target.resource,
                effect_id,
                body,
            },
        )
        .await;
    let outcome = match response {
        Ok(receipt)
            if receipt.metadata.provider == ProviderKind::Ticket
                && receipt.metadata.operation == Operation::TicketComment
                && receipt.value.effect_id == effect_id =>
        {
            if !repository
                .record_comment_receipt(lease, receipt.value.provider_id)
                .await?
            {
                return Ok(false);
            }
            match repository
                .admit_effect(lease, AdmissionMode::Observe)
                .await?
            {
                Admission::Ready(target) => observe(port, lease, target).await,
                Admission::Blocked(code) => DeliveryResult::Blocked(code),
                Admission::LeaseLost => return Ok(false),
            }
        }
        Err(failure) => send_failure(failure),
        Ok(_) => DeliveryResult::Uncertain {
            code: DeliveryCode::Uncertain,
            rate: RateObservation::default(),
            action: None,
        },
    };
    repository.finish_effect(lease, outcome).await
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DeliveryDecision {
    pub disposition: DeliveryDisposition,
    pub code: Option<DeliveryCode>,
    pub send_pending: bool,
}

#[must_use]
pub const fn decide_delivery(
    attempts: i16,
    send_pending: bool,
    result: &DeliveryResult,
) -> DeliveryDecision {
    let (code, unresolved) = match result {
        DeliveryResult::Confirmed(_) | DeliveryResult::MergeConfirmed(_) => {
            return DeliveryDecision {
                disposition: DeliveryDisposition::Succeeded,
                code: None,
                send_pending: false,
            };
        }
        DeliveryResult::Rejected { code, .. } => (*code, false),
        DeliveryResult::Uncertain { code, .. } => (*code, true),
        DeliveryResult::Blocked(code) => (*code, send_pending),
        DeliveryResult::MergeWait { code, .. } => {
            return DeliveryDecision {
                disposition: if send_pending {
                    DeliveryDisposition::Uncertain
                } else {
                    DeliveryDisposition::Pending
                },
                code: Some(*code),
                send_pending,
            };
        }
    };
    let exhausted = retryable(code) && attempts >= MAX_ATTEMPTS;
    let disposition = if retryable(code) && !exhausted {
        if unresolved {
            DeliveryDisposition::Uncertain
        } else {
            DeliveryDisposition::Pending
        }
    } else if matches!(code, DeliveryCode::Obsolete) {
        DeliveryDisposition::Obsolete
    } else {
        DeliveryDisposition::DeadLetter
    };
    DeliveryDecision {
        disposition,
        code: Some(if exhausted {
            DeliveryCode::Exhausted
        } else {
            code
        }),
        send_pending: unresolved,
    }
}

impl DeliveryDisposition {
    #[must_use]
    pub const fn is_due(self) -> bool {
        matches!(self, Self::Pending | Self::Uncertain)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecoveryAction {
    Retry,
    Discard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct EffectRecovery {
    pub route: EffectRoute,
    pub project: linex_domain::ProjectId,
    pub expected_fence: i64,
    pub action: RecoveryAction,
    pub reason: linex_domain::AdministrativeReason,
}

pub trait PlatformOutboxRepository: Send + Sync {
    fn recover_effect(
        &self,
        administrator: crate::PlatformAdminContext,
        decision: EffectRecovery,
    ) -> BoxFuture<'_, Result<DeliveryDisposition, WorkflowFailure>>;
}

#[must_use]
pub fn recover_disposition(
    action: RecoveryAction,
    current: &str,
    send_pending: bool,
    supported: bool,
) -> Option<DeliveryDisposition> {
    match action {
        RecoveryAction::Retry if supported && matches!(current, "dead_letter" | "uncertain") => {
            Some(if send_pending {
                DeliveryDisposition::Uncertain
            } else {
                DeliveryDisposition::Pending
            })
        }
        RecoveryAction::Discard
            if matches!(
                current,
                "pending" | "uncertain" | "dead_letter" | "deferred"
            ) =>
        {
            Some(DeliveryDisposition::Discarded)
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_provider_intents_from_internal_verification() {
        assert_eq!(EffectKind::from_intent(&TaskIntent::VerifyMerge), None);
        assert_eq!(
            EffectKind::from_intent(&TaskIntent::MergePullRequest),
            Some(EffectKind::MergePullRequest),
        );
        assert_eq!(
            EffectKind::from_intent(&TaskIntent::PlaneCompleted),
            Some(EffectKind::PlaneCompleted),
        );
    }

    #[test]
    fn provider_rejections_and_uncertain_results_have_distinct_dispositions() {
        use DeliveryCode as Code;
        use DeliveryDisposition as State;
        let cases = [
            (FailureKind::Transient, Code::Transient, State::Pending),
            (FailureKind::Throttled, Code::RateLimited, State::Pending),
            (FailureKind::Denied, Code::Forbidden, State::DeadLetter),
            (FailureKind::Missing, Code::MissingScope, State::DeadLetter),
            (
                FailureKind::InvalidData,
                Code::InvalidScope,
                State::DeadLetter,
            ),
            (FailureKind::Permanent, Code::Permanent, State::DeadLetter),
            (
                FailureKind::Unsupported,
                Code::Unsupported,
                State::DeadLetter,
            ),
        ];
        for (provider, code, disposition) in cases {
            assert_eq!(classify_failure(provider), code);
            assert_eq!(
                decide_delivery(
                    1,
                    true,
                    &DeliveryResult::Rejected {
                        code,
                        rate: RateObservation::default()
                    }
                ),
                DeliveryDecision {
                    disposition,
                    code: Some(code),
                    send_pending: false
                },
            );
        }
        let unknown = DeliveryResult::Uncertain {
            code: Code::Uncertain,
            rate: RateObservation::default(),
            action: None,
        };
        for (attempt, disposition, code) in [
            (1, State::Uncertain, Code::Uncertain),
            (MAX_ATTEMPTS, State::DeadLetter, Code::Exhausted),
        ] {
            assert_eq!(
                decide_delivery(attempt, true, &unknown),
                DeliveryDecision {
                    disposition,
                    code: Some(code),
                    send_pending: true
                }
            );
        }
        assert_eq!(
            decide_delivery(1, true, &DeliveryResult::Blocked(Code::Obsolete)),
            DeliveryDecision {
                disposition: State::Obsolete,
                code: Some(Code::Obsolete),
                send_pending: true
            },
        );
    }

    #[test]
    fn provider_retry_hints_are_a_lower_bound() {
        let at = UtcTimestamp::from_unix_timestamp_micros(1_000_000).unwrap();
        let id = ProviderEffectId::generate();
        for (reset, retry, expected) in [(10, 15, 16), (20, 15, 20), (0, 0, 0)] {
            let rate = RateObservation {
                reset_at: Some(
                    UtcTimestamp::from_unix_timestamp_micros(reset * 1_000_000).unwrap(),
                ),
                retry_after_seconds: Some(retry),
                ..RateObservation::default()
            };
            let due = retry_at(at, id, 1, &rate).unwrap();
            let expected = if expected == 0 {
                1 + retry_delay_seconds(id, 1)
            } else {
                expected
            };
            assert_eq!(
                due.unix_timestamp_micros(),
                i128::from(expected) * 1_000_000
            );
        }
    }

    #[test]
    fn merge_wait_preserves_send_certainty_at_the_attempt_limit() {
        for (send_pending, disposition) in [
            (false, DeliveryDisposition::Pending),
            (true, DeliveryDisposition::Uncertain),
        ] {
            let result = DeliveryResult::MergeWait {
                code: DeliveryCode::RateLimited,
                rate: RateObservation::default(),
            };
            assert_eq!(
                decide_delivery(MAX_ATTEMPTS, send_pending, &result),
                DeliveryDecision {
                    disposition,
                    code: Some(DeliveryCode::RateLimited),
                    send_pending,
                }
            );
        }
    }

    #[test]
    fn operator_recovery_keeps_uncertainty_and_rejects_final_success() {
        use DeliveryDisposition as State;
        use RecoveryAction::{Discard, Retry};
        for (action, current, uncertain, supported, expected) in [
            (Retry, "dead_letter", true, true, Some(State::Uncertain)),
            (Retry, "uncertain", true, true, Some(State::Uncertain)),
            (Retry, "dead_letter", false, true, Some(State::Pending)),
            (Retry, "dead_letter", false, false, None),
            (Retry, "pending", false, true, None),
            (Retry, "succeeded", false, true, None),
            (Discard, "succeeded", false, true, None),
            (Discard, "uncertain", true, true, Some(State::Discarded)),
            (Discard, "deferred", false, false, Some(State::Discarded)),
        ] {
            assert_eq!(
                recover_disposition(action, current, uncertain, supported),
                expected
            );
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncHealth {
    Pending,
    Synchronized,
    Failed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EffectHealth {
    pub sync: SyncHealth,
    pub disposition: DeliveryDisposition,
}

impl DeliveryDisposition {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        [
            Self::Pending,
            Self::Uncertain,
            Self::Succeeded,
            Self::DeadLetter,
            Self::Obsolete,
            Self::Deferred,
            Self::Discarded,
        ]
        .into_iter()
        .find(|state| state.as_str() == value)
    }

    #[must_use]
    pub const fn sync_health(self) -> SyncHealth {
        match self {
            Self::Pending | Self::Uncertain | Self::Deferred => SyncHealth::Pending,
            Self::Succeeded => SyncHealth::Synchronized,
            Self::DeadLetter | Self::Obsolete | Self::Discarded => SyncHealth::Failed,
        }
    }
}

pub trait EffectHealthRepository: Send + Sync {
    fn effect_health(
        &self,
        grant: crate::AuthorizationGrant<crate::ViewProjectSourceContent>,
        route: EffectRoute,
    ) -> BoxFuture<'_, Result<Option<EffectHealth>, WorkflowFailure>>;
}
