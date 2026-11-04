-- Read-only derived metadata binds retention without exposing source settings.
ALTER TABLE linex.project_settings_revisions ADD COLUMN retention_days integer GENERATED ALWAYS AS ((effective->>'retention_days')::integer) STORED;
ALTER TABLE linex.project_settings_revisions ADD CONSTRAINT project_settings_retention_binding UNIQUE (organization_id,project_id,id,retention_days);
-- M4.1 / ADR-0001: immutable intent and facts; Rust owns all decisions.
-- No raw webhook storage, workers, credentials, capabilities, jobs or outbox.

CREATE TABLE linex.tasks (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_discovery_id uuid NOT NULL,
    plane_workspace text NOT NULL,
    plane_project_id text NOT NULL,
    plane_work_item_id text NOT NULL CHECK (octet_length(plane_work_item_id) BETWEEN 1 AND 256 AND plane_work_item_id !~ '[[:cntrl:]]'),
    settings_revision_id uuid NOT NULL,
    lifecycle_state text NOT NULL CHECK (lifecycle_state IN ('queued','provisioning','assessing','implementing','validating','awaiting_feedback','awaiting_review','revision_queued','merge_queued','merging','completed','canceling','canceled','failed')),
    scheduling_status text NOT NULL CHECK (scheduling_status IN ('eligible','paused','not_applicable')),
    pause_reason text CHECK (pause_reason IN ('platform_maintenance','organization_suspended','project_disabled','credential_rate_limited','credential_unhealthy','secret_unavailable','waiting_for_capacity','concurrency_limit','provider_outage','prerequisites_unavailable')),
    pause_until timestamptz,
    revision bigint NOT NULL CHECK (revision>0),
    created_at timestamptz NOT NULL,
    updated_at timestamptz NOT NULL CHECK (updated_at>=created_at),
    UNIQUE (organization_id,project_id,id),
    UNIQUE (plane_connection_id,plane_work_item_id),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id),
    FOREIGN KEY (organization_id,project_id,settings_revision_id) REFERENCES linex.project_settings_revisions(organization_id,project_id,id),
    FOREIGN KEY (organization_id,plane_connection_id,plane_discovery_id,plane_project_id) REFERENCES linex.plane_discovered_projects(organization_id,connection_id,operation_id,external_id),
    FOREIGN KEY (organization_id,plane_connection_id,plane_discovery_id,plane_workspace) REFERENCES linex.plane_connection_operations(organization_id,connection_id,id,workspace_slug),
    CHECK ((scheduling_status='paused')=(pause_reason IS NOT NULL)),
    CHECK (pause_until IS NULL OR scheduling_status='paused'),
    CHECK (lifecycle_state NOT IN ('completed','canceled','failed') OR scheduling_status='not_applicable')
);

CREATE INDEX tasks_nonterminal_project ON linex.tasks (organization_id,project_id,id) WHERE lifecycle_state NOT IN ('completed','canceled','failed');

CREATE INDEX tasks_page ON linex.tasks (organization_id,project_id,created_at DESC,id DESC);

CREATE INDEX tasks_settings ON linex.tasks (organization_id,project_id,settings_revision_id);

CREATE INDEX tasks_plane_source ON linex.tasks (organization_id,plane_connection_id,plane_discovery_id,plane_project_id,plane_workspace);

CREATE TABLE linex.task_deliveries (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    provider text NOT NULL CHECK (provider IN ('plane','github')),
    plane_connection_id uuid,
    github_connection_id uuid,
    connection_id uuid GENERATED ALWAYS AS (COALESCE(plane_connection_id,github_connection_id)) STORED,
    provider_delivery_id text NOT NULL CHECK (octet_length(provider_delivery_id) BETWEEN 1 AND 256 AND provider_delivery_id !~ '[[:cntrl:]]'),
    event_kind text NOT NULL CHECK (octet_length(event_kind) BETWEEN 1 AND 256 AND event_kind !~ '[[:cntrl:]]'),
    provider_api_version text CHECK (octet_length(provider_api_version) BETWEEN 1 AND 128),
    source_version text CHECK (octet_length(source_version) BETWEEN 1 AND 128),
    body_sha256 bytea NOT NULL CHECK (octet_length(body_sha256)=32),
    received_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,connection_id,provider_delivery_id),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id),
    FOREIGN KEY (organization_id,plane_connection_id) REFERENCES linex.plane_connections(organization_id,id),
    FOREIGN KEY (organization_id,github_connection_id) REFERENCES linex.github_connections(organization_id,id),
    CHECK ((provider='plane' AND plane_connection_id IS NOT NULL AND github_connection_id IS NULL) OR (provider='github' AND github_connection_id IS NOT NULL AND plane_connection_id IS NULL))
);

