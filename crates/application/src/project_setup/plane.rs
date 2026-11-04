//! Finite setup attempt. Durable admission commits before every provider effect;
//! listing after the effect is the only path to validated label identities.
use super::{PlaneSetupValidation, validate_plane_setup};
use crate::{
    BoxFuture, TenantContext,
    ports::providers::{
        CreateTicketLabel, EffectCertainty, EffectReceipt, FailureKind, Operation, PageLimit,
        PageRequest, ProviderFailure, ProviderKind, ProviderMetadata, ProviderResult,
        RateObservation, ResourceScope, TicketLabel, TicketLabelName, TicketSetupProvider,
        TicketState,
    },
};
use linex_domain::ProviderEffectId;
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LabelAdmission {
    Send(ProviderEffectId),
    Reconcile,
    Manual,
}
/// A journal is bound to one durable, fenced operation. Every method rechecks
/// current project/actor/configuration authority. `prepare` persists an uncertain
/// intent and event atomically before returning Send; recovery cannot send it a
/// second time. Rejected outcomes permit a later independently observed retry.
pub trait PlaneSetupJournal: Send + Sync {
    fn record_catalog<'a>(
        &'a self,
        labels: &'a [TicketLabel],
    ) -> BoxFuture<'a, Result<(), ProviderFailure>>;
    fn prepare<'a>(
        &'a self,
        name: &'a TicketLabelName,
    ) -> BoxFuture<'a, Result<LabelAdmission, ProviderFailure>>;
    fn record<'a>(
        &'a self,
        effect: ProviderEffectId,
        result: &'a ProviderResult<EffectReceipt>,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>>;
}

#[derive(Clone, Debug)]
pub struct PlaneSetupResult {
    pub validation: PlaneSetupValidation,
    pub labels: Vec<TicketLabel>,
    pub states: Vec<TicketState>,
    pub manual_labels: Vec<TicketLabelName>,
    pub uncertain_labels: Vec<TicketLabelName>,
}

/// # Errors
/// Partial, denied, throttled or malformed discovery cannot publish readiness.
pub async fn reconcile(
    provider: &dyn TicketSetupProvider,
    journal: &dyn PlaneSetupJournal,
    context: TenantContext,
    scope: &ResourceScope,
    trigger: &str,
    in_progress: Option<&str>,
    done: Option<&str>,
) -> Result<PlaneSetupResult, ProviderFailure> {
    let labels = labels(provider, context, scope).await?;
    let states = states(provider, context, scope).await?;
    let initial = validate_plane_setup(scope, trigger, in_progress, done, &labels, &states)
        .map_err(|_| invalid(Operation::TicketLabels))?;
    journal.record_catalog(&labels).await?;
    let mut manual_labels = Vec::new();
    let mut uncertain_labels = Vec::new();
    let mut attempted = false;
    for requirement in &initial.labels {
        if !requirement.observed_ids.is_empty() {
            continue;
        }
        match journal.prepare(&requirement.name).await? {
            LabelAdmission::Reconcile => uncertain_labels.push(requirement.name.clone()),
            LabelAdmission::Manual => manual_labels.push(requirement.name.clone()),
            LabelAdmission::Send(effect_id) => {
                attempted = true;
                let result = provider
                    .create_label(
                        context,
                        CreateTicketLabel {
                            scope: scope.clone(),
                            name: requirement.name.clone(),
                            effect_id,
                        },
                    )
                    .await;
                journal.record(effect_id, &result).await?;
                match result {
                    Ok(_) => {}
                    Err(error) if error.certainty == EffectCertainty::Unknown => {
                        uncertain_labels.push(requirement.name.clone());
                    }
                    Err(error) if error.kind == FailureKind::Denied => {
                        manual_labels.push(requirement.name.clone());
                    }
                    Err(error) if error.kind == FailureKind::Conflict => {} // Separate read resolves a competing create.
                    Err(error) => return Err(error),
                }
            }
        }
    }
    let labels = if attempted {
        labels_after_effect(provider, context, scope).await?
    } else {
        labels
    };
    let validation = validate_plane_setup(scope, trigger, in_progress, done, &labels, &states)
        .map_err(|_| invalid(Operation::TicketLabels))?;
    if attempted {
        journal.record_catalog(&labels).await?;
    }
    let absent = |name: &TicketLabelName| {
        validation
            .labels
            .iter()
            .any(|r| &r.name == name && r.observed_ids.len() != 1)
    };
    manual_labels.retain(absent);
    uncertain_labels.retain(absent);
    Ok(PlaneSetupResult {
        validation,
        labels,
        states,
        manual_labels,
        uncertain_labels,
    })
}

async fn labels_after_effect(
    provider: &dyn TicketSetupProvider,
    context: TenantContext,
    scope: &ResourceScope,
) -> Result<Vec<TicketLabel>, ProviderFailure> {
    // Deliberately separate request/traversal. No create receipt enters this list.
    labels(provider, context, scope).await
}
async fn labels(
    provider: &dyn TicketSetupProvider,
    context: TenantContext,
    scope: &ResourceScope,
) -> Result<Vec<TicketLabel>, ProviderFailure> {
    let mut request = PageRequest {
        limit: PageLimit::new(100).expect("bounded page"),
        continuation: None,
    };
    let mut all = Vec::new();
    let mut cursors = BTreeSet::new();
    for _ in 0..20 {
        let page = provider.list_labels(context, scope, request).await?.value;
        if page.items.len() > 100 || (page.items.is_empty() && page.next.is_some()) {
            return Err(invalid(Operation::TicketLabels));
        }
        all.extend(page.items);
        match page.next {
            None => return Ok(all),
            Some(next) => {
                if !cursors.insert(next.clone()) {
                    return Err(invalid(Operation::TicketLabels));
                }
                request = PageRequest {
                    limit: PageLimit::new(100).expect("bounded page"),
                    continuation: Some(next),
                };
            }
        }
    }
    Err(invalid(Operation::TicketLabels))
}
async fn states(
    provider: &dyn TicketSetupProvider,
    context: TenantContext,
    scope: &ResourceScope,
) -> Result<Vec<TicketState>, ProviderFailure> {
    let mut request = PageRequest {
        limit: PageLimit::new(100).expect("bounded page"),
        continuation: None,
    };
    let mut all = Vec::new();
    let mut cursors = BTreeSet::new();
    for _ in 0..20 {
        let page = provider.list_states(context, scope, request).await?.value;
        if page.items.len() > 100 || (page.items.is_empty() && page.next.is_some()) {
            return Err(invalid(Operation::TicketStates));
        }
        all.extend(page.items);
        match page.next {
            None => return Ok(all),
            Some(next) => {
                if !cursors.insert(next.clone()) {
                    return Err(invalid(Operation::TicketStates));
                }
                request = PageRequest {
                    limit: PageLimit::new(100).expect("bounded page"),
                    continuation: Some(next),
                };
            }
        }
    }
    Err(invalid(Operation::TicketStates))
}
fn invalid(operation: Operation) -> ProviderFailure {
    ProviderFailure {
        kind: FailureKind::InvalidData,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate: RateObservation::default(),
        }),
    }
}
