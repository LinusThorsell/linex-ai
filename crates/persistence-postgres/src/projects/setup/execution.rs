use super::{
    access, failure,
    operations::{current, matches_binding, read_operation},
};
use crate::{
    PostgresPersistence,
    projects::{Access, Tx, audit, begin, load},
};
use linex_application::project_setup::policy::{self, LabelDisposition};
use linex_application::{
    BoxFuture, TenancyFailure,
    connections::{
        CredentialBinding, CredentialType, EncryptedCredential,
        limiter::{Admission, RatePolicy, RequestPriority, Reservation},
    },
    ports::providers::{
        EffectCertainty, EffectReceipt, FailureKind, Operation, ProviderFailure, ProviderKind,
        ProviderMetadata, ProviderResult, RateObservation, TicketLabelName,
    },
    project_setup::{
        plane::{LabelAdmission, PlaneSetupResult},
        service::{SetupAuthority, SetupCredentialCheckout, SetupExecutionRepository, SetupLease},
    },
};
use linex_domain::{AdministrativeReason, ConnectionOperationId, ProviderEffectId, UtcTimestamp};
use serde_json::json;
use sqlx::Row;

fn db(_: sqlx::Error) -> TenancyFailure {
    TenancyFailure::Unavailable
}
fn invalid<T>(_: T) -> TenancyFailure {
    TenancyFailure::Internal
}
fn provider(error: TenancyFailure) -> ProviderFailure {
    ProviderFailure {
        kind: if error == TenancyFailure::Unavailable {
            FailureKind::Transient
        } else {
            FailureKind::Denied
        },
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(ProviderMetadata {
            provider: ProviderKind::Ticket,
            operation: Operation::TicketLabels,
            request_id: None,
            delivery_id: None,
            action_id: None,
            requested_version: None,
            observed_version: None,
            rate: RateObservation::default(),
        }),
    }
}
fn parse_disposition(value: &str) -> Result<LabelDisposition, TenancyFailure> {
    match value {
        "uncertain" => Ok(LabelDisposition::Uncertain),
        "rejected" => Ok(LabelDisposition::Rejected),
        "reported_success" => Ok(LabelDisposition::ReportedSuccess),
        "permission_denied" => Ok(LabelDisposition::PermissionDenied),
        "observed" => Ok(LabelDisposition::Observed),
        _ => Err(TenancyFailure::Internal),
    }
}
pub(super) async fn admitted<'a>(
    p: &'a PostgresPersistence,
    authority: &SetupAuthority,
    l: &SetupLease,
) -> Result<(Tx<'a>, Access), TenancyFailure> {
    if authority.organization_id()? != l.binding.organization_id
        || authority.project_id()? != l.binding.project_id
    {
        return Err(TenancyFailure::Forbidden);
    }
    let a = access(authority.clone());
    let org = l.binding.organization_id;
    let project = l.binding.project_id;
    let mut tx = begin(p, &a, Some(project), false).await.map_err(failure)?;
    load(&mut tx, org, project).await.map_err(failure)?;
    let row = read_operation(&mut tx, org, project, l.operation_id).await?;
    let (binding, _) = current(&mut tx, org, project)
        .await
        .map_err(|_| TenancyFailure::Forbidden)?;
    let now = UtcTimestamp::from_offset_datetime(row.try_get("observed_now").map_err(invalid)?)
        .map_err(invalid)?;
    let lease = row
        .try_get::<Option<time::OffsetDateTime>, _>("lease_until")
        .map_err(invalid)?
        .map(UtcTimestamp::from_offset_datetime)
        .transpose()
        .map_err(invalid)?;
    if binding != l.binding
        || !matches_binding(&row, &binding)?
        || row.try_get::<i64, _>("fence").map_err(invalid)? != l.fence
        || row
            .try_get::<Option<i64>, _>("provider_generation")
            .map_err(invalid)?
            != Some(l.provider_generation)
        || row.try_get::<&str, _>("state").map_err(invalid)? != "running"
        || lease.is_none_or(|t| t <= now)
        || row
            .try_get::<uuid::Uuid, _>("actor_user_id")
            .map_err(invalid)?
            != a.actor().as_uuid()
        || row
            .try_get::<Option<&str>, _>("administrative_reason")
            .map_err(invalid)?
            != a.reason().map(AdministrativeReason::as_str)
    {
        return Err(TenancyFailure::Forbidden);
    }
    sqlx::query("SELECT pg_catalog.set_config('linex.project_setup_operation_id',$1,true)")
        .bind(l.operation_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(db)?;
    let provider_current=sqlx::query_scalar::<_,bool>("SELECT true FROM linex.project_setup_provider_leases WHERE organization_id=$1 AND plane_connection_id=$2 AND plane_namespace=$3 AND operation_id=$4 AND generation=$5 AND lease_until>clock_timestamp() FOR UPDATE")
        .bind(org.as_uuid()).bind(binding.plane_connection_id.as_uuid()).bind(binding.plane_scope.namespace.as_str()).bind(l.operation_id.as_uuid()).bind(l.provider_generation).fetch_optional(&mut *tx).await.map_err(db)?.unwrap_or(false);
    if !provider_current {
        return Err(TenancyFailure::Forbidden);
    }
    Ok((tx, a))
}
impl SetupExecutionRepository for PostgresPersistence {
    fn git_admit(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<Admission, TenancyFailure>> {
        Box::pin(super::git::admit(self, a, l, policy))
    }
    fn git_observe(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(super::git::observe(
            self,
            a,
            l,
            reservation,
            rate,
            throttled,
        ))
    }
    fn claim(
        &self,
        a: SetupAuthority,
        id: ConnectionOperationId,
    ) -> BoxFuture<'_, Result<Option<SetupLease>, TenancyFailure>> {
        Box::pin(self.setup_claim(a, id))
    }
    fn recheck(
        &self,
        a: SetupAuthority,
        l: SetupLease,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let (tx, _) = admitted(self, &a, &l).await?;
            tx.commit().await.map_err(db)
        })
    }
    fn checkout(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        policy: RatePolicy,
    ) -> BoxFuture<'_, Result<SetupCredentialCheckout, ProviderFailure>> {
        Box::pin(async move {
            let (mut tx, access) = admitted(self, &a, &l).await.map_err(provider)?;
            let org = l.binding.organization_id;
            let connection = l.binding.plane_connection_id;
            let (mut state, now) = crate::connections::rate_state(&mut tx, org, connection)
                .await
                .map_err(provider)?;
            let admission = linex_application::connections::limiter::reserve(
                &mut state,
                policy,
                now,
                RequestPriority::Routine,
            )
            .map_err(provider)?;
            crate::connections::save_rate(&mut tx, org, connection, state)
                .await
                .map_err(provider)?;
            let reservation = match admission {
                Admission::Reserved(r) => r,
                Admission::WaitUntil(reset) => {
                    tx.commit().await.map_err(db).map_err(provider)?;
                    let mut error = provider(TenancyFailure::Unavailable);
                    error.kind = FailureKind::Throttled;
                    error.metadata.rate = RateObservation {
                        remaining: Some(0),
                        reset_at: Some(reset),
                        retry_after_seconds: None,
                    };
                    return Err(error);
                }
            };
            let row=sqlx::query("SELECT algorithm,key_version,nonce,ciphertext FROM linex.plane_credential_versions WHERE organization_id=$1 AND connection_id=$2 AND id=$3")
                .bind(org.as_uuid()).bind(connection.as_uuid()).bind(l.binding.plane_credential_version.as_uuid()).fetch_optional(&mut *tx).await.map_err(db).map_err(provider)?.ok_or_else(||provider(TenancyFailure::Forbidden))?;
            let encrypted = EncryptedCredential {
                algorithm: row
                    .try_get("algorithm")
                    .map_err(invalid)
                    .map_err(provider)?,
                key_version: row
                    .try_get("key_version")
                    .map_err(invalid)
                    .map_err(provider)?,
                nonce: row.try_get("nonce").map_err(invalid).map_err(provider)?,
                ciphertext: row
                    .try_get("ciphertext")
                    .map_err(invalid)
                    .map_err(provider)?,
            };
            audit(
                &mut tx,
                &access,
                l.binding.project_id,
                "project.setup.credential_use",
                None,
                Some(json!({"connection_id":connection,"operation_id":l.operation_id})),
            )
            .await
            .map_err(failure)
            .map_err(provider)?;
            tx.commit().await.map_err(db).map_err(provider)?;
            Ok(SetupCredentialCheckout {
                binding: CredentialBinding {
                    organization_id: org,
                    connection_id: connection,
                    version_id: l.binding.plane_credential_version,
                    credential_type: CredentialType::TicketApiKey,
                },
                encrypted,
                reservation,
            })
        })
    }
    fn observe_rate(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        reservation: Reservation,
        rate: RateObservation,
        throttled: bool,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            let (mut tx, _) = admitted(self, &a, &l).await.map_err(provider)?;
            let org = l.binding.organization_id;
            let connection = l.binding.plane_connection_id;
            let (mut state, now) = crate::connections::rate_state(&mut tx, org, connection)
                .await
                .map_err(provider)?;
            linex_application::connections::limiter::observe(
                &mut state,
                reservation,
                &rate,
                throttled,
                now,
            )
            .map_err(provider)?;
            crate::connections::save_rate(&mut tx, org, connection, state)
                .await
                .map_err(provider)?;
            tx.commit().await.map_err(db).map_err(provider)
        })
    }
    fn prepare_label(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        name: TicketLabelName,
    ) -> BoxFuture<'_, Result<LabelAdmission, ProviderFailure>> {
        Box::pin(async move {
            let (mut tx, access) = admitted(self, &a, &l).await.map_err(provider)?;
            if !linex_application::project_setup::required_labels(&l.trigger_label)
                .map_err(|_| provider(TenancyFailure::InvalidInput))?
                .contains(&name)
            {
                return Err(provider(TenancyFailure::Forbidden));
            }
            let existing=sqlx::query_scalar::<_,String>("SELECT disposition FROM linex.project_setup_label_coordination WHERE organization_id=$1 AND plane_connection_id=$2 AND plane_namespace=$3 AND label_name=$4 FOR UPDATE")
                .bind(l.binding.organization_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(l.binding.plane_scope.namespace.as_str()).bind(name.as_str()).fetch_optional(&mut *tx).await.map_err(db).map_err(provider)?;
            if !policy::may_send_label(
                existing
                    .as_deref()
                    .map(parse_disposition)
                    .transpose()
                    .map_err(provider)?,
            ) {
                tx.commit().await.map_err(db).map_err(provider)?;
                return Ok(LabelAdmission::Reconcile);
            }
            let effect = ProviderEffectId::generate();
            sqlx::query("INSERT INTO linex.project_setup_label_intents(id,organization_id,project_id,operation_id,plane_connection_id,plane_namespace,label_name,disposition,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,'uncertain',clock_timestamp())")
                .bind(effect.as_uuid()).bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(l.binding.plane_scope.namespace.as_str()).bind(name.as_str()).execute(&mut *tx).await.map_err(db).map_err(provider)?;
            sqlx::query("INSERT INTO linex.project_setup_label_coordination(organization_id,plane_connection_id,plane_namespace,label_name,effect_id,disposition) VALUES ($1,$2,$3,$4,$5,'uncertain') ON CONFLICT(organization_id,plane_connection_id,plane_namespace,label_name) DO UPDATE SET effect_id=EXCLUDED.effect_id,disposition='uncertain',observed_id=NULL,observed_at=NULL")
                .bind(l.binding.organization_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(l.binding.plane_scope.namespace.as_str()).bind(name.as_str()).bind(effect.as_uuid()).execute(&mut *tx).await.map_err(db).map_err(provider)?;
            audit(
                &mut tx,
                &access,
                l.binding.project_id,
                "project.setup.label_intent",
                None,
                Some(json!({"effect_id":effect,"operation_id":l.operation_id})),
            )
            .await
            .map_err(failure)
            .map_err(provider)?;
            tx.commit().await.map_err(db).map_err(provider)?;
            Ok(LabelAdmission::Send(effect))
        })
    }
    fn record_catalog(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        labels: Vec<linex_application::ports::providers::TicketLabel>,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            let validation = linex_application::project_setup::validate_plane_setup(
                &l.binding.plane_scope,
                &l.trigger_label,
                None,
                None,
                &labels,
                &[],
            )
            .map_err(|_| provider(TenancyFailure::InvalidInput))?;
            let (mut tx, access) = admitted(self, &a, &l).await.map_err(provider)?;
            let mut observed = Vec::new();
            for label in validation.labels {
                if let [id] = label.observed_ids.as_slice() {
                    let effect=sqlx::query_scalar::<_,uuid::Uuid>("UPDATE linex.project_setup_label_coordination SET disposition='observed',observed_id=$5,observed_at=clock_timestamp() WHERE organization_id=$1 AND plane_connection_id=$2 AND plane_namespace=$3 AND label_name=$4 AND (disposition<>'observed' OR observed_id IS DISTINCT FROM $5) RETURNING effect_id")
                        .bind(l.binding.organization_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(l.binding.plane_scope.namespace.as_str()).bind(label.name.as_str()).bind(id.as_str()).fetch_optional(&mut *tx).await.map_err(db).map_err(provider)?;
                    if let Some(effect) = effect {
                        observed
                            .push(json!({"effect_id":effect.to_string(),"label_id":id.as_str()}));
                    }
                }
            }
            if !observed.is_empty() {
                audit(
                    &mut tx,
                    &access,
                    l.binding.project_id,
                    "project.setup.labels_observed",
                    None,
                    Some(json!({"observations":observed})),
                )
                .await
                .map_err(failure)
                .map_err(provider)?;
            }
            tx.commit().await.map_err(db).map_err(provider)
        })
    }
    fn record_label(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        effect: ProviderEffectId,
        result: ProviderResult<EffectReceipt>,
    ) -> BoxFuture<'_, Result<(), ProviderFailure>> {
        Box::pin(async move {
            let (mut tx, access) = admitted(self, &a, &l).await.map_err(provider)?;
            let (disposition, provider_id) =
                policy::label_result(effect, &result).map_err(provider)?;
            let disposition = disposition.as_str();
            let provider_id = provider_id
                .as_ref()
                .map(linex_application::ports::providers::ExternalId::as_str);
            let exists=sqlx::query_scalar::<_,bool>("SELECT EXISTS(SELECT 1 FROM linex.project_setup_label_intents WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND operation_id=$4)")
                .bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(effect.as_uuid()).bind(l.operation_id.as_uuid()).fetch_one(&mut *tx).await.map_err(db).map_err(provider)?;
            if !exists {
                return Err(provider(TenancyFailure::Forbidden));
            }
            let inserted=sqlx::query("INSERT INTO linex.project_setup_label_results(effect_id,organization_id,project_id,disposition,provider_id,observed_at) VALUES ($1,$2,$3,$4,$5,clock_timestamp()) ON CONFLICT(effect_id) DO NOTHING")
                .bind(effect.as_uuid()).bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(disposition).bind(provider_id).execute(&mut *tx).await.map_err(db).map_err(provider)?.rows_affected();
            if inserted == 0 {
                let same=sqlx::query_scalar::<_,bool>("SELECT disposition=$4 AND provider_id IS NOT DISTINCT FROM $5 FROM linex.project_setup_label_results WHERE organization_id=$1 AND project_id=$2 AND effect_id=$3")
                    .bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(effect.as_uuid()).bind(disposition).bind(provider_id).fetch_one(&mut *tx).await.map_err(db).map_err(provider)?;
                if !same {
                    return Err(provider(TenancyFailure::Forbidden));
                }
            } else {
                sqlx::query("UPDATE linex.project_setup_label_intents SET disposition=$4 WHERE organization_id=$1 AND project_id=$2 AND id=$3")
                    .bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(effect.as_uuid()).bind(disposition).execute(&mut *tx).await.map_err(db).map_err(provider)?;
                sqlx::query("UPDATE linex.project_setup_label_coordination SET disposition=$4,observed_id=NULL,observed_at=NULL WHERE organization_id=$1 AND plane_connection_id=$2 AND effect_id=$3")
                    .bind(l.binding.organization_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(effect.as_uuid()).bind(disposition).execute(&mut *tx).await.map_err(db).map_err(provider)?;
                audit(
                    &mut tx,
                    &access,
                    l.binding.project_id,
                    "project.setup.label_result",
                    None,
                    Some(json!({"effect_id":effect,"result":disposition})),
                )
                .await
                .map_err(failure)
                .map_err(provider)?;
            }
            tx.commit().await.map_err(db).map_err(provider)
        })
    }
    fn complete_plane(
        &self,
        a: SetupAuthority,
        l: SetupLease,
        result: Result<PlaneSetupResult, ProviderFailure>,
        github: Option<
            Result<linex_application::project_setup::git::GitSetupResult, ProviderFailure>,
        >,
        retry_delay: Option<u32>,
    ) -> BoxFuture<'_, Result<(), TenancyFailure>> {
        Box::pin(async move {
            let (mut tx, access) = admitted(self, &a, &l).await?;
            let decision = policy::completion(result.as_ref().err(), retry_delay, l.attempt);
            if let Ok(result) = result {
                let labels = result
                    .labels
                    .iter()
                    .map(
                        |label| json!({"id":label.resource.id.as_str(),"name":label.name.as_str()}),
                    )
                    .collect::<Vec<_>>();
                let states=result.states.iter().map(|state|json!({"id":state.resource.id.as_str(),"name":state.name.as_str(),"group":match state.group {linex_application::ports::providers::TicketStateGroup::Backlog=>"backlog",linex_application::ports::providers::TicketStateGroup::Unstarted=>"unstarted",linex_application::ports::providers::TicketStateGroup::Started=>"started",linex_application::ports::providers::TicketStateGroup::Completed=>"completed",linex_application::ports::providers::TicketStateGroup::Canceled=>"canceled"}})).collect::<Vec<_>>();
                let (github, github_error) = super::git::encode(github);
                sqlx::query("INSERT INTO linex.project_setup_observations(operation_id,organization_id,project_id,observed_at,labels,states,manual_labels,uncertain_labels,github,github_error) VALUES ($1,$2,$3,clock_timestamp(),$4::jsonb,$5::jsonb,$6::jsonb,$7::jsonb,$8::jsonb,$9)")
                        .bind(l.operation_id.as_uuid()).bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(json!(labels).to_string()).bind(json!(states).to_string()).bind(json!(result.manual_labels.iter().map(TicketLabelName::as_str).collect::<Vec<_>>()).to_string()).bind(json!(result.uncertain_labels.iter().map(TicketLabelName::as_str).collect::<Vec<_>>()).to_string()).bind(github).bind(github_error).execute(&mut *tx).await.map_err(db)?;
            }
            let state = decision.state.as_str();
            let error = decision
                .error
                .map(linex_application::project_setup::service::SetupFailureCode::as_str);
            let retry = decision.retry;
            let reset = decision.reset;
            let updated=sqlx::query("UPDATE linex.project_setup_operations SET state=$4,error_code=$5,lease_until=NULL,retry_at=CASE WHEN $6::integer IS NULL THEN NULL ELSE GREATEST(clock_timestamp()+make_interval(secs=>$6),$7) END,finished_at=CASE WHEN $4='pending' THEN NULL ELSE clock_timestamp() END WHERE organization_id=$1 AND project_id=$2 AND id=$3 AND fence=$8 AND lease_until>clock_timestamp()")
                .bind(l.binding.organization_id.as_uuid()).bind(l.binding.project_id.as_uuid()).bind(l.operation_id.as_uuid()).bind(state).bind(error).bind(retry.map(i32::try_from).transpose().map_err(invalid)?).bind(reset.map(UtcTimestamp::as_offset_datetime)).bind(l.fence).execute(&mut *tx).await.map_err(db)?.rows_affected();
            if updated != 1 {
                return Err(TenancyFailure::Forbidden);
            }
            audit(
                &mut tx,
                &access,
                l.binding.project_id,
                "project.setup.complete",
                None,
                Some(json!({"operation_id":l.operation_id,"state":state,"error":error})),
            )
            .await
            .map_err(failure)?;
            sqlx::query("UPDATE linex.project_setup_provider_leases SET lease_until=clock_timestamp() WHERE organization_id=$1 AND plane_connection_id=$2 AND plane_namespace=$3 AND operation_id=$4 AND generation=$5")
                .bind(l.binding.organization_id.as_uuid()).bind(l.binding.plane_connection_id.as_uuid()).bind(l.binding.plane_scope.namespace.as_str()).bind(l.operation_id.as_uuid()).bind(l.provider_generation).execute(&mut *tx).await.map_err(db)?;
            tx.commit().await.map_err(db)
        })
    }
}