CREATE INDEX task_deliveries_project ON linex.task_deliveries (organization_id,project_id,id);

CREATE INDEX task_deliveries_github ON linex.task_deliveries (organization_id,github_connection_id);

CREATE INDEX task_deliveries_plane ON linex.task_deliveries (organization_id,plane_connection_id);

CREATE TABLE linex.task_commands (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    origin text NOT NULL CHECK (origin IN ('plane','github','ui','manager')),
    kind text NOT NULL CHECK (kind IN ('continue','steer','cancel','retry','restart','merge')),
    source_id text NOT NULL CHECK (octet_length(source_id) BETWEEN 1 AND 256 AND source_id !~ '[[:cntrl:]]'),
    source_version text NOT NULL CHECK (octet_length(source_version) BETWEEN 1 AND 256 AND source_version !~ '[[:cntrl:]]'),
    delivery_id uuid,
    actor_user_id uuid REFERENCES linex.users(id),
    provider_actor_id text CHECK (octet_length(provider_actor_id) BETWEEN 1 AND 256),
    authorization_generation bigint NOT NULL CHECK (authorization_generation>0),
    authorization_basis text NOT NULL CHECK (authorization_basis IN ('owner','operator','developer','manager')),
    expected_task_revision bigint NOT NULL CHECK (expected_task_revision>0),
    request_fingerprint bytea NOT NULL CHECK (octet_length(request_fingerprint)=32),
    head_sha text CHECK (head_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    accepted_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,origin,source_id,source_version),
    FOREIGN KEY (organization_id,project_id,task_id) REFERENCES linex.tasks(organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,delivery_id) REFERENCES linex.task_deliveries(organization_id,project_id,id),
    CHECK ((origin='manager')=(authorization_basis='manager')),
    CHECK ((origin='manager')=(actor_user_id IS NULL)),
    CHECK ((origin IN ('plane','github'))=(delivery_id IS NOT NULL)),
    CHECK ((kind='merge')=(head_sha IS NOT NULL))
);

CREATE INDEX task_commands_actor ON linex.task_commands (actor_user_id);

CREATE INDEX task_commands_delivery ON linex.task_commands (organization_id,project_id,delivery_id);

CREATE TABLE linex.task_events (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision>0),
    prior_state text CHECK (prior_state IN ('queued','provisioning','assessing','implementing','validating','awaiting_feedback','awaiting_review','revision_queued','merge_queued','merging','completed','canceling','canceled','failed')),
    lifecycle_state text NOT NULL CHECK (lifecycle_state IN ('queued','provisioning','assessing','implementing','validating','awaiting_feedback','awaiting_review','revision_queued','merge_queued','merging','completed','canceling','canceled','failed')),
    origin text NOT NULL CHECK (origin IN ('plane','github','ui','manager')),
    actor_user_id uuid REFERENCES linex.users(id),
    reason_code text NOT NULL CHECK (reason_code ~ '^[a-z][a-z0-9_]{0,63}$'),
    command_id uuid,
    delivery_id uuid,
    correlation_id uuid NOT NULL CHECK (uuid_extract_version(correlation_id) IS NOT DISTINCT FROM 7::smallint),
    recorded_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,task_id,revision),
    FOREIGN KEY (organization_id,project_id,task_id) REFERENCES linex.tasks(organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,command_id) REFERENCES linex.task_commands(organization_id,project_id,task_id,id),
    FOREIGN KEY (organization_id,project_id,delivery_id) REFERENCES linex.task_deliveries(organization_id,project_id,id)
);

CREATE INDEX task_events_actor_user_id ON linex.task_events (actor_user_id);

CREATE INDEX task_events_command_id ON linex.task_events (command_id);

CREATE INDEX task_events_delivery_id ON linex.task_events (delivery_id);

CREATE TABLE linex.execution_snapshots (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    settings_revision_id uuid NOT NULL,
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,task_id,id,settings_revision_id),
    FOREIGN KEY (organization_id,project_id,task_id) REFERENCES linex.tasks(organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,settings_revision_id) REFERENCES linex.project_settings_revisions(organization_id,project_id,id)
);

CREATE INDEX execution_snapshots_settings ON linex.execution_snapshots (organization_id,project_id,settings_revision_id);

