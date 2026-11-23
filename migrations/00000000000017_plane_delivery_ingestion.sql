-- M4.2. Structured delivery input plus a recoverable exact-key raw upload.
CREATE TABLE linex.plane_ingested_deliveries (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    delivery_id uuid NOT NULL,
    connection_id uuid NOT NULL,
    provider text NOT NULL DEFAULT 'plane' CHECK (provider = 'plane'),
    plane_project_id text NOT NULL CHECK (octet_length(plane_project_id) BETWEEN 1 AND 256),
    project_revision bigint NOT NULL CHECK (project_revision > 0),
    connection_revision bigint NOT NULL CHECK (connection_revision > 0),
    secret_version_id uuid NOT NULL,
    correlation_id uuid NOT NULL CHECK (uuid_extract_version(correlation_id) IS NOT DISTINCT FROM 7::smallint),
    event_id text CHECK (octet_length(event_id) = 36),
    event_kind text NOT NULL CHECK (event_kind IN ('item_created','item_updated','item_archived','item_deleted','comment_created','comment_updated','comment_deleted')),
    project_confirmed boolean NOT NULL,
    work_item_id text CHECK (octet_length(work_item_id) = 36),
    comment_id text CHECK (octet_length(comment_id) = 36),
    comment_actor_id text CHECK (octet_length(comment_actor_id) = 36),
    comment_body text CHECK (octet_length(comment_body) <= 32768),
    raw_key bytea NOT NULL UNIQUE CHECK (octet_length(raw_key) = 32),
    reserved_at timestamptz NOT NULL,
    raw_expires_at timestamptz NOT NULL CHECK (raw_expires_at = reserved_at + INTERVAL '168 hours'),
    accepted_at timestamptz CHECK (accepted_at >= reserved_at AND accepted_at < raw_expires_at),
    processing_status text NOT NULL DEFAULT 'awaiting_raw' CHECK (processing_status IN ('awaiting_raw','pending','deferred','decided','stale','dead_letter')),
    PRIMARY KEY (organization_id, project_id, delivery_id),
    FOREIGN KEY (organization_id, project_id, connection_id, delivery_id, provider)
        REFERENCES linex.task_deliveries (organization_id, project_id, connection_id, id, provider),
    FOREIGN KEY (organization_id, project_id, secret_version_id)
        REFERENCES linex.project_webhook_versions (organization_id, project_id, id),
    CHECK ((processing_status = 'awaiting_raw') = (accepted_at IS NULL)),
    CHECK ((comment_id IS NOT NULL) = (event_kind IN ('comment_created','comment_updated','comment_deleted'))),
    CHECK (comment_id IS NOT NULL OR (comment_actor_id IS NULL AND comment_body IS NULL)),
    CHECK (event_kind IN ('comment_deleted') OR work_item_id IS NOT NULL),
    CHECK (event_kind NOT IN ('item_created','item_updated','item_archived') OR project_confirmed)
);
CREATE INDEX plane_ingested_deliveries_reference
    ON linex.plane_ingested_deliveries (organization_id, project_id, connection_id, delivery_id, provider);
CREATE INDEX plane_ingested_deliveries_secret
    ON linex.plane_ingested_deliveries (organization_id, project_id, secret_version_id);

ALTER TABLE linex.plane_ingested_deliveries ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_ingested_deliveries FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.plane_ingested_deliveries FROM PUBLIC;
GRANT SELECT, INSERT ON linex.plane_ingested_deliveries TO linex_runtime;
GRANT UPDATE (accepted_at, processing_status) ON linex.plane_ingested_deliveries TO linex_runtime;

-- The verified callback context can use only the currently routed project.
-- The existing mapping policy binds the locator, tenant and project.
CREATE POLICY plane_connections_callback_read ON linex.plane_connections
    FOR SELECT TO linex_runtime USING (
        current_setting('linex.context_mode', true) IN ('plane_setup_callback','plane_setup_verified')
        AND removed_at IS NULL
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id = plane_connections.organization_id AND m.plane_connection_id = plane_connections.id)
    );
CREATE POLICY plane_connections_callback_lock ON linex.plane_connections
    FOR UPDATE TO linex_runtime USING (
        current_setting('linex.context_mode', true) = 'plane_setup_verified'
        AND removed_at IS NULL
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id = plane_connections.organization_id AND m.plane_connection_id = plane_connections.id)
    ) WITH CHECK (false);
CREATE POLICY provider_delivery_identities_plane_callback ON linex.provider_delivery_identities
    FOR INSERT TO linex_runtime WITH CHECK (
        current_setting('linex.context_mode', true) = 'plane_setup_verified' AND provider = 'plane'
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id = provider_delivery_identities.organization_id
              AND m.plane_connection_id = provider_delivery_identities.plane_connection_id)
    );
