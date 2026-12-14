-- M5.1. Live ciphertext retains immediate foreign keys to the metadata catalog.
-- A transaction-scoped write guard in Rust serializes writer admission and cutover.
CREATE TABLE linex.credential_key_write_gate (
    singleton boolean PRIMARY KEY CHECK (singleton),
    key_version text CHECK (octet_length(key_version) BETWEEN 1 AND 128)
);
INSERT INTO linex.credential_key_write_gate (singleton) VALUES (true);

CREATE TABLE linex.credential_key_rotations (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    github_user_id bigint NOT NULL CHECK (github_user_id > 0),
    correlation_id uuid NOT NULL CHECK (uuid_extract_version(correlation_id) IS NOT DISTINCT FROM 7::smallint),
    source_version text NOT NULL CHECK (octet_length(source_version) BETWEEN 1 AND 128),
    destination_version text NOT NULL CHECK (octet_length(destination_version) BETWEEN 1 AND 128),
    reason text NOT NULL CHECK (reason IN ('scheduled_rotation', 'suspected_exposure', 'key_age')),
    state text NOT NULL CHECK (state IN ('running', 'blocked', 'verified', 'retired', 'superseded')),
    after_organization_id uuid,
    envelopes_rotated bigint NOT NULL DEFAULT 0 CHECK (envelopes_rotated >= 0),
    error_code text CHECK (error_code IN ('credential_unreadable', 'forbidden', 'live_reference')),
    created_at timestamptz NOT NULL,
    live_verified_at timestamptz CHECK (live_verified_at >= created_at),
    retired_at timestamptz CHECK (retired_at >= live_verified_at),
    backup_evidence_id uuid CHECK (backup_evidence_id IS NULL OR uuid_extract_version(backup_evidence_id) IS NOT DISTINCT FROM 7::smallint),
    backup_evidence_kind text CHECK (backup_evidence_kind IN ('aged_out', 'separate_recovery')),
    backup_covered_through timestamptz,
    CHECK (source_version <> destination_version),
    CHECK ((state = 'blocked') = (error_code IS NOT NULL)),
    CHECK ((state IN ('verified', 'retired')) = (live_verified_at IS NOT NULL)),
    CHECK ((state = 'retired') = (retired_at IS NOT NULL)),
    CHECK ((state = 'retired') = (backup_evidence_id IS NOT NULL)),
    CHECK ((state = 'retired') = (backup_evidence_kind IS NOT NULL)),
    CHECK ((state = 'retired') = (backup_covered_through IS NOT NULL))
);
CREATE UNIQUE INDEX credential_key_rotations_active ON linex.credential_key_rotations ((true))
    WHERE state IN ('running', 'blocked');
CREATE INDEX credential_key_rotations_actor ON linex.credential_key_rotations (actor_user_id);
CREATE INDEX credential_key_rotations_source ON linex.credential_key_rotations (source_version);

CREATE INDEX plane_credential_versions_rotation ON linex.plane_credential_versions (key_version, organization_id, id);
CREATE INDEX project_webhook_versions_rotation ON linex.project_webhook_versions (key_version, organization_id, id);
CREATE INDEX github_connection_operations_rotation ON linex.github_connection_operations (key_version, organization_id, id)
    WHERE key_version IS NOT NULL;

ALTER TABLE linex.credential_key_write_gate ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.credential_key_write_gate FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.credential_key_rotations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.credential_key_rotations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.credential_key_references ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.credential_key_references FORCE ROW LEVEL SECURITY;

GRANT SELECT ON linex.credential_key_write_gate TO linex_runtime;
GRANT UPDATE (key_version) ON linex.credential_key_write_gate TO linex_runtime;
GRANT SELECT, INSERT ON linex.credential_key_rotations TO linex_runtime;
GRANT UPDATE (state, after_organization_id, envelopes_rotated, error_code, live_verified_at,
    retired_at, backup_evidence_id, backup_evidence_kind, backup_covered_through)
    ON linex.credential_key_rotations TO linex_runtime;
GRANT DELETE ON linex.credential_key_references TO linex_runtime;
GRANT UPDATE (key_version, nonce, ciphertext) ON linex.plane_credential_versions, linex.project_webhook_versions TO linex_runtime;

CREATE POLICY credential_key_gate_read ON linex.credential_key_write_gate FOR SELECT TO linex_runtime USING (true);
CREATE POLICY credential_key_gate_update ON linex.credential_key_write_gate FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_global')
    WITH CHECK (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_global');
CREATE POLICY credential_key_operations_platform ON linex.credential_key_rotations TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_global')
    WITH CHECK (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_global');

CREATE POLICY credential_key_catalog_read ON linex.credential_key_references FOR SELECT TO linex_runtime USING (true);
CREATE POLICY credential_key_catalog_insert ON linex.credential_key_references FOR INSERT TO linex_runtime
    WITH CHECK (EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = credential_key_references.key_version)
    ));