CREATE TABLE linex.execution_snapshot_items (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    snapshot_id uuid NOT NULL,
    ordinal integer NOT NULL CHECK (ordinal BETWEEN 1 AND 1000),
    kind text NOT NULL CHECK (kind IN ('plane_title','plane_description','plane_comment','plane_attachment','github_pr','github_diff','github_review','github_comment','github_check','git_state','prior_execution','deterministic_result')),
    source_identity text NOT NULL CHECK (octet_length(source_identity) BETWEEN 1 AND 256 AND source_identity !~ '[[:cntrl:]]'),
    source_version text CHECK (octet_length(source_version) BETWEEN 1 AND 128),
    content_sha256 bytea NOT NULL CHECK (octet_length(content_sha256)=32),
    content text NOT NULL CHECK (octet_length(content)<=262144),
    artifact_id uuid CHECK (artifact_id IS NULL),
    UNIQUE (organization_id,project_id,snapshot_id,ordinal),
    FOREIGN KEY (organization_id,project_id,snapshot_id) REFERENCES linex.execution_snapshots(organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,task_id) REFERENCES linex.tasks(organization_id,project_id,id)
);

ALTER TABLE linex.execution_snapshots ADD CONSTRAINT execution_snapshots_task_key UNIQUE (organization_id,project_id,task_id,id);

ALTER TABLE linex.execution_snapshot_items ADD CONSTRAINT execution_snapshot_items_task_binding FOREIGN KEY (organization_id,project_id,task_id,snapshot_id) REFERENCES linex.execution_snapshots(organization_id,project_id,task_id,id);

CREATE INDEX execution_snapshot_items_task ON linex.execution_snapshot_items (organization_id,project_id,task_id);

CREATE TABLE linex.executions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    attempt_number bigint NOT NULL CHECK (attempt_number>0),
    attempt_type text NOT NULL CHECK (attempt_type IN ('readiness','implementation','revision','retry','restart','check_repair','conflict_repair')),
    origin text NOT NULL CHECK (origin IN ('plane','github','ui','manager')),
    command_id uuid,
    snapshot_id uuid NOT NULL,
    settings_revision_id uuid NOT NULL,
    retention_days integer NOT NULL CHECK (retention_days BETWEEN 1 AND 90),
    requested_cli text NOT NULL CHECK (octet_length(requested_cli) BETWEEN 1 AND 128),
    requested_model text CHECK (octet_length(requested_model) BETWEEN 1 AND 128),
    requested_reasoning text CHECK (octet_length(requested_reasoning) BETWEEN 1 AND 64),
    credential_version_id uuid CHECK (credential_version_id IS NULL),
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,attempt_number),
    FOREIGN KEY (organization_id,project_id,task_id) REFERENCES linex.tasks(organization_id,project_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,command_id) REFERENCES linex.task_commands(organization_id,project_id,task_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,snapshot_id,settings_revision_id) REFERENCES linex.execution_snapshots(organization_id,project_id,task_id,id,settings_revision_id)
);

CREATE INDEX executions_command ON linex.executions (organization_id,project_id,task_id,command_id);

CREATE INDEX executions_snapshot ON linex.executions (organization_id,project_id,task_id,snapshot_id,settings_revision_id);

CREATE TABLE linex.execution_assignments (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    epoch bigint NOT NULL CHECK (epoch>0),
    fence bigint NOT NULL CHECK (fence>0),
    disposition text NOT NULL CHECK (disposition IN ('reserved','revoked')),
    worker_id uuid CHECK (worker_id IS NULL),
    server_id text CHECK (server_id IS NULL),
    boot_generation bigint CHECK (boot_generation IS NULL),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,epoch),
    UNIQUE (organization_id,project_id,task_id,execution_id,fence)
);

CREATE TABLE linex.execution_events (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision>0),
    prior_revision bigint NOT NULL CHECK (prior_revision=revision-1),
    task_revision bigint NOT NULL CHECK (task_revision>0),
    kind text NOT NULL CHECK (kind IN ('created','phase','epoch','stage','terminal')),
    phase text NOT NULL CHECK (phase IN ('pending','assessing','implementing','validating','succeeded','feedback','failed','canceled')),
    fence bigint NOT NULL CHECK (fence>=0),
    assignment_id uuid,
    deadline timestamptz,
    started_at timestamptz,
    ended_at timestamptz,
    actor_user_id uuid REFERENCES linex.users(id),
    reason_code text NOT NULL CHECK (reason_code ~ '^[a-z][a-z0-9_]{0,63}$'),
    correlation_id uuid NOT NULL CHECK (uuid_extract_version(correlation_id) IS NOT DISTINCT FROM 7::smallint),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,revision),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,assignment_id) REFERENCES linex.execution_assignments(organization_id,project_id,task_id,execution_id,id),
    CHECK ((phase IN ('succeeded','feedback','failed','canceled'))=(ended_at IS NOT NULL)),
    CHECK (ended_at IS NULL OR ended_at>=started_at)
);

CREATE INDEX execution_events_actor ON linex.execution_events (actor_user_id);

CREATE INDEX execution_events_assignment ON linex.execution_events (organization_id,project_id,task_id,execution_id,assignment_id);