CREATE POLICY task_deliveries_plane_callback_read ON linex.task_deliveries
    FOR SELECT TO linex_runtime USING (
        current_setting('linex.context_mode', true) = 'plane_setup_verified' AND provider = 'plane'
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id = task_deliveries.organization_id AND m.project_id = task_deliveries.project_id
              AND m.plane_connection_id = task_deliveries.plane_connection_id)
    );
CREATE POLICY task_deliveries_plane_callback_append ON linex.task_deliveries
    FOR INSERT TO linex_runtime WITH CHECK (
        current_setting('linex.context_mode', true) = 'plane_setup_verified' AND provider = 'plane'
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id = task_deliveries.organization_id AND m.project_id = task_deliveries.project_id
              AND m.plane_connection_id = task_deliveries.plane_connection_id)
    );
CREATE POLICY plane_ingested_deliveries_callback_read ON linex.plane_ingested_deliveries
    FOR SELECT TO linex_runtime USING (
        current_setting('linex.context_mode', true) = 'plane_setup_verified'
        AND organization_id = linex.try_uuid_v7(current_setting('linex.organization_id',true))
        AND project_id = linex.try_uuid_v7(current_setting('linex.plane_callback_project',true))
        AND connection_id = linex.try_uuid_v7(current_setting('linex.plane_admitted_connection',true))
        AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r
            WHERE r.organization_id = plane_ingested_deliveries.organization_id
              AND r.project_id = plane_ingested_deliveries.project_id)
    );
CREATE POLICY plane_ingested_deliveries_callback_append ON linex.plane_ingested_deliveries
    FOR INSERT TO linex_runtime WITH CHECK (
        current_setting('linex.context_mode', true) = 'plane_setup_verified'
        AND processing_status = 'awaiting_raw'
        AND secret_version_id = linex.try_uuid_v7(current_setting('linex.plane_callback_secret', true))
        AND EXISTS (SELECT 1 FROM linex.task_deliveries d
            WHERE d.organization_id = plane_ingested_deliveries.organization_id
              AND d.project_id = plane_ingested_deliveries.project_id AND d.id = plane_ingested_deliveries.delivery_id
              AND d.event_kind = plane_ingested_deliveries.event_kind)
    );
CREATE POLICY plane_ingested_deliveries_callback_accept ON linex.plane_ingested_deliveries
    FOR UPDATE TO linex_runtime USING (
        current_setting('linex.context_mode', true) = 'plane_setup_verified'
        AND processing_status = 'awaiting_raw' AND raw_expires_at > clock_timestamp()
        AND secret_version_id = linex.try_uuid_v7(current_setting('linex.plane_callback_secret', true))
        AND EXISTS (SELECT 1 FROM linex.task_deliveries d
            WHERE d.organization_id = plane_ingested_deliveries.organization_id
              AND d.project_id = plane_ingested_deliveries.project_id AND d.id = plane_ingested_deliveries.delivery_id)
    ) WITH CHECK (
        current_setting('linex.context_mode', true) = 'plane_setup_verified'
        AND processing_status IN ('pending','deferred') AND raw_expires_at > clock_timestamp()
        AND secret_version_id = linex.try_uuid_v7(current_setting('linex.plane_callback_secret', true))
        AND EXISTS (SELECT 1 FROM linex.task_deliveries d
            WHERE d.organization_id = plane_ingested_deliveries.organization_id
              AND d.project_id = plane_ingested_deliveries.project_id AND d.id = plane_ingested_deliveries.delivery_id)
    );

-- The unscoped dispatcher can see internal queue routing only. The content
-- row never grants a cross-tenant dispatch policy.
CREATE TABLE linex.plane_ingestion_queue (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    delivery_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind IN ('eligibility','raw_expiry')),
    available_at timestamptz NOT NULL,
    fence bigint NOT NULL DEFAULT 0 CHECK (fence >= 0),
    lease_until timestamptz,
    finished_at timestamptz,
    PRIMARY KEY (organization_id,project_id,delivery_id,kind),
    FOREIGN KEY (organization_id,project_id,delivery_id)
        REFERENCES linex.plane_ingested_deliveries (organization_id,project_id,delivery_id),
    CHECK (lease_until IS NULL OR (lease_until=available_at AND finished_at IS NULL AND fence>0))
);
CREATE INDEX plane_ingestion_queue_due
    ON linex.plane_ingestion_queue (available_at,delivery_id,kind) WHERE finished_at IS NULL;
