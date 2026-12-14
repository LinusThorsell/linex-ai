ALTER TABLE linex.codex_credential_versions
    ADD CONSTRAINT codex_versions_organization_id_unique UNIQUE (organization_id, id);

ALTER TABLE linex.executions
    DROP CONSTRAINT executions_credential_version_id_check,
    ADD CONSTRAINT executions_codex_credential_pin
        FOREIGN KEY (organization_id, credential_version_id)
        REFERENCES linex.codex_credential_versions (organization_id, id);
CREATE INDEX executions_codex_credential_pin ON linex.executions (organization_id, credential_version_id)
    WHERE credential_version_id IS NOT NULL;

ALTER TABLE linex.codex_credential_heads
    ADD COLUMN revoked_before timestamptz,
    ADD COLUMN tested_used_percent smallint CHECK (tested_used_percent BETWEEN 0 AND 100),
    ADD COLUMN tested_resets_at timestamptz,
    ADD COLUMN tested_rate_limited boolean,
    ADD COLUMN tested_after_use bigint NOT NULL DEFAULT 0 CHECK (tested_after_use >= 0);
GRANT UPDATE (revoked_before, tested_used_percent, tested_resets_at, tested_rate_limited, tested_after_use) ON linex.codex_credential_heads TO linex_runtime;

CREATE TABLE linex.codex_refresh_current (
    organization_id uuid NOT NULL,
    version_id uuid NOT NULL,
    kind text NOT NULL DEFAULT 'chatgpt' CHECK (kind = 'chatgpt'),
    generation bigint NOT NULL CHECK (generation > 0),
    material_id uuid NOT NULL UNIQUE CHECK (uuid_extract_version(material_id) IS NOT DISTINCT FROM 7::smallint),
    algorithm text NOT NULL CHECK (algorithm = 'AES-256-GCM'),
    key_version text NOT NULL REFERENCES linex.credential_key_references(key_version),
    nonce bytea NOT NULL CHECK (octet_length(nonce) = 12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) BETWEEN 17 AND 262160),
    PRIMARY KEY (organization_id, version_id),
    UNIQUE (key_version, nonce),
    FOREIGN KEY (organization_id, version_id, kind)
        REFERENCES linex.codex_credential_versions (organization_id, id, kind)
);
CREATE INDEX codex_refresh_current_rotation ON linex.codex_refresh_current (key_version, organization_id, version_id);

CREATE TABLE linex.codex_use_state (
    organization_id uuid NOT NULL,
    version_id uuid NOT NULL,
    issued bigint NOT NULL DEFAULT 0 CHECK (issued >= 0),
    observed bigint NOT NULL DEFAULT 0 CHECK (observed >= 0 AND observed <= issued),
    observed_at timestamptz,
    health text CHECK (health IN ('healthy', 'denied', 'rate_limited', 'unavailable', 'invalid_response')),
    last_success_at timestamptz,
    used_percent smallint CHECK (used_percent BETWEEN 0 AND 100),
    resets_at timestamptz,
    rate_limited boolean,
    refresh_conflicts smallint NOT NULL DEFAULT 0 CHECK (refresh_conflicts BETWEEN 0 AND 2),
    failure text CHECK (failure IN ('authentication_failed', 'refresh_conflicts', 'refresh_save_failed')),
    PRIMARY KEY (organization_id, version_id),
    FOREIGN KEY (organization_id, version_id) REFERENCES linex.codex_credential_versions (organization_id, id)
);

CREATE TABLE linex.codex_execution_uses (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    execution_id uuid NOT NULL,
    assignment_id uuid NOT NULL,
    generation bigint NOT NULL CHECK (generation >= 0),
    serial bigint NOT NULL CHECK (serial > 0),
    retry_used boolean NOT NULL DEFAULT false,
    reported boolean NOT NULL DEFAULT false,
    refresh_result text CHECK (refresh_result IN ('stored', 'superseded', 'failed')),
    PRIMARY KEY (organization_id, project_id, task_id, execution_id),
    FOREIGN KEY (organization_id, project_id, task_id, execution_id, assignment_id)
        REFERENCES linex.execution_assignments (organization_id, project_id, task_id, execution_id, id)
);
CREATE INDEX codex_execution_uses_assignment
    ON linex.codex_execution_uses (organization_id, project_id, task_id, execution_id, assignment_id);

ALTER TABLE linex.codex_refresh_current ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_refresh_current FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_use_state ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_use_state FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_execution_uses ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_execution_uses FORCE ROW LEVEL SECURITY;