CREATE TABLE linex.execution_runtime (
    execution_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    revision bigint NOT NULL CHECK (revision>0),
    phase text NOT NULL CHECK (phase IN ('pending','assessing','implementing','validating','succeeded','feedback','failed','canceled')),
    fence bigint NOT NULL CHECK (fence>=0),
    assignment_id uuid,
    deadline timestamptz,
    started_at timestamptz,
    ended_at timestamptz,
    updated_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,revision) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,revision) DEFERRABLE INITIALLY DEFERRED,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,assignment_id) REFERENCES linex.execution_assignments(organization_id,project_id,task_id,execution_id,id),
    CHECK ((phase IN ('succeeded','feedback','failed','canceled'))=(ended_at IS NOT NULL))
);

CREATE UNIQUE INDEX execution_runtime_one_nonterminal ON linex.execution_runtime (organization_id,project_id,task_id) WHERE phase NOT IN ('succeeded','feedback','failed','canceled');

CREATE INDEX execution_runtime_assignment ON linex.execution_runtime (organization_id,project_id,task_id,execution_id,assignment_id);

CREATE TABLE linex.execution_stage_results (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    event_id uuid NOT NULL,
    stage text NOT NULL CHECK (stage IN ('readiness','implementation','bootstrap','app_start','validation','app_stop','git','runtime')),
    disposition text NOT NULL CHECK (disposition IN ('observed','passed','failed','not_configured','uncertain')),
    exit_code integer,
    base_sha text CHECK (base_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    initial_sha text CHECK (initial_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    local_sha text CHECK (local_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    pushed_sha text CHECK (pushed_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    remote_sha text CHECK (remote_sha ~ '^([0-9a-f]{40}|[0-9a-f]{64})$'),
    resolved_cli text CHECK (octet_length(resolved_cli) BETWEEN 1 AND 128),
    resolved_model text CHECK (octet_length(resolved_model) BETWEEN 1 AND 128),
    resolved_reasoning text CHECK (octet_length(resolved_reasoning) BETWEEN 1 AND 64),
    summary text NOT NULL CHECK (octet_length(summary)<=32768),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id,event_id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,event_id) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,id)
);

CREATE TABLE linex.execution_results (
    execution_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    event_id uuid NOT NULL,
    outcome text NOT NULL CHECK (outcome IN ('succeeded','feedback','failed','canceled')),
    reason_code text NOT NULL CHECK (reason_code ~ '^[a-z][a-z0-9_]{0,63}$'),
    started_at timestamptz,
    ended_at timestamptz NOT NULL CHECK (started_at IS NULL OR ended_at>=started_at),
    sealed_summary text NOT NULL CHECK (octet_length(sealed_summary)<=65536),
    retention_deadline timestamptz NOT NULL CHECK (retention_deadline>ended_at),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    UNIQUE (organization_id,project_id,task_id,execution_id),
    UNIQUE (organization_id,project_id,task_id,execution_id,event_id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,event_id) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,id)
);

CREATE TABLE linex.execution_corrections (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    definition_id uuid,
    snapshot_id uuid,
    event_id uuid,
    assignment_id uuid,
    stage_result_id uuid,
    result_execution_id uuid,
    target_kind text NOT NULL CHECK (target_kind IN ('definition','snapshot','event','assignment','stage','result')),
    target_id uuid GENERATED ALWAYS AS (COALESCE(definition_id,snapshot_id,event_id,assignment_id,stage_result_id,result_execution_id)) STORED,
    predecessor_id uuid,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    reason text NOT NULL CHECK (octet_length(reason) BETWEEN 1 AND 1000 AND reason !~ '[[:cntrl:]]'),
    replacement_summary text NOT NULL CHECK (octet_length(replacement_summary)<=32768),
    recorded_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,task_id,execution_id) REFERENCES linex.executions(organization_id,project_id,task_id,id),
    CHECK (num_nonnulls(definition_id,snapshot_id,event_id,assignment_id,stage_result_id,result_execution_id)=1),
    CHECK (CASE target_kind WHEN 'definition' THEN definition_id IS NOT NULL AND definition_id=execution_id WHEN 'snapshot' THEN snapshot_id IS NOT NULL WHEN 'event' THEN event_id IS NOT NULL WHEN 'assignment' THEN assignment_id IS NOT NULL WHEN 'stage' THEN stage_result_id IS NOT NULL WHEN 'result' THEN result_execution_id IS NOT NULL AND result_execution_id=execution_id END),
    CHECK (predecessor_id IS NULL OR predecessor_id<>id),
    UNIQUE (organization_id,project_id,task_id,execution_id,target_kind,target_id,id),
    UNIQUE (predecessor_id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,target_kind,target_id,predecessor_id) REFERENCES linex.execution_corrections(organization_id,project_id,task_id,execution_id,target_kind,target_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,event_id) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,assignment_id) REFERENCES linex.execution_assignments(organization_id,project_id,task_id,execution_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,execution_id,stage_result_id) REFERENCES linex.execution_stage_results(organization_id,project_id,task_id,execution_id,id),
    FOREIGN KEY (organization_id,project_id,task_id,result_execution_id) REFERENCES linex.execution_results(organization_id,project_id,task_id,execution_id),
    FOREIGN KEY (organization_id,project_id,task_id,snapshot_id) REFERENCES linex.execution_snapshots(organization_id,project_id,task_id,id)
);

