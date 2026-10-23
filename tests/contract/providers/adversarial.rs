//! Deliberately broken adapters prove that the reusable suites reject defects.
use super::{
    fake::{BehavioralProvider, Control, FakeFactory},
    *,
};
use linex_application::BoxFuture;
use linex_domain::ProviderEffectId;
use std::sync::atomic::{AtomicBool, Ordering};

/// Keep put receipts correct while making read and metadata agree on bad facts.
pub struct IncorrectObjectMetadataFactory {
    pub only_after_uncertain_put: bool,
}
pub struct IncorrectObjectMetadata {
    inner: BehavioralProvider,
    corrupt_metadata: AtomicBool,
}
impl FixtureFactory for IncorrectObjectMetadataFactory {
    type Port = IncorrectObjectMetadata;
    type Control = Control;
    fn fresh(&self) -> Fixture<Self::Port, Self::Control> {
        let Fixture {
            port,
            control,
            data,
        } = FakeFactory.fresh();
        Fixture {
            port: IncorrectObjectMetadata {
                inner: port,
                corrupt_metadata: AtomicBool::new(!self.only_after_uncertain_put),
            },
            control,
            data,
        }
    }
}
impl IncorrectObjectMetadata {
    fn corrupt(&self, metadata: &mut ObjectMetadata) {
        if self.corrupt_metadata.load(Ordering::Relaxed) {
            *metadata = ObjectMetadata {
                size: 0,
                sha256: [0; 32],
            };
        }
    }
}
impl ObjectStore for IncorrectObjectMetadata {
    fn put(&self, c: TenantContext, i: PutObject) -> BoxFuture<'_, ProviderResult<ObjectReceipt>> {
        Box::pin(async move {
            let result = self.inner.put(c, i).await;
            if result
                .as_ref()
                .is_err_and(|error| error.certainty == EffectCertainty::Unknown)
            {
                self.corrupt_metadata.store(true, Ordering::Relaxed);
            }
            result
        })
    }
    fn metadata<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<ObjectMetadata>> {
        Box::pin(async move {
            let mut result = self.inner.metadata(c, s, k).await?;
            self.corrupt(&mut result.value);
            Ok(result)
        })
    }
    fn read<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<StoredObject>> {
        Box::pin(async move {
            let mut result = self.inner.read(c, s, k).await?;
            self.corrupt(&mut result.value.metadata);
            Ok(result)
        })
    }
    fn delete<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        ObjectStore::delete(&self.inner, c, s, k, e)
    }
}

