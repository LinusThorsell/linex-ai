use super::{
    BoxFuture, Deserialize, EffectCertainty, EffectReceipt, ExternalId, FailureKind, Observation,
    Operation, PageRequest, PlaneAdapter, PlaneRequest, ProviderFailure, ProviderPage,
    ProviderResult, RateObservation, RequestPriority, Resource, ResourceScope, TenantContext,
    failure, request_failure, split_project_scope, validate_uuid,
};
use linex_application::ports::providers::{
    CreateTicketLabel, EffectDeduplication, TicketLabel, TicketLabelName, TicketSetupProvider,
    TicketState, TicketStateGroup,
};

#[derive(Deserialize)]
struct LabelDto {
    id: String,
    name: String,
    project: Option<String>,
}
#[derive(Deserialize)]
struct SetupStateDto {
    id: String,
    name: String,
    group: String,
    project: Option<String>,
}

fn resource(
    scope: &ResourceScope,
    id: String,
    project: Option<&str>,
    op: Operation,
) -> Result<Resource, ProviderFailure> {
    validate_uuid(&id, op)
        .map_err(|_| failure(op, FailureKind::InvalidData, RateObservation::default()))?;
    let (_, expected) = split_project_scope(scope, op)?;
    if project.is_some_and(|id| id != expected) {
        return Err(failure(
            op,
            FailureKind::InvalidData,
            RateObservation::default(),
        ));
    }
    Ok(Resource {
        scope: scope.clone(),
        id: ExternalId::new(id)
            .map_err(|_| failure(op, FailureKind::InvalidData, RateObservation::default()))?,
    })
}
fn label(
    dto: LabelDto,
    scope: &ResourceScope,
    op: Operation,
) -> Result<TicketLabel, ProviderFailure> {
    if dto.name.trim() != dto.name {
        return Err(failure(
            op,
            FailureKind::InvalidData,
            RateObservation::default(),
        ));
    }
    Ok(TicketLabel {
        resource: resource(scope, dto.id, dto.project.as_deref(), op)?,
        name: TicketLabelName::new(dto.name)
            .map_err(|_| failure(op, FailureKind::InvalidData, RateObservation::default()))?,
    })
}
fn path(scope: &ResourceScope, collection: &str, op: Operation) -> Result<String, ProviderFailure> {
    let (workspace, project) = split_project_scope(scope, op)?;
    Ok(format!(
        "api/v1/workspaces/{workspace}/projects/{project}/{collection}/"
    ))
}

impl TicketSetupProvider for PlaneAdapter {
    fn list_labels<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketLabel>>> {
        Box::pin(async move {
            let op = Operation::TicketLabels;
            let response = self
                .page::<LabelDto>(context, scope, &path(scope, "labels", op)?, page, op)
                .await?;
            let items = response
                .value
                .items
                .into_iter()
                .map(|dto| label(dto, scope, op))
                .collect::<Result<_, _>>()?;
            Ok(Observation {
                value: ProviderPage {
                    items,
                    next: response.value.next,
                },
                metadata: response.metadata,
            })
        })
    }
    fn list_states<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        page: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<TicketState>>> {
        Box::pin(async move {
            let op = Operation::TicketStates;
            let response = self
                .page::<SetupStateDto>(context, scope, &path(scope, "states", op)?, page, op)
                .await?;
            let items = response
                .value
                .items
                .into_iter()
                .map(|dto| {
                    let invalid =
                        || failure(op, FailureKind::InvalidData, RateObservation::default());
                    Ok(TicketState {
                        resource: resource(scope, dto.id, dto.project.as_deref(), op)?,
                        name: TicketLabelName::new(dto.name).map_err(|_| invalid())?,
                        group: match dto.group.as_str() {
                            "backlog" => TicketStateGroup::Backlog,
                            "unstarted" => TicketStateGroup::Unstarted,
                            "started" => TicketStateGroup::Started,
                            "completed" => TicketStateGroup::Completed,
                            "cancelled" => TicketStateGroup::Canceled,
                            _ => return Err(invalid()),
                        },
                    })
                })
                .collect::<Result<_, _>>()?;
            Ok(Observation {
                value: ProviderPage {
                    items,
                    next: response.value.next,
                },
                metadata: response.metadata,
            })
        })
    }
    fn create_label(
        &self,
        context: TenantContext,
        request: CreateTicketLabel,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let op = Operation::TicketLabelCreate;
            let path = path(&request.scope, "labels", op)?;
            if context.organization_id() != request.scope.organization_id {
                return Err(failure(op, FailureKind::Denied, RateObservation::default()));
            }
            let permit = self
                .access
                .authorize(context, &request.scope, RequestPriority::Routine)
                .await?;
            // Plane v1 has no documented native idempotency guarantee. The
            // application persists its intent before this single request.
            let body = serde_json::json!({"name": request.name.as_str(), "color": "#6366f1"});
            let response = self
                .request_permit(
                    context,
                    &request.scope,
                    PlaneRequest {
                        path: &path,
                        query: &[],
                        operation: op,
                        body: Some(&body),
                    },
                    permit,
                )
                .await?;
            let parsed = serde_json::from_value(response.value).map_err(|_| {
                request_failure(
                    op,
                    FailureKind::InvalidData,
                    response.metadata.rate.clone(),
                    true,
                )
            })?;
            let label = label(parsed, &request.scope, op).map_err(|mut error| {
                error.certainty = EffectCertainty::Unknown;
                error
            })?;
            if label.name != request.name {
                return Err(request_failure(
                    op,
                    FailureKind::InvalidData,
                    response.metadata.rate,
                    true,
                ));
            }
            Ok(Observation {
                value: EffectReceipt {
                    effect_id: request.effect_id,
                    provider_id: label.resource.id,
                    deduplication: EffectDeduplication::NotGuaranteed,
                },
                metadata: response.metadata,
            })
        })
    }
}