CREATE UNIQUE INDEX execution_corrections_root ON linex.execution_corrections (organization_id,project_id,task_id,execution_id,target_kind,target_id) WHERE predecessor_id IS NULL;

CREATE INDEX execution_corrections_actor_user_id ON linex.execution_corrections (actor_user_id);

CREATE INDEX execution_corrections_event_id ON linex.execution_corrections (event_id);

CREATE INDEX execution_corrections_assignment_id ON linex.execution_corrections (assignment_id);

CREATE INDEX execution_corrections_stage_result_id ON linex.execution_corrections (stage_result_id);

CREATE INDEX execution_corrections_result_execution_id ON linex.execution_corrections (result_execution_id);

CREATE INDEX execution_corrections_snapshot_id ON linex.execution_corrections (snapshot_id);

-- Deferred aggregate bindings require creation/finalization to commit together.
ALTER TABLE linex.executions ADD CONSTRAINT executions_runtime_required FOREIGN KEY (id) REFERENCES linex.execution_runtime(execution_id) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE linex.tasks ADD CONSTRAINT tasks_current_event_required FOREIGN KEY (organization_id,project_id,id,revision) REFERENCES linex.task_events(organization_id,project_id,task_id,revision) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE linex.execution_runtime ADD CONSTRAINT execution_runtime_phase_key UNIQUE (organization_id,project_id,task_id,execution_id,phase);
ALTER TABLE linex.execution_results ADD CONSTRAINT execution_results_runtime_terminal FOREIGN KEY (organization_id,project_id,task_id,execution_id,outcome) REFERENCES linex.execution_runtime(organization_id,project_id,task_id,execution_id,phase) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE linex.execution_results ADD CONSTRAINT execution_results_outcome_key UNIQUE (organization_id,project_id,task_id,execution_id,outcome);
ALTER TABLE linex.execution_runtime ADD COLUMN terminal_execution_id uuid GENERATED ALWAYS AS (CASE WHEN phase IN ('succeeded','feedback','failed','canceled') THEN execution_id ELSE NULL END) STORED;
ALTER TABLE linex.execution_runtime ADD CONSTRAINT execution_runtime_result_required FOREIGN KEY (organization_id,project_id,task_id,terminal_execution_id,phase) REFERENCES linex.execution_results(organization_id,project_id,task_id,execution_id,outcome) DEFERRABLE INITIALLY DEFERRED;
ALTER TABLE linex.executions ADD CONSTRAINT executions_snapshot_binding UNIQUE (organization_id,project_id,task_id,id,snapshot_id);
ALTER TABLE linex.execution_corrections ADD CONSTRAINT execution_corrections_own_snapshot FOREIGN KEY (organization_id,project_id,task_id,execution_id,snapshot_id) REFERENCES linex.executions(organization_id,project_id,task_id,id,snapshot_id);

ALTER TABLE linex.tasks ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.tasks FORCE ROW LEVEL SECURITY;

CREATE POLICY tasks_read ON linex.tasks FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND tasks.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=tasks.project_id AND p.organization_id=tasks.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_has_project_access(p.organization_id,p.id))))))));

CREATE POLICY tasks_append ON linex.tasks FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND tasks.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=tasks.project_id AND p.organization_id=tasks.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.tasks FROM PUBLIC;

GRANT SELECT,INSERT ON linex.tasks TO linex_runtime;

