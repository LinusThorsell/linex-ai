//! Synthetic storage for real application/HTTP ingress tests.
use linex_application::{
    BoxFuture, TenantContext,
    ports::providers::{
        EffectCertainty, EffectDeduplication, EffectReceipt, ExternalId, FailureKind, ObjectKey,
        ObjectMetadata, ObjectReceipt, ObjectStore, Observation, Operation, ProviderFailure,
        ProviderKind, ProviderMetadata, ProviderResult, PutObject, RateObservation, ResourceScope,
        StoredObject,
    },
};
use linex_domain::ProviderEffectId;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

#[derive(Default)]
pub struct WebhookObjects {
    stored: Mutex<HashMap<ObjectKey, (ResourceScope, StoredObject)>>,
    pub fail_next: AtomicBool,
}

pub fn metadata(operation: Operation, provider: ProviderKind) -> ProviderMetadata {
    ProviderMetadata {
        provider,
        operation,
        request_id: None,
        delivery_id: None,
        action_id: None,
        requested_version: None,
        observed_version: None,
        rate: RateObservation::default(),
    }
}

pub fn failure(kind: FailureKind, operation: Operation, provider: ProviderKind) -> ProviderFailure {
    ProviderFailure {
        kind,
        certainty: EffectCertainty::Rejected,
        metadata: Box::new(metadata(operation, provider)),
    }
}

fn effect(id: ProviderEffectId) -> EffectReceipt {
    EffectReceipt {
        effect_id: id,
        provider_id: ExternalId::new(id.to_string()).unwrap(),
        deduplication: EffectDeduplication::Native,
    }
}

fn check(
    context: TenantContext,
    scope: &ResourceScope,
    op: Operation,
) -> Result<(), ProviderFailure> {
    if context.organization_id() != scope.organization_id {
        return Err(failure(FailureKind::Denied, op, ProviderKind::Object));
    }
    Ok(())
}

impl WebhookObjects {
    pub fn count(&self) -> usize {
        self.stored.lock().unwrap().len()
    }
}

impl ObjectStore for WebhookObjects {
    fn put(
        &self,
        context: TenantContext,
        object: PutObject,
    ) -> BoxFuture<'_, ProviderResult<ObjectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectPut;
            check(context, &object.scope, op)?;
            if self.fail_next.swap(false, Ordering::SeqCst) {
                return Err(failure(FailureKind::Transient, op, ProviderKind::Object));
            }
            let metadata = ObjectMetadata {
                size: object.bytes.as_bytes().len() as u64,
                sha256: Sha256::digest(object.bytes.as_bytes()).into(),
            };
            let mut stored = self.stored.lock().unwrap();
            if stored.get(&object.key).is_some_and(|(scope, existing)| {
                *scope != object.scope || existing.metadata != metadata
            }) {
                return Err(failure(FailureKind::Conflict, op, ProviderKind::Object));
            }
            stored.entry(object.key).or_insert_with(|| {
                (
                    object.scope,
                    StoredObject {
                        metadata: metadata.clone(),
                        bytes: object.bytes,
                    },
                )
            });
            Ok(Observation {
                value: ObjectReceipt {
                    metadata,
                    effect: effect(object.effect_id),
                },
                metadata: self::metadata(op, ProviderKind::Object),
            })
        })
    }

    fn metadata<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<ObjectMetadata>> {
        Box::pin(async move {
            let result = self.read(context, scope, key).await?;
            Ok(Observation {
                value: result.value.metadata,
                metadata: metadata(Operation::ObjectMetadata, ProviderKind::Object),
            })
        })
    }

    fn read<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<StoredObject>> {
        Box::pin(async move {
            let op = Operation::ObjectRead;
            check(context, scope, op)?;
            let stored = self.stored.lock().unwrap();
            let value = stored
                .get(&key)
                .filter(|(bound, _)| bound == scope)
                .map(|(_, object)| object.clone())
                .ok_or_else(|| failure(FailureKind::Missing, op, ProviderKind::Object))?;
            Ok(Observation {
                value,
                metadata: metadata(op, ProviderKind::Object),
            })
        })
    }

    fn delete<'a>(
        &'a self,
        context: TenantContext,
        scope: &'a ResourceScope,
        key: ObjectKey,
        effect_id: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        Box::pin(async move {
            let op = Operation::ObjectDelete;
            check(context, scope, op)?;
            let mut stored = self.stored.lock().unwrap();
            if stored.get(&key).is_some_and(|(bound, _)| bound != scope) {
                return Err(failure(FailureKind::Denied, op, ProviderKind::Object));
            }
            stored.remove(&key);
            Ok(Observation {
                value: effect(effect_id),
                metadata: metadata(op, ProviderKind::Object),
            })
        })
    }
}
