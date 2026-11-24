use crate::ports::providers::{ExternalId, UntrustedText, WorkItem, WorkItemState};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Eligibility {
    Eligible,
    TriggerMissing,
    ItemClosed,
    TitleMissing,
    DescriptionMissing,
    UnrecognizedAssignee,
    TaskExists,
    OrganizationNotSchedulable,
    ProjectNotSchedulable,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SchedulingAuthority {
    Current,
    OrganizationBlocked,
    ProjectBlocked,
}

pub struct EligibilityFacts<'a> {
    pub item: &'a WorkItem,
    pub trigger_label: &'a ExternalId,
    pub automation_identity: Option<&'a ExternalId>,
    pub existing_task: bool,
    pub authority: SchedulingAuthority,
}

/// Evaluate current provider and repository facts without resolving a human
/// identity. The database must still enforce lifetime task uniqueness.
#[must_use]
pub fn evaluate_eligibility(facts: &EligibilityFacts<'_>) -> Eligibility {
    let item = facts.item;
    match facts.authority {
        SchedulingAuthority::OrganizationBlocked => return Eligibility::OrganizationNotSchedulable,
        SchedulingAuthority::ProjectBlocked => return Eligibility::ProjectNotSchedulable,
        SchedulingAuthority::Current => {}
    }
    // Linex status effects are attached to existing tasks, including terminal
    // tasks. The lifetime identity applies to those observations as well.
    if facts.existing_task {
        return Eligibility::TaskExists;
    }
    if !item.labels.contains(facts.trigger_label) {
        return Eligibility::TriggerMissing;
    }
    if item.state != WorkItemState::Open {
        return Eligibility::ItemClosed;
    }
    if item.title.as_str().trim().is_empty() {
        return Eligibility::TitleMissing;
    }
    if item.description.as_ref().is_none_or(empty_description) {
        return Eligibility::DescriptionMissing;
    }
    if item
        .assignees
        .iter()
        .any(|id| Some(id) != facts.automation_identity)
    {
        return Eligibility::UnrecognizedAssignee;
    }
    Eligibility::Eligible
}

fn empty_description(description: &UntrustedText) -> bool {
    // Plane's blank editor can emit an empty paragraph and a line break.
    const EMPTY_MARKUP: [&str; 7] = ["<p>", "</p>", "<br>", "<br/>", "<br />", "&nbsp;", "&#160;"];
    let mut remaining = description.as_str().trim();
    while let Some(rest) = EMPTY_MARKUP
        .iter()
        .find_map(|prefix| remaining.strip_prefix(prefix))
    {
        remaining = rest.trim_start();
    }
    remaining.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ports::providers::{ObservationIdentity, Resource, ResourceScope};
    use linex_domain::{OrganizationId, ProviderConnectionId};

    fn id(value: &str) -> ExternalId {
        ExternalId::new(value).unwrap()
    }

    struct Scenario {
        item: WorkItem,
        automation: Option<ExternalId>,
        exists: bool,
        authority: SchedulingAuthority,
    }

    #[test]
    #[allow(
        clippy::too_many_lines,
        reason = "the complete eligibility matrix shares the same fixture"
    )]
    fn all_specification_eligibility_conditions() {
        use Eligibility::{
            DescriptionMissing, Eligible, ItemClosed, OrganizationNotSchedulable,
            ProjectNotSchedulable, TaskExists, TitleMissing, TriggerMissing, UnrecognizedAssignee,
        };
        type Case = (fn(&mut Scenario), Eligibility);
        let trigger = id("trigger");
        let initial = WorkItem {
            resource: Resource {
                scope: ResourceScope {
                    organization_id: OrganizationId::generate(),
                    connection_id: ProviderConnectionId::generate(),
                    namespace: id("synthetic-workspace/project"),
                },
                id: id("work-item"),
            },
            title: UntrustedText::new("Example title").unwrap(),
            list_metadata: crate::workflow::queries::TicketListMetadata::default(),
            description: Some(UntrustedText::new("<p>Example request</p>").unwrap()),
            state: WorkItemState::Open,
            assignees: vec![],
            labels: vec![trigger.clone()],
            observation: ObservationIdentity {
                delivery_id: None,
                resource_version: None,
                provider_updated_at: None,
            },
        };
        let cases: &[Case] = &[
            (|_| {}, Eligible),
            (
                |s| s.item.labels = vec![id("linex:running")],
                TriggerMissing,
            ),
            (|s| s.item.state = WorkItemState::Completed, ItemClosed),
            (|s| s.item.state = WorkItemState::Canceled, ItemClosed),
            (
                |s| s.item.title = UntrustedText::new(" \n").unwrap(),
                TitleMissing,
            ),
            (|s| s.item.description = None, DescriptionMissing),
            (
                |s| s.item.description = Some(UntrustedText::new(" \n").unwrap()),
                DescriptionMissing,
            ),
            (
                |s| s.item.description = Some(UntrustedText::new("<p>&nbsp;<br /></p>").unwrap()),
                DescriptionMissing,
            ),
            (
                |s| s.item.assignees.push(id("automation")),
                UnrecognizedAssignee,
            ),
            (
                |s| {
                    s.automation = Some(id("automation"));
                    s.item.assignees.push(id("automation"));
                },
                Eligible,
            ),
            (
                |s| {
                    s.automation = Some(id("automation"));
                    s.item.assignees.push(id("unknown"));
                },
                UnrecognizedAssignee,
            ),
            (
                |s| {
                    s.automation = Some(id("automation"));
                    s.item.assignees = vec![id("automation"), id("human")];
                },
                UnrecognizedAssignee,
            ),
            (|s| s.exists = true, TaskExists),
            (
                |s| s.authority = SchedulingAuthority::OrganizationBlocked,
                OrganizationNotSchedulable,
            ),
            (
                |s| s.authority = SchedulingAuthority::ProjectBlocked,
                ProjectNotSchedulable,
            ),
        ];
        for (setup, expected) in cases {
            let mut scenario = Scenario {
                item: initial.clone(),
                automation: None,
                exists: false,
                authority: SchedulingAuthority::Current,
            };
            setup(&mut scenario);
            assert_eq!(
                evaluate_eligibility(&EligibilityFacts {
                    item: &scenario.item,
                    trigger_label: &trigger,
                    automation_identity: scenario.automation.as_ref(),
                    existing_task: scenario.exists,
                    authority: scenario.authority,
                }),
                *expected
            );
        }
    }
}