CREATE POLICY tasks_mutate ON linex.tasks FOR UPDATE TO linex_runtime USING (linex.context_is_valid() AND tasks.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=tasks.project_id AND p.organization_id=tasks.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer'))))))))) WITH CHECK (linex.context_is_valid() AND tasks.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=tasks.project_id AND p.organization_id=tasks.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

GRANT UPDATE(lifecycle_state,scheduling_status,pause_reason,pause_until,revision,updated_at) ON linex.tasks TO linex_runtime;

ALTER TABLE linex.task_deliveries ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.task_deliveries FORCE ROW LEVEL SECURITY;

CREATE POLICY task_deliveries_read ON linex.task_deliveries FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND task_deliveries.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_deliveries.project_id AND p.organization_id=task_deliveries.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY task_deliveries_append ON linex.task_deliveries FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND task_deliveries.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_deliveries.project_id AND p.organization_id=task_deliveries.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.task_deliveries FROM PUBLIC;

GRANT SELECT,INSERT ON linex.task_deliveries TO linex_runtime;

ALTER TABLE linex.task_commands ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.task_commands FORCE ROW LEVEL SECURITY;

CREATE POLICY task_commands_read ON linex.task_commands FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND task_commands.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_commands.project_id AND p.organization_id=task_commands.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY task_commands_append ON linex.task_commands FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND task_commands.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_commands.project_id AND p.organization_id=task_commands.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.task_commands FROM PUBLIC;

GRANT SELECT,INSERT ON linex.task_commands TO linex_runtime;

ALTER TABLE linex.task_events ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.task_events FORCE ROW LEVEL SECURITY;

CREATE POLICY task_events_read ON linex.task_events FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND task_events.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_events.project_id AND p.organization_id=task_events.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_has_project_access(p.organization_id,p.id))))))));

CREATE POLICY task_events_append ON linex.task_events FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND task_events.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=task_events.project_id AND p.organization_id=task_events.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.task_events FROM PUBLIC;

GRANT SELECT,INSERT ON linex.task_events TO linex_runtime;

ALTER TABLE linex.execution_snapshots ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_snapshots FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_snapshots_read ON linex.execution_snapshots FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_snapshots.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_snapshots.project_id AND p.organization_id=execution_snapshots.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_snapshots_append ON linex.execution_snapshots FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_snapshots.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_snapshots.project_id AND p.organization_id=execution_snapshots.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_snapshots FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_snapshots TO linex_runtime;

ALTER TABLE linex.execution_snapshot_items ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_snapshot_items FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_snapshot_items_read ON linex.execution_snapshot_items FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_snapshot_items.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_snapshot_items.project_id AND p.organization_id=execution_snapshot_items.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_snapshot_items_append ON linex.execution_snapshot_items FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_snapshot_items.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_snapshot_items.project_id AND p.organization_id=execution_snapshot_items.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_snapshot_items FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_snapshot_items TO linex_runtime;

ALTER TABLE linex.executions ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.executions FORCE ROW LEVEL SECURITY;

CREATE POLICY executions_read ON linex.executions FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND executions.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=executions.project_id AND p.organization_id=executions.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY executions_append ON linex.executions FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND executions.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=executions.project_id AND p.organization_id=executions.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.executions FROM PUBLIC;

GRANT SELECT,INSERT ON linex.executions TO linex_runtime;

ALTER TABLE linex.execution_assignments ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_assignments FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_assignments_read ON linex.execution_assignments FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_assignments.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_assignments.project_id AND p.organization_id=execution_assignments.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_assignments_append ON linex.execution_assignments FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_assignments.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_assignments.project_id AND p.organization_id=execution_assignments.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_assignments FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_assignments TO linex_runtime;

ALTER TABLE linex.execution_events ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_events FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_events_read ON linex.execution_events FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_events.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_events.project_id AND p.organization_id=execution_events.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_events_append ON linex.execution_events FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_events.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_events.project_id AND p.organization_id=execution_events.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_events FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_events TO linex_runtime;

ALTER TABLE linex.execution_runtime ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_runtime FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_runtime_read ON linex.execution_runtime FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_runtime.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_runtime.project_id AND p.organization_id=execution_runtime.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_runtime_append ON linex.execution_runtime FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_runtime.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_runtime.project_id AND p.organization_id=execution_runtime.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_runtime FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_runtime TO linex_runtime;