ALTER TABLE linex.plane_ingestion_queue ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.plane_ingestion_queue FORCE ROW LEVEL SECURITY;
REVOKE ALL ON linex.plane_ingestion_queue FROM PUBLIC;
GRANT SELECT, INSERT ON linex.plane_ingestion_queue TO linex_runtime;
GRANT UPDATE (available_at, fence, lease_until, finished_at) ON linex.plane_ingestion_queue TO linex_runtime;

CREATE POLICY plane_ingestion_queue_dispatch ON linex.plane_ingestion_queue
    FOR SELECT TO linex_runtime USING (
        current_setting('linex.context_mode',true) = 'plane_ingestion_dispatch'
        AND current_setting('linex.organization_id',true) = ''
        AND current_setting('linex.system_actor',true) = 'manager'
        AND current_setting('linex.user_id',true) = ''
        AND current_setting('linex.platform_admin_id',true) = ''
        AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL
        AND COALESCE(current_setting('linex.plane_job_fence',true),'') = ''
        AND finished_at IS NULL
    );
CREATE POLICY plane_ingestion_queue_admit ON linex.plane_ingestion_queue
    FOR INSERT TO linex_runtime WITH CHECK (
        current_setting('linex.context_mode',true) = 'plane_setup_verified'
        AND fence = 0 AND lease_until IS NULL AND finished_at IS NULL
        AND EXISTS (SELECT 1 FROM linex.plane_ingested_deliveries d
            WHERE d.organization_id=plane_ingestion_queue.organization_id
              AND d.project_id=plane_ingestion_queue.project_id AND d.delivery_id=plane_ingestion_queue.delivery_id
              AND ((plane_ingestion_queue.kind='eligibility' AND d.processing_status='pending' AND plane_ingestion_queue.available_at=d.accepted_at)
                OR (plane_ingestion_queue.kind='raw_expiry' AND plane_ingestion_queue.available_at=d.raw_expires_at)))
    );
CREATE POLICY plane_ingestion_queue_work_read ON linex.plane_ingestion_queue
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager'
        AND organization_id = linex.context_organization_id()
        AND project_id = linex.try_uuid_v7(current_setting('linex.plane_job_project',true))
        AND delivery_id = linex.try_uuid_v7(current_setting('linex.plane_job_delivery',true))
        AND kind = current_setting('linex.plane_job_kind',true)
    );
CREATE POLICY plane_ingestion_queue_project_claim ON linex.plane_ingestion_queue
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager'
        AND organization_id = linex.context_organization_id()
        AND project_id = linex.try_uuid_v7(current_setting('linex.plane_job_project',true))
        AND current_setting('linex.plane_job_claim',true) = 'eligibility'
        AND COALESCE(current_setting('linex.plane_job_fence',true),'') = ''
        AND kind='eligibility'
    );
CREATE POLICY plane_ingestion_queue_work_update ON linex.plane_ingestion_queue
    FOR UPDATE TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager'
        AND organization_id = linex.context_organization_id()
        AND project_id = linex.try_uuid_v7(current_setting('linex.plane_job_project',true))
        AND delivery_id = linex.try_uuid_v7(current_setting('linex.plane_job_delivery',true))
        AND kind = current_setting('linex.plane_job_kind',true)
    );
CREATE POLICY plane_ingested_deliveries_work_read ON linex.plane_ingested_deliveries
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true) = 'tenant'
        AND current_setting('linex.system_actor',true) = 'manager'
        AND organization_id = linex.context_organization_id()
        AND project_id = linex.try_uuid_v7(current_setting('linex.plane_job_project',true))
        AND delivery_id = linex.try_uuid_v7(current_setting('linex.plane_job_delivery',true))
        AND ((current_setting('linex.plane_job_kind',true) = 'eligibility' AND accepted_at IS NOT NULL)
          OR (current_setting('linex.plane_job_kind',true) = 'raw_expiry' AND raw_expires_at <= clock_timestamp()))
    );

CREATE POLICY plane_ingested_deliveries_work_result ON linex.plane_ingested_deliveries
    FOR UPDATE TO linex_runtime USING (
        processing_status='pending' AND
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=plane_ingested_deliveries.organization_id
              AND q.project_id=plane_ingested_deliveries.project_id AND q.delivery_id=plane_ingested_deliveries.delivery_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    ) WITH CHECK (
        processing_status IN ('decided','stale','dead_letter') AND
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=plane_ingested_deliveries.organization_id
              AND q.project_id=plane_ingested_deliveries.project_id AND q.delivery_id=plane_ingested_deliveries.delivery_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );

CREATE POLICY projects_plane_work_lock ON linex.projects
    FOR UPDATE TO linex_runtime USING (
        ordinary_access AND EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=projects.organization_id AND q.project_id=projects.id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    ) WITH CHECK (false);