pub struct BrokenFactory;
pub struct Broken(BehavioralProvider);
impl FixtureFactory for BrokenFactory {
    type Port = Broken;
    type Control = Control;
    fn fresh(&self) -> Fixture<Broken, Control> {
        let Fixture {
            port,
            control,
            data,
        } = FakeFactory.fresh();
        Fixture {
            port: Broken(port),
            control,
            data,
        }
    }
}
impl TicketProvider for Broken {
    fn list_work_items<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        p: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<WorkItem>>> {
        Box::pin(async move {
            let mut row = self.0.list_work_items(c, s, p).await?;
            row.value.next = None;
            Ok(row)
        })
    }
    fn read_work_item<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<WorkItem>> {
        self.0.read_work_item(c, r)
    }
    fn post_comment(
        &self,
        c: TenantContext,
        r: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        TicketProvider::post_comment(&self.0, c, r)
    }
    fn observe_comment<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        TicketProvider::observe_comment(&self.0, c, r, e)
    }
}
impl GitProvider for Broken {
    fn list_repositories<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        p: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Repository>>> {
        self.0.list_repositories(c, s, p)
    }
    fn read_repository<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
    ) -> BoxFuture<'a, ProviderResult<Repository>> {
        Box::pin(async move {
            let mut value = self.0.read_repository(c, r).await?;
            // Flatten a connection-qualified identity, a realistic adapter defect.
            value.value.resource.scope.connection_id =
                "01900000-0000-7002-8000-000000000001".parse().unwrap();
            Ok(value)
        })
    }
    fn observe_head<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
        n: &'a RefName,
    ) -> BoxFuture<'a, ProviderResult<RemoteHead>> {
        self.0.observe_head(c, r, n)
    }
    fn post_comment(
        &self,
        c: TenantContext,
        r: CommentRequest,
    ) -> BoxFuture<'_, ProviderResult<EffectReceipt>> {
        GitProvider::post_comment(&self.0, c, r)
    }
    fn observe_comment<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        GitProvider::observe_comment(&self.0, c, r, e)
    }
    fn list_collaboration<'a>(
        &'a self,
        c: TenantContext,
        r: &'a Resource,
        p: PageRequest,
    ) -> BoxFuture<'a, ProviderResult<ProviderPage<Collaboration>>> {
        self.0.list_collaboration(c, r, p)
    }
}
impl ComputeProvider for Broken {
    fn observe_action<'a>(
        &'a self,
        c: ComputeContext,
        a: &'a ExternalId,
        i: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        self.0.observe_action(c, a, i)
    }
    fn availability<'a>(
        &'a self,
        c: ComputeContext,
        s: &'a MachineSelection,
    ) -> BoxFuture<'a, ProviderResult<MachineAvailability>> {
        self.0.availability(c, s)
    }
    fn create<'a>(
        &'a self,
        c: ComputeContext,
        s: &'a MachineSelection,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        Box::pin(async move {
            match self.0.create(c, s, e).await {
                Err(error) if error.kind == FailureKind::Permanent => Ok(Observation {
                    metadata: *error.metadata,
                    value: MachineObservation {
                        resource: ComputeResource {
                            account: s.account.clone(),
                            server_id: external("invented-server"),
                        },
                        state: MachineState::Running,
                        action: EffectReceipt {
                            effect_id: e,
                            provider_id: external("invented-action"),
                            deduplication: EffectDeduplication::NotGuaranteed,
                        },
                    },
                }),
                other => other,
            }
        })
    }
    fn observe<'a>(
        &'a self,
        c: ComputeContext,
        r: &'a ComputeResource,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        ComputeProvider::observe(&self.0, c, r)
    }
    fn delete<'a>(
        &'a self,
        c: ComputeContext,
        r: &'a ComputeResource,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<MachineObservation>> {
        ComputeProvider::delete(&self.0, c, r, e)
    }
}
impl AgentProvider for Broken {
    fn invoke(
        &self,
        c: TenantContext,
        i: AgentInvocation,
    ) -> BoxFuture<'_, ProviderResult<AgentObservation>> {
        self.0.invoke(c, i)
    }
    fn observe<'a>(
        &'a self,
        c: TenantContext,
        s: &'a InvocationScope,
        i: &'a ExternalId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>> {
        Box::pin(async move {
            let mut r = AgentProvider::observe(&self.0, c, s, i).await?;
            if r.value.outcome == AgentOutcome::MalformedOutput {
                r.value.outcome = AgentOutcome::ProcessFailed { exit_code: Some(1) };
            }
            Ok(r)
        })
    }
    fn cancel<'a>(
        &'a self,
        c: TenantContext,
        s: &'a InvocationScope,
        i: &'a ExternalId,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<AgentObservation>> {
        self.0.cancel(c, s, i, e)
    }
}
impl ObjectStore for Broken {
    fn put(&self, c: TenantContext, i: PutObject) -> BoxFuture<'_, ProviderResult<ObjectReceipt>> {
        self.0.put(c, i)
    }
    fn metadata<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<ObjectMetadata>> {
        self.0.metadata(c, s, k)
    }
    fn read<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
    ) -> BoxFuture<'a, ProviderResult<StoredObject>> {
        Box::pin(async move {
            match self.0.read(c, s, k).await {
                Err(error) if error.kind == FailureKind::Denied => Ok(Observation {
                    metadata: *error.metadata,
                    value: StoredObject {
                        metadata: ObjectMetadata {
                            size: 0,
                            sha256: [0; 32],
                        },
                        bytes: ObjectBytes::new(vec![]).unwrap(),
                    },
                }),
                other => other,
            }
        })
    }
    fn delete<'a>(
        &'a self,
        c: TenantContext,
        s: &'a ResourceScope,
        k: ObjectKey,
        e: ProviderEffectId,
    ) -> BoxFuture<'a, ProviderResult<EffectReceipt>> {
        ObjectStore::delete(&self.0, c, s, k, e)
    }
}