CREATE POLICY execution_runtime_mutate ON linex.execution_runtime FOR UPDATE TO linex_runtime USING (linex.context_is_valid() AND execution_runtime.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_runtime.project_id AND p.organization_id=execution_runtime.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer'))))))))) WITH CHECK (linex.context_is_valid() AND execution_runtime.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_runtime.project_id AND p.organization_id=execution_runtime.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

GRANT UPDATE(revision,phase,fence,assignment_id,deadline,started_at,ended_at,updated_at) ON linex.execution_runtime TO linex_runtime;

ALTER TABLE linex.execution_stage_results ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_stage_results FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_stage_results_read ON linex.execution_stage_results FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_stage_results.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_stage_results.project_id AND p.organization_id=execution_stage_results.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_stage_results_append ON linex.execution_stage_results FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_stage_results.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_stage_results.project_id AND p.organization_id=execution_stage_results.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_stage_results FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_stage_results TO linex_runtime;

ALTER TABLE linex.execution_results ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_results FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_results_read ON linex.execution_results FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_results.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_results.project_id AND p.organization_id=execution_results.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_results_append ON linex.execution_results FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_results.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_results.project_id AND p.organization_id=execution_results.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_results FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_results TO linex_runtime;

ALTER TABLE linex.execution_corrections ENABLE ROW LEVEL SECURITY;

ALTER TABLE linex.execution_corrections FORCE ROW LEVEL SECURITY;

CREATE POLICY execution_corrections_read ON linex.execution_corrections FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND execution_corrections.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_corrections.project_id AND p.organization_id=execution_corrections.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

CREATE POLICY execution_corrections_append ON linex.execution_corrections FOR INSERT TO linex_runtime WITH CHECK (linex.context_is_valid() AND execution_corrections.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=execution_corrections.project_id AND p.organization_id=execution_corrections.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

REVOKE ALL ON linex.execution_corrections FROM PUBLIC;

GRANT SELECT,INSERT ON linex.execution_corrections TO linex_runtime;

-- Sealed snapshot membership cannot grow after an execution references it.
CREATE POLICY execution_snapshot_items_sealed ON linex.execution_snapshot_items AS RESTRICTIVE FOR INSERT TO linex_runtime WITH CHECK (NOT EXISTS (SELECT 1 FROM linex.executions e WHERE e.organization_id=execution_snapshot_items.organization_id AND e.project_id=execution_snapshot_items.project_id AND e.snapshot_id=execution_snapshot_items.snapshot_id));

ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_project_action_consistent;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_project_action_consistent CHECK ((action IN ('project_roles.list_as_admin','project_role.add','project_role.change','project_role.remove','project_role.implicit_revoke','project.create','project.edit','project.enable','project.disable','project.delete','project.restore','project.read_as_admin','project.recovery','project.settings.replace','project.settings.read_as_admin','project.settings.history_as_admin','project.setup.start','project.setup.complete','project.setup.label_intent','project.setup.label_result','project.setup.credential_use','project.setup.labels_observed','project.webhook.replace','workflow.task_create','workflow.command_record','workflow.execution_create','workflow.execution_append','workflow.correction_append','workflow.read_as_admin')) = (project_id IS NOT NULL));

ALTER TABLE linex.executions ADD CONSTRAINT executions_retention_binding FOREIGN KEY (organization_id,project_id,settings_revision_id,retention_days) REFERENCES linex.project_settings_revisions(organization_id,project_id,id,retention_days);
CREATE INDEX executions_retention ON linex.executions(organization_id,project_id,settings_revision_id,retention_days);

-- Developer workflow storage may serialize the project, never configure it.
CREATE POLICY projects_workflow_lock ON linex.projects FOR UPDATE TO linex_runtime USING (linex.context_is_valid() AND organization_id=linex.context_organization_id() AND current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND ordinary_access AND EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.organization_id=projects.organization_id AND a.project_id=projects.id AND m.user_id=linex.context_user_id() AND a.role='developer')) WITH CHECK (false);

ALTER TABLE linex.execution_events ADD CONSTRAINT execution_events_kind_binding UNIQUE (organization_id,project_id,task_id,execution_id,id,kind);
ALTER TABLE linex.execution_stage_results ADD COLUMN event_kind text NOT NULL DEFAULT 'stage' CHECK (event_kind='stage');
ALTER TABLE linex.execution_stage_results ADD CONSTRAINT execution_stage_event_kind FOREIGN KEY (organization_id,project_id,task_id,execution_id,event_id,event_kind) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,id,kind);
ALTER TABLE linex.execution_results ADD COLUMN event_kind text NOT NULL DEFAULT 'terminal' CHECK (event_kind='terminal');
ALTER TABLE linex.execution_results ADD CONSTRAINT execution_terminal_event_kind FOREIGN KEY (organization_id,project_id,task_id,execution_id,event_id,event_kind) REFERENCES linex.execution_events(organization_id,project_id,task_id,execution_id,id,kind);
ALTER TABLE linex.execution_events ADD CONSTRAINT execution_events_task_event FOREIGN KEY (organization_id,project_id,task_id,task_revision) REFERENCES linex.task_events(organization_id,project_id,task_id,revision) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX execution_events_task_event ON linex.execution_events(organization_id,project_id,task_id,task_revision);
ALTER TABLE linex.execution_corrections ADD COLUMN number bigint NOT NULL CHECK (number>0), ADD COLUMN predecessor_number bigint;
ALTER TABLE linex.execution_corrections ADD CONSTRAINT execution_corrections_order CHECK ((predecessor_id IS NULL AND predecessor_number IS NULL AND number=1) OR (predecessor_id IS NOT NULL AND predecessor_number IS NOT NULL AND predecessor_number=number-1));
ALTER TABLE linex.execution_corrections ADD CONSTRAINT execution_corrections_number_key UNIQUE (organization_id,project_id,task_id,execution_id,target_kind,target_id,number,id);
ALTER TABLE linex.execution_corrections ADD CONSTRAINT execution_corrections_ordered_predecessor FOREIGN KEY (organization_id,project_id,task_id,execution_id,target_kind,target_id,predecessor_number,predecessor_id) REFERENCES linex.execution_corrections(organization_id,project_id,task_id,execution_id,target_kind,target_id,number,id);

