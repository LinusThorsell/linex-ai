//! Applicable setup read contract; each adapter supplies independent exact IDs,
//! names and state groups. No dependency on one fake's resource identifiers.
use super::*;

pub struct CatalogOracle {
    pub labels: Vec<(ExternalId, TicketLabelName)>,
    pub states: Vec<(ExternalId, TicketLabelName, TicketStateGroup)>,
}

pub async fn catalog(
    provider: &impl TicketSetupProvider,
    context: TenantContext,
    scope: &ResourceScope,
    expected: CatalogOracle,
) {
    let mut request = PageRequest {
        limit: PageLimit::new(1).unwrap(),
        continuation: None,
    };
    let mut labels = Vec::new();
    let mut seen = BTreeSet::new();
    loop {
        let result = provider.list_labels(context, scope, request).await.unwrap();
        assert_eq!(result.metadata.provider, ProviderKind::Ticket);
        assert_eq!(result.metadata.operation, Operation::TicketLabels);
        assert!(result.value.items.len() <= 1);
        for label in result.value.items {
            assert_eq!(&label.resource.scope, scope);
            assert!(seen.insert(label.resource.id.clone()));
            labels.push((label.resource.id, label.name));
        }
        assert!(labels.len() <= expected.labels.len());
        match result.value.next {
            None => break,
            Some(next) => {
                request = PageRequest {
                    limit: PageLimit::new(1).unwrap(),
                    continuation: Some(next),
                }
            }
        }
    }
    assert_eq!(labels, expected.labels);
    let mut request = PageRequest {
        limit: PageLimit::new(1).unwrap(),
        continuation: None,
    };
    let mut states = Vec::new();
    seen.clear();
    loop {
        let result = provider.list_states(context, scope, request).await.unwrap();
        assert_eq!(result.metadata.provider, ProviderKind::Ticket);
        assert_eq!(result.metadata.operation, Operation::TicketStates);
        assert!(result.value.items.len() <= 1);
        for state in result.value.items {
            assert_eq!(&state.resource.scope, scope);
            assert!(seen.insert(state.resource.id.clone()));
            states.push((state.resource.id, state.name, state.group));
        }
        assert!(states.len() <= expected.states.len());
        match result.value.next {
            None => break,
            Some(next) => {
                request = PageRequest {
                    limit: PageLimit::new(1).unwrap(),
                    continuation: Some(next),
                }
            }
        }
    }
    assert_eq!(states, expected.states);
}
