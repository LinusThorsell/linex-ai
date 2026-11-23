use super::*;
use crate::ports::providers::Resource;

fn scope() -> ResourceScope {
    ResourceScope {
        organization_id: OrganizationId::generate(),
        connection_id: ProviderConnectionId::generate(),
        namespace: ExternalId::new("team/10000000-0000-4000-8000-000000000001").unwrap(),
    }
}
fn catalogs(scope: &ResourceScope) -> (Vec<TicketLabel>, Vec<TicketState>) {
    let resource = |id: &str| Resource {
        scope: scope.clone(),
        id: ExternalId::new(id).unwrap(),
    };
    let labels = required_labels("start-work")
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(n, name)| TicketLabel {
            resource: resource(&format!("label-{n}")),
            name,
        })
        .collect();
    let states = vec![
        TicketState {
            resource: resource("state-start"),
            name: TicketLabelName::new("Same name").unwrap(),
            group: TicketStateGroup::Started,
        },
        TicketState {
            resource: resource("state-done"),
            name: TicketLabelName::new("Same name").unwrap(),
            group: TicketStateGroup::Completed,
        },
    ];
    (labels, states)
}
#[test]
fn setup_uses_exact_external_identity_and_never_infers_state_from_a_name() {
    let scope = scope();
    let (labels, states) = catalogs(&scope);
    let validate = |labels: &[TicketLabel], states: &[TicketState], progress, done| {
        validate_plane_setup(&scope, "start-work", progress, done, labels, states).unwrap()
    };
    assert!(validate(&labels, &states, Some("state-start"), Some("state-done")).ready());
    for progress in [None, Some("Same name"), Some("state-done"), Some("missing")] {
        assert!(!validate(&labels, &states, progress, Some("state-done")).ready());
    }
    for done in [
        None,
        Some("Same name"),
        Some("state-start"),
        Some("missing"),
    ] {
        assert!(!validate(&labels, &states, Some("state-start"), done).ready());
    }
    for missing in 0..labels.len() {
        let mut partial = labels.clone();
        partial.remove(missing);
        assert!(!validate(&partial, &states, Some("state-start"), Some("state-done")).ready());
    }
    let mut ambiguous = labels.clone();
    ambiguous.push(TicketLabel {
        resource: Resource {
            id: ExternalId::new("another-id").unwrap(),
            ..labels[0].resource.clone()
        },
        ..labels[0].clone()
    });
    let result = validate(&ambiguous, &states, Some("state-start"), Some("state-done"));
    assert!(!result.ready());
    assert_eq!(result.labels[0].observed_ids.len(), 2);
}
#[test]
fn foreign_duplicate_and_oversized_catalogs_are_rejected_before_readiness() {
    let scope = scope();
    let (labels, states) = catalogs(&scope);
    let invalid = |labels: &[TicketLabel], states: &[TicketState]| {
        assert!(
            validate_plane_setup(
                &scope,
                "start-work",
                Some("state-start"),
                Some("state-done"),
                labels,
                states
            )
            .is_err()
        );
    };
    let mut duplicate = labels.clone();
    duplicate.push(labels[0].clone());
    invalid(&duplicate, &states);
    let mut duplicate = states.clone();
    duplicate.push(states[0].clone());
    invalid(&labels, &duplicate);
    let mut foreign = labels.clone();
    foreign[0].resource.scope.connection_id = ProviderConnectionId::generate();
    invalid(&foreign, &states);
    let mut foreign = states.clone();
    foreign[0].resource.scope.organization_id = OrganizationId::generate();
    invalid(&labels, &foreign);
    invalid(&vec![labels[0].clone(); 2001], &states);
    invalid(&labels, &vec![states[0].clone(); 2001]);
}
#[test]
fn create_policy_never_repeats_an_uncertain_effect_and_requires_independent_observation() {
    use LabelEffectState as E;
    use LabelSetupAction as A;
    for previous in [
        None,
        Some(E::Rejected),
        Some(E::Uncertain),
        Some(E::ReportedSuccess),
        Some(E::Observed),
    ] {
        for denied in [false, true] {
            assert_eq!(label_setup_action(1, previous, denied), A::AlreadyObserved);
            assert_eq!(label_setup_action(2, previous, denied), A::Ambiguous);
            let expected = match previous {
                Some(E::Uncertain | E::ReportedSuccess) => A::ReconciliationRequired,
                _ if denied => A::ManualPermissionRequired,
                _ => A::Create,
            };
            assert_eq!(label_setup_action(0, previous, denied), expected);
        }
    }
}
#[test]
fn required_labels_are_bounded_and_deduplicated_even_when_trigger_is_a_status_label() {
    assert_eq!(required_labels("linex").unwrap().len(), 6);
    assert_eq!(required_labels("linex:done").unwrap().len(), 5);
    for invalid in ["", "  ", "line\nfeed", &"x".repeat(256)] {
        assert!(required_labels(invalid).is_err());
    }
    assert_eq!(required_labels("  linex  ").unwrap()[0].as_str(), "linex");
}