CREATE POLICY project_provider_mappings_plane_work_read ON linex.project_provider_mappings
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_provider_mappings.organization_id AND q.project_id=project_provider_mappings.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY project_webhooks_plane_work_read ON linex.project_webhooks
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_webhooks.organization_id AND q.project_id=project_webhooks.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY project_settings_revisions_plane_work_read ON linex.project_settings_revisions
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_settings_revisions.organization_id AND q.project_id=project_settings_revisions.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY project_setup_operations_plane_work_read ON linex.project_setup_operations
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_setup_operations.organization_id AND q.project_id=project_setup_operations.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY project_setup_observations_plane_work_read ON linex.project_setup_observations
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_setup_observations.organization_id AND q.project_id=project_setup_observations.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY project_webhook_receipts_plane_work_read ON linex.project_webhook_receipts
    FOR SELECT TO linex_runtime USING (
        EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=project_webhook_receipts.organization_id AND q.project_id=project_webhook_receipts.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY github_connections_plane_work_read ON linex.github_connections
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND organization_id=linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id=github_connections.organization_id AND m.github_connection_id=github_connections.id
              AND m.project_id=linex.try_uuid_v7(current_setting('linex.plane_job_project',true)))
    );
CREATE POLICY github_repositories_plane_work_read ON linex.github_repositories
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND organization_id=linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id=github_repositories.organization_id AND m.github_connection_id=github_repositories.connection_id
              AND m.github_repository_id=github_repositories.external_id
              AND m.project_id=linex.try_uuid_v7(current_setting('linex.plane_job_project',true)))
    );
CREATE POLICY plane_connections_plane_work_read ON linex.plane_connections
    FOR SELECT TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND organization_id=linex.context_organization_id()
        AND current_setting('linex.plane_job_kind',true)='eligibility' AND removed_at IS NULL
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id=plane_connections.organization_id AND m.plane_connection_id=plane_connections.id
              AND m.project_id=linex.try_uuid_v7(current_setting('linex.plane_job_project',true)))
    );
CREATE POLICY plane_connections_plane_work_lock ON linex.plane_connections
    FOR UPDATE TO linex_runtime USING (
        linex.context_is_valid() AND current_setting('linex.context_mode',true)='tenant'
        AND current_setting('linex.system_actor',true)='manager'
        AND organization_id=linex.context_organization_id()
        AND current_setting('linex.plane_job_kind',true)='eligibility' AND removed_at IS NULL
        AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
            WHERE m.organization_id=plane_connections.organization_id AND m.plane_connection_id=plane_connections.id
              AND m.project_id=linex.try_uuid_v7(current_setting('linex.plane_job_project',true)))
    ) WITH CHECK (false);
CREATE POLICY plane_credential_versions_plane_work ON linex.plane_credential_versions
    FOR SELECT TO linex_runtime USING (
        id = linex.try_uuid_v7(current_setting('linex.plane_job_credential',true))
        AND current_setting('linex.context_mode',true) = 'tenant'
        AND EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            JOIN linex.plane_ingested_deliveries d ON d.organization_id=q.organization_id AND d.project_id=q.project_id AND d.delivery_id=q.delivery_id
            WHERE q.organization_id=plane_credential_versions.organization_id
              AND d.connection_id=plane_credential_versions.connection_id AND d.processing_status='pending'
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY plane_connection_limits_plane_work ON linex.plane_connection_limits
    FOR ALL TO linex_runtime USING (
        current_setting('linex.context_mode',true) = 'tenant'
        AND EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            JOIN linex.plane_ingested_deliveries d ON d.organization_id=q.organization_id AND d.project_id=q.project_id AND d.delivery_id=q.delivery_id
            WHERE q.organization_id=plane_connection_limits.organization_id
              AND d.connection_id=plane_connection_limits.connection_id AND d.processing_status='pending'
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
CREATE POLICY audit_plane_work_task_create ON linex.audit_events
    FOR INSERT TO linex_runtime WITH CHECK (
        actor_type='system' AND actor_system='manager' AND actor_user_id IS NULL
        AND effective_scope='organization' AND target_type='project' AND target_id=project_id
        AND action='workflow.task_create'
        AND EXISTS (SELECT 1 FROM linex.plane_ingestion_queue q
            WHERE q.organization_id=audit_events.organization_id AND q.project_id=audit_events.project_id
              AND q.kind='eligibility' AND q.finished_at IS NULL AND q.lease_until>clock_timestamp()
              AND q.fence::text=current_setting('linex.plane_job_fence',true))
    );
