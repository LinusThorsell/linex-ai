#[path = "../../../tests/contract/providers/mod.rs"]
mod contracts;
use contracts::{FixtureData, suites::block_on};
use linex_application::{
    BoxFuture, TenantContext,
    ports::providers::*,
    project_setup::{plane::*, required_labels},
};
use linex_domain::ProviderEffectId;
use std::{collections::BTreeMap, sync::Mutex};

#[derive(Clone, Copy)]
enum Mode {
    Success,
    LostVisible,
    LostAbsent,
    Denied,
    Revoked,
    Endless,
}
struct State {
    labels: Vec<TicketLabel>,
    effects: BTreeMap<TicketLabelName, LabelAdmission>,
    sends: usize,
    mode: Mode,
}
struct SetupFake {
    scope: ResourceScope,
    state: Mutex<State>,
}
fn error(kind: FailureKind, certainty: EffectCertainty, operation: Operation) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty,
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
#[allow(
    clippy::unnecessary_wraps,
    reason = "fixture returns the exact provider result boundary"
)]
fn observed<T>(value: T, operation: Operation) -> ProviderResult<T> {
    Ok(Observation {
        value,
        metadata: *error(
            FailureKind::InvalidData,
            EffectCertainty::Rejected,
            operation,
        )
        .metadata,
    })
}
impl SetupFake {
    fn new(scope: ResourceScope, mode: Mode) -> Self {
        let labels = required_labels("custom-trigger")
            .unwrap()
            .into_iter()
            .skip(1)
            .enumerate()
            .map(|(n, name)| TicketLabel {
                resource: Resource {
                    scope: scope.clone(),
                    id: ExternalId::new(format!("label-{n}")).unwrap(),
                },
                name,
            })
            .collect();
        Self {
            scope,
            state: Mutex::new(State {
                labels,
                effects: BTreeMap::new(),
                sends: 0,
                mode,
            }),
        }
    }
    fn states(&self) -> Vec<TicketState> {
        [
            ("active", TicketStateGroup::Started),
            ("closed", TicketStateGroup::Completed),
        ]
        .into_iter()
        .map(|(id, group)| TicketState {
            resource: Resource {
                scope: self.scope.clone(),
                id: ExternalId::new(id).unwrap(),
            },
            name: TicketLabelName::new("ambiguous name").unwrap(),
            group,
        })
        .collect()
    }
}
impl TicketSetupProvider for SetupFake {
    fn list_labels<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketLabel>>> {
        Box::pin(async move {
            if context.organization_id() != scope.organization_id || scope != &self.scope {
                return Err(error(
                    FailureKind::Denied,
                    EffectCertainty::Rejected,
                    Operation::TicketLabels,
                ));
            }
            let state = self.state.lock().unwrap();
            if matches!(state.mode, Mode::Endless) {
                return observed(
                    ProviderPage {
                        items: vec![state.labels[0].clone()],
                        next: Some(Continuation::new("repeated").unwrap()),
                    },
                    Operation::TicketLabels,
                );
            }
            let offset = page
                .continuation
                .map_or(0, |c| c.as_str().parse::<usize>().unwrap());
            let end = (offset + page.limit.get()).min(state.labels.len());
            observed(
                ProviderPage {
                    items: state.labels[offset..end].to_vec(),
                    next: (end < state.labels.len())
                        .then(|| Continuation::new(end.to_string()).unwrap()),
                },
                Operation::TicketLabels,
            )
        })
    }
    fn list_states<'a>(
        &'a self,
        _: TenantContext,
        _: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketState>>> {
        Box::pin(async move {
            let all = self.states();
            let offset = page
                .continuation
                .map_or(0, |c| c.as_str().parse::<usize>().unwrap());
            let end = (offset + page.limit.get()).min(all.len());
            observed(
                ProviderPage {
                    items: all[offset..end].to_vec(),
                    next: (end < all.len()).then(|| Continuation::new(end.to_string()).unwrap()),
                },
                Operation::TicketStates,
            )
        })
    }
    fn create_label(
        &self,
        _: TenantContext,
        request: CreateTicketLabel,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            state.sends += 1;
            if matches!(state.mode, Mode::Denied) {
                return Err(error(
                    FailureKind::Denied,
                    EffectCertainty::Rejected,
                    Operation::TicketLabelCreate,
                ));
            }
            let provider_id =
                ExternalId::new(format!("created-independent-{}", state.sends)).unwrap();
            if !matches!(state.mode, Mode::LostAbsent) {
                state.labels.push(TicketLabel {
                    resource: Resource {
                        scope: self.scope.clone(),
                        id: provider_id.clone(),
                    },
                    name: request.name,
                });
            }
            if matches!(state.mode, Mode::LostVisible | Mode::LostAbsent) {
                return Err(error(
                    FailureKind::Transient,
                    EffectCertainty::Unknown,
                    Operation::TicketLabelCreate,
                ));
            }
            observed(
                EffectReceipt {
                    effect_id: request.effect_id,
                    provider_id,
                    deduplication: EffectDeduplication::NotGuaranteed,
                },
                Operation::TicketLabelCreate,
            )
        })
    }
}
impl PlaneSetupJournal for SetupFake {
    fn record_catalog<'a>(
        &'a self,
        labels: &'a [TicketLabel],
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            for label in labels {
                if labels
                    .iter()
                    .filter(|other| other.name == label.name)
                    .count()
                    == 1
                {
                    state.effects.remove(&label.name);
                }
            }
            Ok(())
        })
    }
    fn prepare<'a>(
        &'a self,
        name: &'a TicketLabelName,
    ) -> BoxFuture<'a, Result<LabelAdmission, ProviderFailure>> {
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            if matches!(state.mode, Mode::Revoked) {
                return Err(error(
                    FailureKind::Denied,
                    EffectCertainty::Rejected,
                    Operation::TicketLabelCreate,
                ));
            }
            if let Some(admission) = state.effects.get(name) {
                return Ok(*admission);
            }
            state
                .effects
                .insert(name.clone(), LabelAdmission::Reconcile);
            Ok(LabelAdmission::Send(ProviderEffectId::generate()))
        })
    }
    fn record<'a>(
        &'a self,
        _: ProviderEffectId,
        result: &'a ProviderResult<EffectReceipt>,
    ) -> BoxFuture<'a, Result<(), ProviderFailure>> {
        Box::pin(async move {
            if result
                .as_ref()
                .is_err_and(|e| e.kind == FailureKind::Denied)
            {
                self.state.lock().unwrap().effects.insert(
                    TicketLabelName::new("custom-trigger").unwrap(),
                    LabelAdmission::Manual,
                );
            }
            Ok(())
        })
    }
}
fn attempt(fake: &SetupFake, ctx: TenantContext) -> Result<PlaneSetupResult, ProviderFailure> {
    block_on(reconcile(
        fake,
        fake,
        ctx,
        &fake.scope,
        "custom-trigger",
        Some("active"),
        Some("closed"),
    ))
}