fn binding() -> SetupBinding {
    let scope = scope();
    let github_connection_id = ProviderConnectionId::generate();
    SetupBinding {
        organization_id: scope.organization_id,
        project_id: ProjectId::generate(),
        project_revision: Revision::new(4).unwrap(),
        settings_id: SettingsRevisionId::generate(),
        plane_connection_id: scope.connection_id,
        plane_connection_revision: Revision::new(2).unwrap(),
        plane_credential_version: CredentialVersionId::generate(),
        plane_scope: scope.clone(),
        github_connection_id,
        github_app_id: 7,
        github_scope: ResourceScope {
            organization_id: scope.organization_id,
            connection_id: github_connection_id,
            namespace: ExternalId::new("123").unwrap(),
        },
        github_connection_revision: Revision::new(3).unwrap(),
        github_repository_observation: Some(linex_domain::ConnectionOperationId::generate()),
        github_repository_id: 42,
        webhook_secret_version: Some(CredentialVersionId::generate()),
    }
}
#[test]
fn every_configuration_credential_and_secret_change_invalidates_old_observations() {
    let b = binding();
    let (labels, states) = catalogs(&b.plane_scope);
    let observation = SetupObservation {
        binding: b.clone(),
        observed_at: UtcTimestamp::from_unix_timestamp_micros(1_000_000).unwrap(),
        plane: validate_plane_setup(
            &b.plane_scope,
            "start-work",
            Some("state-start"),
            Some("state-done"),
            &labels,
            &states,
        )
        .unwrap(),
    };
    for delta in [0, 300_000_000] {
        assert!(observation_is_current(
            &observation,
            &b,
            UtcTimestamp::from_unix_timestamp_micros(1_000_000 + delta).unwrap()
        ));
    }
    for delta in [-1, 300_000_001] {
        assert!(!observation_is_current(
            &observation,
            &b,
            UtcTimestamp::from_unix_timestamp_micros(1_000_000 + delta).unwrap()
        ));
    }
    let now = observation.observed_at;
    macro_rules! invalidates {
        ($field:ident, $value:expr) => {{
            let mut changed = b.clone();
            changed.$field = $value;
            assert!(
                !observation_is_current(&observation, &changed, now),
                stringify!($field)
            );
        }};
    }
    invalidates!(organization_id, OrganizationId::generate());
    invalidates!(project_id, ProjectId::generate());
    invalidates!(project_revision, Revision::new(5).unwrap());
    invalidates!(settings_id, SettingsRevisionId::generate());
    invalidates!(plane_connection_id, ProviderConnectionId::generate());
    invalidates!(plane_connection_revision, Revision::new(3).unwrap());
    invalidates!(plane_credential_version, CredentialVersionId::generate());
    invalidates!(plane_scope, scope());
    invalidates!(github_connection_id, ProviderConnectionId::generate());
    invalidates!(github_connection_revision, Revision::new(4).unwrap());
    invalidates!(github_repository_id, 43);
    invalidates!(
        github_repository_observation,
        Some(linex_domain::ConnectionOperationId::generate())
    );
    invalidates!(
        webhook_secret_version,
        Some(CredentialVersionId::generate())
    );
    invalidates!(webhook_secret_version, None);
}

#[test]
fn successful_provider_setup_and_signed_delivery_never_clear_later_package_gates() {
    use super::{service::SetupOverview, webhook::ProjectWebhookConfiguration};
    use crate::projects::{ProjectReadinessBlocker as B, project_readiness};
    let scope = scope();
    let (labels, states) = catalogs(&scope);
    let validation = validate_plane_setup(
        &scope,
        "start-work",
        Some("state-start"),
        Some("state-done"),
        &labels,
        &states,
    )
    .unwrap();
    for current in [false, true] {
        for secret in [false, true] {
            for authenticated in [false, true] {
                let mut report = SetupOverview {
                    ingestion_available: false,
                    webhook: ProjectWebhookConfiguration {
                        project_revision: Revision::new(1).unwrap(),
                        locator: None,
                        secret_number: secret.then(|| Revision::new(1).unwrap()),
                        replaced_at: None,
                        last_authenticated_at: authenticated
                            .then(|| UtcTimestamp::from_unix_timestamp_micros(1).unwrap()),
                    },
                    latest_operation: None,
                    observed_at: None,
                    observation_current: current,
                    github: Some(git::GitSetupResult {
                        reference: crate::ports::providers::RefName::new("main").unwrap(),
                        commit: crate::ports::providers::CommitId::new("e".repeat(40)).unwrap(),
                        archived: false,
                        disabled: false,
                        missing_permissions: vec![],
                        ruleset_signatures_required: false,
                    }),
                    github_error: None,
                    plane: Some(plane::PlaneSetupResult {
                        validation: validation.clone(),
                        labels: labels.clone(),
                        states: states.clone(),
                        manual_labels: vec![],
                        uncertain_labels: vec![],
                    }),
                };
                let mut blockers = project_readiness(true, true, true);
                apply_setup_readiness(&mut blockers, &report);
                assert_eq!(blockers.contains(&B::GitHubSelectionUnavailable), !current);
                for blocker in [
                    B::CodexCredentialPending,
                    B::MachineSelectionPending,
                    B::SecretValidationPending,
                    B::PlaneIngestionPending,
                ] {
                    assert!(blockers.contains(&blocker));
                }
                let mut available = project_readiness(true, true, true);
                report.ingestion_available = true;
                apply_setup_readiness(&mut available, &report);
                assert_eq!(
                    available,
                    blockers
                        .iter()
                        .copied()
                        .filter(|blocker| *blocker != B::PlaneIngestionPending)
                        .collect::<Vec<_>>(),
                );
                assert_eq!(blockers.contains(&B::PlaneSetupPending), !current);
                assert_eq!(blockers.contains(&B::PlaneWebhookSecretMissing), !secret);
                assert_eq!(
                    blockers.contains(&B::PlaneWebhookUnverified),
                    !authenticated
                );
                assert!(!blockers.is_empty());
            }
        }
    }
}
