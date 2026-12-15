-- Owner approval of the exact destination of a credential-version check.
CREATE TABLE linex.secret_oci_check_targets (
    organization_id uuid NOT NULL,
    secret_id uuid NOT NULL,
    version_id uuid NOT NULL,
    generation uuid NOT NULL CHECK (uuid_extract_version(generation) IS NOT DISTINCT FROM 7::smallint),
    hostname text NOT NULL CHECK (octet_length(hostname) BETWEEN 1 AND 253),
    repository text NOT NULL CHECK (octet_length(repository) BETWEEN 1 AND 255),
    PRIMARY KEY (organization_id, secret_id, version_id),
    FOREIGN KEY (organization_id, secret_id, version_id)
        REFERENCES linex.secret_value_versions(organization_id, secret_id, id)
);

ALTER TABLE linex.secret_oci_check_targets ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.secret_oci_check_targets FORCE ROW LEVEL SECURITY;
GRANT SELECT, INSERT ON linex.secret_oci_check_targets TO linex_runtime;
GRANT UPDATE (generation, hostname, repository) ON linex.secret_oci_check_targets TO linex_runtime;

CREATE POLICY secret_oci_check_targets_read ON linex.secret_oci_check_targets
    FOR SELECT TO linex_runtime
    USING (
        linex.context_is_valid()
        AND organization_id = linex.context_organization_id()
        AND (
            current_setting('linex.context_mode', true) = 'platform_organization'
            OR (current_setting('linex.context_mode', true) = 'tenant'
                AND linex.context_user_is_active()
                AND linex.current_user_is_owner(organization_id))
        )
    );

CREATE POLICY secret_oci_check_targets_owner ON linex.secret_oci_check_targets TO linex_runtime
    USING (
        linex.context_is_valid()
        AND organization_id = linex.context_organization_id()
        AND current_setting('linex.context_mode', true) = 'tenant'
        AND linex.context_user_is_active()
        AND linex.current_user_is_owner(organization_id)
    );

-- An explicitly authorized check may read only the current active OCI envelope.
CREATE POLICY secret_value_envelopes_oci_check ON linex.secret_value_envelopes
    FOR SELECT TO linex_runtime
    USING (
        linex.context_is_valid()
        AND organization_id = linex.context_organization_id()
        AND kind = 'oci_registry'
        AND secret_id::text = current_setting('linex.oci_check_secret', true)
        AND version_id::text = current_setting('linex.oci_check_version', true)
        AND EXISTS (
            SELECT 1 FROM linex.secret_oci_check_targets t
            WHERE (t.organization_id, t.secret_id, t.version_id) =
                (secret_value_envelopes.organization_id, secret_value_envelopes.secret_id, secret_value_envelopes.version_id)
              AND t.hostname = current_setting('linex.oci_check_hostname', true)
              AND t.repository = current_setting('linex.oci_check_repository', true)
        )
        AND (
            current_setting('linex.context_mode', true) = 'platform_organization'
            OR (current_setting('linex.context_mode', true) = 'tenant'
                AND linex.context_user_is_active()
                AND linex.current_user_is_owner(organization_id))
        )
        AND EXISTS (
            SELECT 1 FROM linex.organization_secrets s
            JOIN linex.secret_value_versions v
              ON (v.organization_id, v.secret_id, v.id) = (s.organization_id, s.id, s.current_version_id)
            WHERE (s.organization_id, s.id, s.current_version_id) =
                (secret_value_envelopes.organization_id, secret_value_envelopes.secret_id, secret_value_envelopes.version_id)
              AND s.removed_at IS NULL AND v.revoked_at IS NULL
        )
    );