#[test]
fn actual_reconciliation_qualifies_only_independent_listing_and_does_not_recreate() {
    let data = FixtureData::synthetic();
    let required = required_labels("custom-trigger").unwrap();
    for mode in [Mode::Success, Mode::LostVisible] {
        let fake = SetupFake::new(data.scopes[0].clone(), mode);
        fake.state.lock().unwrap().labels.clear();
        let first = attempt(&fake, data.context(0)).unwrap();
        assert!(first.validation.ready());
        assert!(first.uncertain_labels.is_empty());
        assert_eq!(first.labels.len(), required.len());
        assert!(attempt(&fake, data.context(0)).unwrap().validation.ready());
        assert_eq!(fake.state.lock().unwrap().sends, required.len());
    }
}
#[test]
fn restart_after_uncertain_or_denied_create_retains_manual_reconciliation_blockers() {
    let data = FixtureData::synthetic();
    for mode in [Mode::LostAbsent, Mode::Denied] {
        let fake = SetupFake::new(data.scopes[0].clone(), mode);
        for _ in 0..2 {
            let result = attempt(&fake, data.context(0)).unwrap();
            assert!(!result.validation.ready());
            assert_eq!(
                result.manual_labels.len() + result.uncertain_labels.len(),
                1
            );
        }
        assert_eq!(fake.state.lock().unwrap().sends, 1);
        fake.state.lock().unwrap().labels.push(TicketLabel {
            resource: Resource {
                scope: fake.scope.clone(),
                id: ExternalId::new("manually-created-id").unwrap(),
            },
            name: TicketLabelName::new("custom-trigger").unwrap(),
        });
        assert!(attempt(&fake, data.context(0)).unwrap().validation.ready());
    }
}
#[test]
fn revocation_partial_traversal_and_foreign_scope_stop_before_any_effect() {
    let data = FixtureData::synthetic();
    for mode in [Mode::Revoked, Mode::Endless] {
        let fake = SetupFake::new(data.scopes[0].clone(), mode);
        assert!(attempt(&fake, data.context(0)).is_err());
        assert_eq!(fake.state.lock().unwrap().sends, 0);
    }
    let fake = SetupFake::new(data.scopes[0].clone(), Mode::Success);
    assert!(attempt(&fake, data.context(2)).is_err());
    assert_eq!(fake.state.lock().unwrap().sends, 0);
}
#[test]
fn shared_setup_catalog_contract_also_runs_on_independent_non_uuid_fake() {
    let data = FixtureData::synthetic();
    let fake = SetupFake::new(data.scopes[0].clone(), Mode::Success);
    let labels = [
        "linex:running",
        "linex:needs-feedback",
        "linex:review",
        "linex:done",
        "linex:failed",
    ]
    .into_iter()
    .enumerate()
    .map(|(n, name)| {
        (
            ExternalId::new(format!("label-{n}")).unwrap(),
            TicketLabelName::new(name).unwrap(),
        )
    })
    .collect();
    let states = vec![
        (
            ExternalId::new("active").unwrap(),
            TicketLabelName::new("ambiguous name").unwrap(),
            TicketStateGroup::Started,
        ),
        (
            ExternalId::new("closed").unwrap(),
            TicketLabelName::new("ambiguous name").unwrap(),
            TicketStateGroup::Completed,
        ),
    ];
    block_on(contracts::ticket_setup::catalog(
        &fake,
        data.context(0),
        &fake.scope,
        contracts::ticket_setup::CatalogOracle { labels, states },
    ));
}

#[test]
fn an_independently_observed_label_deleted_later_can_be_created_again() {
    let data = FixtureData::synthetic();
    let fake = SetupFake::new(data.scopes[0].clone(), Mode::Success);
    assert!(attempt(&fake, data.context(0)).unwrap().validation.ready());
    fake.state
        .lock()
        .unwrap()
        .labels
        .retain(|label| label.name.as_str() != "custom-trigger");
    assert!(attempt(&fake, data.context(0)).unwrap().validation.ready());
    assert_eq!(fake.state.lock().unwrap().sends, 2);
}