GRANT SELECT, INSERT ON linex.codex_refresh_current, linex.codex_use_state, linex.codex_execution_uses TO linex_runtime;
GRANT UPDATE (generation, material_id, key_version, nonce, ciphertext) ON linex.codex_refresh_current TO linex_runtime;
GRANT UPDATE (issued, observed, observed_at, health, last_success_at, used_percent, resets_at, rate_limited, refresh_conflicts, failure)
    ON linex.codex_use_state TO linex_runtime;
GRANT UPDATE (assignment_id, generation, serial, retry_used, reported, refresh_result)
    ON linex.codex_execution_uses TO linex_runtime;

CREATE POLICY codex_heads_manager_read ON linex.codex_credential_heads FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager');

CREATE POLICY codex_versions_execution_read ON linex.codex_credential_versions FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND id::text = current_setting('linex.codex_use_version', true));

CREATE POLICY codex_refresh_execution_read ON linex.codex_refresh_current FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND version_id::text = current_setting('linex.codex_use_version', true));
CREATE POLICY codex_refresh_owner_read ON linex.codex_refresh_current FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode', true) = 'platform_organization'
             OR (current_setting('linex.context_mode', true) = 'tenant'
                 AND linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))));
CREATE POLICY codex_refresh_insert ON linex.codex_refresh_current FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND version_id::text = current_setting('linex.codex_use_version', true)
        AND EXISTS (SELECT 1 FROM linex.credential_key_write_gate AS gate
            WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = codex_refresh_current.key_version)));
CREATE POLICY codex_refresh_update ON linex.codex_refresh_current FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND version_id::text = current_setting('linex.codex_use_version', true))
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND version_id::text = current_setting('linex.codex_use_version', true)
        AND EXISTS (SELECT 1 FROM linex.credential_key_write_gate AS gate
            WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = codex_refresh_current.key_version)));
CREATE POLICY codex_refresh_rotation ON linex.codex_refresh_current FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on');

CREATE POLICY codex_state_read ON linex.codex_use_state FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND EXISTS (SELECT 1 FROM linex.codex_credential_heads AS head
            WHERE head.organization_id = codex_use_state.organization_id AND head.active_version_id = codex_use_state.version_id));
CREATE POLICY codex_state_manager ON linex.codex_use_state TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND version_id::text = current_setting('linex.codex_use_version', true));

CREATE POLICY codex_execution_uses_manager ON linex.codex_execution_uses TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND execution_id::text = current_setting('linex.codex_use_execution', true));

CREATE TABLE linex.codex_queue_reconciliation (
    organization_id uuid PRIMARY KEY REFERENCES linex.organizations(id),
    due_at timestamptz,
    scan_started_at timestamptz,
    after_task uuid,
    CHECK ((scan_started_at IS NULL) = (after_task IS NULL))
);
CREATE INDEX codex_queue_reconciliation_due ON linex.codex_queue_reconciliation (due_at, organization_id)
    WHERE due_at IS NOT NULL;
CREATE INDEX tasks_codex_queue ON linex.tasks (organization_id, id)
    WHERE lifecycle_state IN ('queued', 'revision_queued');

ALTER TABLE linex.codex_queue_reconciliation ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.codex_queue_reconciliation FORCE ROW LEVEL SECURITY;
GRANT SELECT, INSERT ON linex.codex_queue_reconciliation TO linex_runtime;
GRANT UPDATE (due_at, scan_started_at, after_task) ON linex.codex_queue_reconciliation TO linex_runtime;

CREATE POLICY codex_queue_dispatch ON linex.codex_queue_reconciliation FOR SELECT TO linex_runtime
    USING (current_setting('linex.context_mode', true) = 'codex_queue_dispatch'
        AND current_setting('linex.system_actor', true) = 'manager');
CREATE POLICY codex_queue_tenant ON linex.codex_queue_reconciliation TO linex_runtime
    USING (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND (current_setting('linex.context_mode', true) = 'platform_organization'
             OR (current_setting('linex.context_mode', true) = 'tenant'
                 AND (current_setting('linex.system_actor', true) = 'manager'
                      OR (linex.context_user_is_active() AND linex.current_user_is_owner(organization_id))))));

CREATE POLICY audit_codex_execution_use ON linex.audit_events FOR INSERT TO linex_runtime
    WITH CHECK (linex.context_is_valid() AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND actor_type = 'system' AND actor_system = 'manager' AND actor_user_id IS NULL
        AND project_id IS NULL AND effective_scope = 'organization'
        AND target_type = 'organization' AND target_id = organization_id
        AND action IN ('codex_credential.checkout', 'codex_credential.failure')
        AND after_state->>'execution_id' = current_setting('linex.codex_use_execution', true)
        AND after_state->>'version_id' = current_setting('linex.codex_use_version', true));