CREATE POLICY credential_key_catalog_retire ON linex.credential_key_references FOR DELETE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_global'
        AND EXISTS (
            SELECT 1 FROM linex.credential_key_rotations AS rotation
            WHERE rotation.source_version = credential_key_references.key_version AND rotation.state IN ('running', 'verified')
        )
        AND EXISTS (
            SELECT 1 FROM linex.credential_key_write_gate AS gate
            WHERE gate.singleton AND gate.key_version <> credential_key_references.key_version
        ));

-- This scope uses the existing explicit platform organization context and an
-- additional transaction-local marker. It never bypasses forced tenant RLS.
CREATE POLICY plane_credential_versions_rotation_read ON linex.plane_credential_versions FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());
CREATE POLICY plane_credential_versions_rotation_update ON linex.plane_credential_versions FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());
CREATE POLICY plane_credential_versions_envelope_fence ON linex.plane_credential_versions AS RESTRICTIVE FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());

CREATE POLICY project_webhook_versions_rotation_read ON linex.project_webhook_versions FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());
CREATE POLICY project_webhook_versions_rotation_update ON linex.project_webhook_versions FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());
CREATE POLICY project_webhook_versions_envelope_fence ON linex.project_webhook_versions AS RESTRICTIVE FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id());

CREATE POLICY github_connection_operations_rotation_read ON linex.github_connection_operations FOR SELECT TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id()
        AND key_version IS NOT NULL);
CREATE POLICY github_connection_operations_rotation_update ON linex.github_connection_operations FOR UPDATE TO linex_runtime
    USING (linex.context_is_valid() AND current_setting('linex.context_mode', true) = 'platform_organization'
        AND current_setting('linex.credential_rotation', true) = 'on' AND organization_id = linex.context_organization_id()
        AND key_version IS NOT NULL);

-- Dispatch can only observe outstanding metadata and record a denied intent.
CREATE POLICY credential_key_operations_dispatch_read ON linex.credential_key_rotations FOR SELECT TO linex_runtime
    USING (current_setting('linex.context_mode', true) = 'credential_key_dispatch'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND state IN ('running', 'blocked'));
CREATE POLICY credential_key_operations_dispatch_reject ON linex.credential_key_rotations FOR UPDATE TO linex_runtime
    USING (current_setting('linex.context_mode', true) = 'credential_key_dispatch'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND id::text = current_setting('linex.credential_rotation', true) AND state = 'running')
    WITH CHECK (current_setting('linex.context_mode', true) = 'credential_key_dispatch'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND id::text = current_setting('linex.credential_rotation', true)
        AND state = 'blocked' AND error_code = 'forbidden');
CREATE POLICY audit_credential_rotation_denied ON linex.audit_events FOR INSERT TO linex_runtime
    WITH CHECK (current_setting('linex.context_mode', true) = 'credential_key_dispatch'
        AND current_setting('linex.system_actor', true) = 'manager'
        AND effective_scope = 'platform_global' AND organization_id IS NULL
        AND action = 'credential_rotation.forbidden' AND target_type = 'configuration_collection'
        AND EXISTS (
            SELECT 1 FROM linex.credential_key_rotations AS rotation
            WHERE rotation.id::text = current_setting('linex.credential_rotation', true)
                AND rotation.actor_user_id = audit_events.actor_user_id
                AND rotation.correlation_id = audit_events.correlation_id
                AND rotation.state = 'blocked' AND rotation.error_code = 'forbidden'
        ));

CREATE POLICY plane_credential_versions_writer ON linex.plane_credential_versions AS RESTRICTIVE FOR INSERT TO linex_runtime
    WITH CHECK (EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = plane_credential_versions.key_version)
    ));
CREATE POLICY project_webhook_versions_writer ON linex.project_webhook_versions AS RESTRICTIVE FOR INSERT TO linex_runtime
    WITH CHECK (EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = project_webhook_versions.key_version)
    ));
CREATE POLICY github_connection_operations_writer ON linex.github_connection_operations AS RESTRICTIVE FOR INSERT TO linex_runtime
    WITH CHECK (key_version IS NULL OR EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = github_connection_operations.key_version)
    ));
CREATE POLICY github_connection_operations_writer_update ON linex.github_connection_operations AS RESTRICTIVE FOR UPDATE TO linex_runtime
    USING (true)
    WITH CHECK (key_version IS NULL OR EXISTS (
        SELECT 1 FROM linex.credential_key_write_gate AS gate
        WHERE gate.singleton AND (gate.key_version IS NULL OR gate.key_version = github_connection_operations.key_version)
    ));