ALTER TABLE linex.task_events ADD COLUMN scheduling_status text NOT NULL CHECK (scheduling_status IN ('eligible','paused','not_applicable')), ADD COLUMN pause_reason text CHECK (pause_reason IN ('platform_maintenance','organization_suspended','project_disabled','credential_rate_limited','credential_unhealthy','secret_unavailable','waiting_for_capacity','concurrency_limit','provider_outage','prerequisites_unavailable')), ADD COLUMN pause_until timestamptz;
ALTER TABLE linex.task_events ADD CONSTRAINT task_events_scheduling_consistent CHECK ((scheduling_status='paused')=(pause_reason IS NOT NULL) AND (pause_until IS NULL OR scheduling_status='paused') AND (lifecycle_state NOT IN ('completed','canceled','failed') OR scheduling_status='not_applicable'));
ALTER TABLE linex.task_commands ADD COLUMN instruction text CHECK (octet_length(instruction) BETWEEN 1 AND 32768), ADD COLUMN source_connection_id uuid;
ALTER TABLE linex.task_commands ADD CONSTRAINT task_commands_instruction_consistent CHECK ((kind='steer')=(instruction IS NOT NULL));
ALTER TABLE linex.task_commands ADD CONSTRAINT task_commands_source_consistent CHECK ((origin IN ('plane','github'))=(source_connection_id IS NOT NULL));
ALTER TABLE linex.task_deliveries ADD CONSTRAINT task_deliveries_command_binding UNIQUE (organization_id,project_id,connection_id,id,provider);
ALTER TABLE linex.task_commands ADD CONSTRAINT task_commands_delivery_binding FOREIGN KEY (organization_id,project_id,source_connection_id,delivery_id,origin) REFERENCES linex.task_deliveries(organization_id,project_id,connection_id,id,provider);
CREATE UNIQUE INDEX task_commands_provider_source ON linex.task_commands(organization_id,source_connection_id,origin,source_id,source_version) WHERE origin IN ('plane','github');
CREATE UNIQUE INDEX task_commands_ui_source ON linex.task_commands(organization_id,project_id,origin,source_id,source_version) WHERE origin IN ('ui','manager');

ALTER TABLE linex.project_settings_revisions ADD CONSTRAINT project_settings_identity_number UNIQUE (organization_id,project_id,id,number);
ALTER TABLE linex.tasks ADD COLUMN settings_number bigint NOT NULL CHECK (settings_number>0);
ALTER TABLE linex.tasks ADD CONSTRAINT tasks_settings_number FOREIGN KEY (organization_id,project_id,settings_revision_id,settings_number) REFERENCES linex.project_settings_revisions(organization_id,project_id,id,number);
ALTER TABLE linex.executions ADD COLUMN settings_number bigint NOT NULL CHECK (settings_number>0);
ALTER TABLE linex.executions ADD CONSTRAINT executions_settings_number FOREIGN KEY (organization_id,project_id,settings_revision_id,settings_number) REFERENCES linex.project_settings_revisions(organization_id,project_id,id,number);
CREATE POLICY project_settings_heads_workflow_read ON linex.project_settings_heads FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND project_settings_heads.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.id=project_settings_heads.project_id AND p.organization_id=project_settings_heads.organization_id AND p.ordinary_access AND ((current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='tenant' AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=p.organization_id AND o.lifecycle_state='active') AND ((current_setting('linex.system_actor',true)='manager') OR (linex.context_user_is_active() AND (linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role IN ('operator','developer')))))))));

ALTER TABLE linex.execution_events ADD COLUMN origin text NOT NULL CHECK (origin IN ('plane','github','ui','manager'));

-- Unknown provider versions remain unknown; their delivery supplies identity.
ALTER TABLE linex.task_commands ALTER COLUMN source_version DROP NOT NULL;
ALTER TABLE linex.task_commands ADD COLUMN identity_delivery_id uuid GENERATED ALWAYS AS (CASE WHEN source_version IS NULL THEN delivery_id ELSE NULL END) STORED;
ALTER TABLE linex.task_commands ADD CONSTRAINT task_commands_version_or_delivery CHECK (source_version IS NOT NULL OR delivery_id IS NOT NULL);
DROP INDEX linex.task_commands_provider_source;
CREATE UNIQUE INDEX task_commands_provider_source ON linex.task_commands(organization_id,source_connection_id,origin,source_id,source_version,identity_delivery_id) NULLS NOT DISTINCT WHERE origin IN ('plane','github');
