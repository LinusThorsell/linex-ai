-- M3.6: narrow durable setup state; all orchestration and verification is Rust-owned.
CREATE TABLE linex.project_webhooks (
    project_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    callback_locator bytea NOT NULL CHECK (octet_length(callback_locator)=32),
    current_version_id uuid,
    secret_number bigint NOT NULL CHECK (secret_number>=0),
    updated_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id),
    CHECK ((current_version_id IS NULL)=(secret_number=0))
);
CREATE TABLE linex.project_webhook_routes (
    locator_hash bytea PRIMARY KEY CHECK (octet_length(locator_hash)=32),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    UNIQUE (organization_id,project_id),
    FOREIGN KEY (organization_id,project_id) REFERENCES linex.project_webhooks(organization_id,project_id)
);
CREATE TABLE linex.project_webhook_versions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    number bigint NOT NULL CHECK (number>0),
    credential_type text NOT NULL CHECK (credential_type='ticket_webhook_secret'),
    algorithm text NOT NULL CHECK (algorithm='AES-256-GCM'),
    key_version text NOT NULL REFERENCES linex.credential_key_references(key_version),
    nonce bytea NOT NULL CHECK (octet_length(nonce)=12),
    ciphertext bytea NOT NULL CHECK (octet_length(ciphertext) BETWEEN 17 AND 4112),
    author_user_id uuid NOT NULL REFERENCES linex.users(id),
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,number),
    UNIQUE (key_version,nonce),
    FOREIGN KEY (organization_id,project_id) REFERENCES linex.project_webhooks(organization_id,project_id)
);
CREATE INDEX project_webhook_versions_author ON linex.project_webhook_versions(author_user_id);
ALTER TABLE linex.project_webhooks ADD CONSTRAINT project_webhooks_current_version_fk FOREIGN KEY (organization_id,project_id,current_version_id) REFERENCES linex.project_webhook_versions(organization_id,project_id,id) DEFERRABLE INITIALLY DEFERRED;
CREATE INDEX project_webhooks_version ON linex.project_webhooks(organization_id,project_id,current_version_id);
CREATE TABLE linex.project_setup_operations (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    number bigint NOT NULL CHECK (number>0),
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    administrative_reason text CHECK (octet_length(administrative_reason) BETWEEN 1 AND 500),
    project_revision bigint NOT NULL CHECK (project_revision>0),
    settings_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_connection_revision bigint NOT NULL CHECK (plane_connection_revision>0),
    plane_credential_version uuid NOT NULL,
    github_connection_id uuid NOT NULL,
    github_connection_revision bigint NOT NULL CHECK (github_connection_revision>0),
    github_repository_observation uuid,
    webhook_secret_version uuid,
    state text NOT NULL CHECK (state IN ('pending','running','succeeded','failed','canceled')),
    fence bigint NOT NULL CHECK (fence>=0),
    provider_generation bigint CHECK (provider_generation>0),
    attempts smallint NOT NULL CHECK (attempts BETWEEN 0 AND 4),
    lease_until timestamptz,
    retry_at timestamptz,
    error_code text CHECK (error_code IN ('permission_missing','resource_missing','rate_limited','unavailable','invalid_response','stale_configuration','forbidden')),
    created_at timestamptz NOT NULL,
    finished_at timestamptz,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,number),
    UNIQUE (organization_id,plane_connection_id,id),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id),
    FOREIGN KEY (organization_id,project_id,settings_id) REFERENCES linex.project_settings_revisions(organization_id,project_id,id),
    FOREIGN KEY (organization_id,plane_connection_id,plane_credential_version) REFERENCES linex.plane_credential_versions(organization_id,connection_id,id),
    FOREIGN KEY (organization_id,github_connection_id) REFERENCES linex.github_connections(organization_id,id),
    FOREIGN KEY (organization_id,github_connection_id,github_repository_observation) REFERENCES linex.github_connection_operations(organization_id,connection_id,id),
    FOREIGN KEY (organization_id,project_id,webhook_secret_version) REFERENCES linex.project_webhook_versions(organization_id,project_id,id),
    CHECK ((state='running')=(lease_until IS NOT NULL)),
    CHECK ((state IN ('succeeded','failed','canceled'))=(finished_at IS NOT NULL)),
    CHECK (state<>'running' OR (attempts>0 AND provider_generation IS NOT NULL))
);
CREATE UNIQUE INDEX project_setup_operations_active ON linex.project_setup_operations(organization_id,project_id) WHERE state IN ('pending','running');
CREATE INDEX project_setup_operations_actor ON linex.project_setup_operations(actor_user_id);
CREATE INDEX project_setup_operations_settings ON linex.project_setup_operations(organization_id,project_id,settings_id);
CREATE INDEX project_setup_operations_plane ON linex.project_setup_operations(organization_id,plane_connection_id,plane_credential_version);
CREATE INDEX project_setup_operations_github ON linex.project_setup_operations(organization_id,github_connection_id);
CREATE INDEX project_setup_operations_github_observation ON linex.project_setup_operations(organization_id,github_connection_id,github_repository_observation);
CREATE INDEX project_setup_operations_webhook ON linex.project_setup_operations(organization_id,project_id,webhook_secret_version);
CREATE TABLE linex.project_setup_idempotency (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    actor_user_id uuid NOT NULL REFERENCES linex.users(id),
    key_digest bytea NOT NULL CHECK (octet_length(key_digest)=32),
    fingerprint bytea NOT NULL CHECK (octet_length(fingerprint)=32),
    operation_id uuid NOT NULL,
    expires_at timestamptz NOT NULL,
    PRIMARY KEY (organization_id,project_id,actor_user_id,key_digest),
    FOREIGN KEY (organization_id,project_id,operation_id) REFERENCES linex.project_setup_operations(organization_id,project_id,id)
);
CREATE INDEX project_setup_idempotency_actor ON linex.project_setup_idempotency(actor_user_id);
CREATE INDEX project_setup_idempotency_operation ON linex.project_setup_idempotency(organization_id,project_id,operation_id);
CREATE TABLE linex.project_setup_label_intents (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    operation_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_namespace text NOT NULL CHECK (octet_length(plane_namespace) BETWEEN 1 AND 256),
    label_name text NOT NULL CHECK (octet_length(label_name) BETWEEN 1 AND 255 AND label_name=btrim(label_name) AND label_name !~ '[[:cntrl:]]'),
    disposition text NOT NULL CHECK (disposition IN ('uncertain','rejected','reported_success','permission_denied')),
    created_at timestamptz NOT NULL,
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,plane_connection_id,id),
    FOREIGN KEY (organization_id,project_id,operation_id) REFERENCES linex.project_setup_operations(organization_id,project_id,id),
    FOREIGN KEY (organization_id,plane_connection_id) REFERENCES linex.plane_connections(organization_id,id)
);
CREATE INDEX project_setup_label_intents_operation ON linex.project_setup_label_intents(organization_id,project_id,operation_id);
CREATE INDEX project_setup_label_intents_connection ON linex.project_setup_label_intents(organization_id,plane_connection_id);

CREATE TABLE linex.project_setup_provider_leases (
    organization_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_namespace text NOT NULL CHECK (octet_length(plane_namespace) BETWEEN 1 AND 256),
    operation_id uuid NOT NULL,
    generation bigint NOT NULL CHECK (generation>0),
    lease_until timestamptz NOT NULL,
    PRIMARY KEY (organization_id,plane_connection_id,plane_namespace),
    FOREIGN KEY (organization_id,plane_connection_id,operation_id) REFERENCES linex.project_setup_operations(organization_id,plane_connection_id,id)
);
CREATE INDEX project_setup_provider_leases_operation ON linex.project_setup_provider_leases(organization_id,plane_connection_id,operation_id);
CREATE TABLE linex.project_setup_label_coordination (
    organization_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_namespace text NOT NULL CHECK (octet_length(plane_namespace) BETWEEN 1 AND 256),
    label_name text NOT NULL CHECK (octet_length(label_name) BETWEEN 1 AND 255 AND label_name=btrim(label_name) AND label_name !~ '[[:cntrl:]]'),
    effect_id uuid NOT NULL CHECK (uuid_extract_version(effect_id) IS NOT DISTINCT FROM 7::smallint),
    disposition text NOT NULL CHECK (disposition IN ('uncertain','rejected','reported_success','permission_denied','observed')),
    observed_id text CHECK (octet_length(observed_id) BETWEEN 1 AND 256),
    observed_at timestamptz,
    PRIMARY KEY (organization_id,plane_connection_id,plane_namespace,label_name),
    FOREIGN KEY (organization_id,plane_connection_id) REFERENCES linex.plane_connections(organization_id,id),
    FOREIGN KEY (organization_id,plane_connection_id,effect_id) REFERENCES linex.project_setup_label_intents(organization_id,plane_connection_id,id),
    CHECK ((observed_id IS NULL)=(observed_at IS NULL)),
    CHECK ((disposition='observed')=(observed_id IS NOT NULL AND observed_at IS NOT NULL))
);
CREATE INDEX project_setup_label_coordination_effect ON linex.project_setup_label_coordination(effect_id);

CREATE TABLE linex.project_setup_label_results (
    effect_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    disposition text NOT NULL CHECK (disposition IN ('uncertain','rejected','reported_success','permission_denied')),
    provider_id text CHECK (octet_length(provider_id) BETWEEN 1 AND 256),
    observed_at timestamptz NOT NULL,
    FOREIGN KEY (organization_id,project_id,effect_id) REFERENCES linex.project_setup_label_intents(organization_id,project_id,id),
    CHECK ((disposition='reported_success')=(provider_id IS NOT NULL))
);
CREATE INDEX project_setup_label_results_scope ON linex.project_setup_label_results(organization_id,project_id,effect_id);
CREATE TABLE linex.project_setup_observations (
    operation_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    observed_at timestamptz NOT NULL,
    labels jsonb NOT NULL CHECK (jsonb_typeof(labels)='array' AND octet_length(labels::text)<=1048576),
    states jsonb NOT NULL CHECK (jsonb_typeof(states)='array' AND octet_length(states::text)<=1048576),
    manual_labels jsonb NOT NULL CHECK (jsonb_typeof(manual_labels)='array' AND jsonb_array_length(manual_labels)<=6 AND octet_length(manual_labels::text)<=4096),
    github jsonb CHECK (github IS NULL OR (jsonb_typeof(github)='object' AND octet_length(github::text)<=16384)),
    github_error text CHECK (github_error IN ('permission_missing','resource_missing','rate_limited','unavailable','invalid_response')),
    CHECK (github IS NULL OR github_error IS NULL),
    uncertain_labels jsonb NOT NULL CHECK (jsonb_typeof(uncertain_labels)='array' AND jsonb_array_length(uncertain_labels)<=6 AND octet_length(uncertain_labels::text)<=4096),
    FOREIGN KEY (organization_id,project_id,operation_id) REFERENCES linex.project_setup_operations(organization_id,project_id,id)
);
CREATE INDEX project_setup_observations_recent ON linex.project_setup_observations(organization_id,project_id,observed_at DESC,operation_id DESC);
CREATE TABLE linex.project_webhook_receipts (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    project_revision bigint NOT NULL CHECK (project_revision>0),
    secret_version_id uuid NOT NULL,
    plane_connection_id uuid NOT NULL,
    plane_project_id text NOT NULL CHECK (octet_length(plane_project_id)=36),
    delivery_id text NOT NULL CHECK (octet_length(delivery_id)=36),
    event_id text CHECK (octet_length(event_id)=36),
    format text NOT NULL CHECK (format IN ('legacy','v2')),
    body_sha256 bytea NOT NULL CHECK (octet_length(body_sha256)=32),
    received_at timestamptz NOT NULL,
    UNIQUE (organization_id,plane_connection_id,delivery_id),
    FOREIGN KEY (organization_id,project_id,secret_version_id) REFERENCES linex.project_webhook_versions(organization_id,project_id,id),
    FOREIGN KEY (organization_id,plane_connection_id) REFERENCES linex.plane_connections(organization_id,id)
);
CREATE INDEX project_webhook_receipts_recent ON linex.project_webhook_receipts(organization_id,project_id,secret_version_id,project_revision,received_at DESC);

ALTER TABLE linex.project_webhooks ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_webhooks FORCE ROW LEVEL SECURITY;
CREATE POLICY project_webhooks_configuration ON linex.project_webhooks TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhooks.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhooks.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_webhooks FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_webhooks TO linex_runtime;

ALTER TABLE linex.project_webhook_routes ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_webhook_routes FORCE ROW LEVEL SECURITY;
CREATE POLICY project_webhook_routes_configuration ON linex.project_webhook_routes FOR INSERT TO linex_runtime WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhook_routes.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_webhook_routes FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_webhook_routes TO linex_runtime;

ALTER TABLE linex.project_webhook_versions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_webhook_versions FORCE ROW LEVEL SECURITY;
CREATE POLICY project_webhook_versions_configuration ON linex.project_webhook_versions TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhook_versions.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhook_versions.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_webhook_versions FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_webhook_versions TO linex_runtime;

ALTER TABLE linex.project_setup_operations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_operations FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_operations_configuration ON linex.project_setup_operations TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_operations.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_operations.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_setup_operations FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_operations TO linex_runtime;

ALTER TABLE linex.project_setup_idempotency ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_idempotency FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_idempotency_configuration ON linex.project_setup_idempotency TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_idempotency.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_idempotency.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_setup_idempotency FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_idempotency TO linex_runtime;

ALTER TABLE linex.project_setup_label_intents ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_label_intents FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_label_intents_configuration ON linex.project_setup_label_intents TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_label_intents.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_label_intents.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_setup_label_intents FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_label_intents TO linex_runtime;

ALTER TABLE linex.project_setup_label_results ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_label_results FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_label_results_configuration ON linex.project_setup_label_results TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_label_results.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_label_results.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_setup_label_results FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_label_results TO linex_runtime;

ALTER TABLE linex.project_setup_observations ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_observations FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_observations_configuration ON linex.project_setup_observations TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_observations.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_setup_observations.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_setup_observations FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_observations TO linex_runtime;

ALTER TABLE linex.project_webhook_receipts ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_webhook_receipts FORCE ROW LEVEL SECURITY;
CREATE POLICY project_webhook_receipts_configuration ON linex.project_webhook_receipts FOR SELECT TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_webhook_receipts.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_webhook_receipts FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_webhook_receipts TO linex_runtime;

GRANT UPDATE(current_version_id,secret_number,updated_at) ON linex.project_webhooks TO linex_runtime;
GRANT UPDATE(state,fence,provider_generation,attempts,lease_until,retry_at,error_code,finished_at) ON linex.project_setup_operations TO linex_runtime;
GRANT UPDATE(disposition) ON linex.project_setup_label_intents TO linex_runtime;
GRANT DELETE ON linex.project_setup_idempotency TO linex_runtime;
CREATE POLICY project_setup_idempotency_expired ON linex.project_setup_idempotency AS RESTRICTIVE FOR DELETE TO linex_runtime USING (expires_at<=clock_timestamp());
CREATE POLICY project_webhook_routes_lookup ON linex.project_webhook_routes FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_route','plane_setup_callback','plane_setup_verified') AND encode(locator_hash,'hex')=current_setting('linex.plane_callback_hash',true) AND octet_length(current_setting('linex.plane_callback_hash',true))=64 AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL);
CREATE POLICY organizations_plane_setup_read ON linex.organizations FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND lifecycle_state='active' AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=id AND r.project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true))));
CREATE POLICY organizations_plane_setup_lock ON linex.organizations FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND lifecycle_state='active' AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=id AND r.project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)))) WITH CHECK (false);
CREATE POLICY projects_plane_setup_read ON linex.projects FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND ordinary_access AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=organization_id AND r.project_id=id));
CREATE POLICY projects_plane_setup_lock ON linex.projects FOR UPDATE TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND ordinary_access AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=organization_id AND r.project_id=id)) WITH CHECK (false);
CREATE POLICY project_webhooks_plane_setup_read ON linex.project_webhooks FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=project_webhooks.organization_id AND r.project_id=project_webhooks.project_id));
CREATE POLICY project_webhook_versions_plane_setup_read ON linex.project_webhook_versions FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=project_webhook_versions.organization_id AND r.project_id=project_webhook_versions.project_id));
CREATE POLICY project_provider_mappings_plane_setup_read ON linex.project_provider_mappings FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=project_provider_mappings.organization_id AND r.project_id=project_provider_mappings.project_id));
CREATE POLICY project_webhook_receipts_authenticated ON linex.project_webhook_receipts FOR INSERT TO linex_runtime WITH CHECK (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND current_setting('linex.context_mode',true)='plane_setup_verified' AND project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND secret_version_id=linex.try_uuid_v7(current_setting('linex.plane_callback_secret',true)) AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=project_webhook_receipts.organization_id AND r.project_id=project_webhook_receipts.project_id) AND EXISTS (SELECT 1 FROM linex.project_webhooks h JOIN linex.projects p ON p.organization_id=h.organization_id AND p.id=h.project_id JOIN linex.project_provider_mappings m ON m.organization_id=h.organization_id AND m.project_id=h.project_id WHERE h.organization_id=project_webhook_receipts.organization_id AND h.project_id=project_webhook_receipts.project_id AND h.current_version_id=project_webhook_receipts.secret_version_id AND p.ordinary_access AND p.revision=project_webhook_receipts.project_revision AND m.plane_connection_id=project_webhook_receipts.plane_connection_id AND m.plane_project_id=project_webhook_receipts.plane_project_id));
CREATE POLICY project_webhook_receipts_callback_read ON linex.project_webhook_receipts FOR SELECT TO linex_runtime USING (current_setting('linex.context_mode',true) IN ('plane_setup_callback','plane_setup_verified') AND current_setting('linex.user_id',true)='' AND current_setting('linex.platform_admin_id',true)='' AND current_setting('linex.system_actor',true)='manager' AND linex.try_uuid_v7(current_setting('linex.correlation_id',true)) IS NOT NULL AND organization_id=linex.try_uuid_v7(current_setting('linex.organization_id',true)) AND project_id=linex.try_uuid_v7(current_setting('linex.plane_callback_project',true)) AND EXISTS (SELECT 1 FROM linex.project_webhook_routes r WHERE r.organization_id=project_webhook_receipts.organization_id AND r.project_id=project_webhook_receipts.project_id));
CREATE POLICY plane_credential_versions_project_setup ON linex.plane_credential_versions FOR SELECT TO linex_runtime USING (linex.context_is_valid() AND plane_credential_versions.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.project_setup_operations s JOIN linex.projects p ON p.id=s.project_id AND p.organization_id=s.organization_id JOIN linex.project_provider_mappings m ON m.project_id=p.id AND m.organization_id=p.organization_id JOIN linex.plane_connections c ON c.id=s.plane_connection_id AND c.organization_id=s.organization_id WHERE s.id=linex.try_uuid_v7(current_setting('linex.project_setup_operation_id',true)) AND s.project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND s.organization_id=plane_credential_versions.organization_id AND s.plane_connection_id=plane_credential_versions.connection_id AND s.actor_user_id=COALESCE(linex.context_user_id(),linex.try_uuid_v7(current_setting('linex.platform_admin_id',true))) AND s.state='running' AND s.lease_until>clock_timestamp() AND p.ordinary_access AND p.revision=s.project_revision AND c.removed_at IS NULL AND c.revision=s.plane_connection_revision AND c.current_version_id=s.plane_credential_version AND m.plane_connection_id=s.plane_connection_id AND m.github_connection_id=s.github_connection_id AND s.plane_credential_version=plane_credential_versions.id));
CREATE POLICY plane_connection_limits_project_setup ON linex.plane_connection_limits TO linex_runtime USING (linex.context_is_valid() AND plane_connection_limits.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.project_setup_operations s JOIN linex.projects p ON p.id=s.project_id AND p.organization_id=s.organization_id JOIN linex.project_provider_mappings m ON m.project_id=p.id AND m.organization_id=p.organization_id JOIN linex.plane_connections c ON c.id=s.plane_connection_id AND c.organization_id=s.organization_id WHERE s.id=linex.try_uuid_v7(current_setting('linex.project_setup_operation_id',true)) AND s.project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND s.organization_id=plane_connection_limits.organization_id AND s.plane_connection_id=plane_connection_limits.connection_id AND s.actor_user_id=COALESCE(linex.context_user_id(),linex.try_uuid_v7(current_setting('linex.platform_admin_id',true))) AND s.state='running' AND s.lease_until>clock_timestamp() AND p.ordinary_access AND p.revision=s.project_revision AND c.removed_at IS NULL AND c.revision=s.plane_connection_revision AND c.current_version_id=s.plane_credential_version AND m.plane_connection_id=s.plane_connection_id AND m.github_connection_id=s.github_connection_id)) WITH CHECK (linex.context_is_valid() AND plane_connection_limits.organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.project_setup_operations s JOIN linex.projects p ON p.id=s.project_id AND p.organization_id=s.organization_id JOIN linex.project_provider_mappings m ON m.project_id=p.id AND m.organization_id=p.organization_id JOIN linex.plane_connections c ON c.id=s.plane_connection_id AND c.organization_id=s.organization_id WHERE s.id=linex.try_uuid_v7(current_setting('linex.project_setup_operation_id',true)) AND s.project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND s.organization_id=plane_connection_limits.organization_id AND s.plane_connection_id=plane_connection_limits.connection_id AND s.actor_user_id=COALESCE(linex.context_user_id(),linex.try_uuid_v7(current_setting('linex.platform_admin_id',true))) AND s.state='running' AND s.lease_until>clock_timestamp() AND p.ordinary_access AND p.revision=s.project_revision AND c.removed_at IS NULL AND c.revision=s.plane_connection_revision AND c.current_version_id=s.plane_credential_version AND m.plane_connection_id=s.plane_connection_id AND m.github_connection_id=s.github_connection_id));
ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_project_action_consistent;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_project_action_consistent CHECK ((action IN ('project_roles.list_as_admin','project_role.add','project_role.change','project_role.remove','project_role.implicit_revoke','project.create','project.edit','project.enable','project.disable','project.delete','project.restore','project.read_as_admin','project.recovery','project.settings.replace','project.settings.read_as_admin','project.settings.history_as_admin','project.setup.start','project.setup.complete','project.setup.label_intent','project.setup.label_result','project.setup.credential_use','project.setup.labels_observed','project.webhook.replace')) = (project_id IS NOT NULL));

ALTER TABLE linex.project_setup_provider_leases ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_provider_leases FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_provider_leases_selected_resource ON linex.project_setup_provider_leases TO linex_runtime USING (linex.context_is_valid() AND organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p JOIN linex.project_provider_mappings m ON m.organization_id=p.organization_id AND m.project_id=p.id WHERE p.organization_id=project_setup_provider_leases.organization_id AND p.id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND p.ordinary_access AND m.plane_connection_id=project_setup_provider_leases.plane_connection_id AND m.plane_workspace||'/'||m.plane_project_id=project_setup_provider_leases.plane_namespace AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships membership ON membership.id=a.organization_membership_id AND membership.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND a.role='operator' AND membership.user_id=linex.context_user_id())))) WITH CHECK (linex.context_is_valid() AND organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p JOIN linex.project_provider_mappings m ON m.organization_id=p.organization_id AND m.project_id=p.id WHERE p.organization_id=project_setup_provider_leases.organization_id AND p.id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND p.ordinary_access AND m.plane_connection_id=project_setup_provider_leases.plane_connection_id AND m.plane_workspace||'/'||m.plane_project_id=project_setup_provider_leases.plane_namespace AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships membership ON membership.id=a.organization_membership_id AND membership.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND a.role='operator' AND membership.user_id=linex.context_user_id()))));
REVOKE ALL ON linex.project_setup_provider_leases FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_provider_leases TO linex_runtime;

ALTER TABLE linex.project_setup_label_coordination ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_label_coordination FORCE ROW LEVEL SECURITY;
CREATE POLICY project_setup_label_coordination_selected_resource ON linex.project_setup_label_coordination TO linex_runtime USING (linex.context_is_valid() AND organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p JOIN linex.project_provider_mappings m ON m.organization_id=p.organization_id AND m.project_id=p.id WHERE p.organization_id=project_setup_label_coordination.organization_id AND p.id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND p.ordinary_access AND m.plane_connection_id=project_setup_label_coordination.plane_connection_id AND m.plane_workspace||'/'||m.plane_project_id=project_setup_label_coordination.plane_namespace AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships membership ON membership.id=a.organization_membership_id AND membership.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND a.role='operator' AND membership.user_id=linex.context_user_id())))) WITH CHECK (linex.context_is_valid() AND organization_id=linex.context_organization_id() AND EXISTS (SELECT 1 FROM linex.projects p JOIN linex.project_provider_mappings m ON m.organization_id=p.organization_id AND m.project_id=p.id WHERE p.organization_id=project_setup_label_coordination.organization_id AND p.id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true)) AND p.ordinary_access AND m.plane_connection_id=project_setup_label_coordination.plane_connection_id AND m.plane_workspace||'/'||m.plane_project_id=project_setup_label_coordination.plane_namespace AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships membership ON membership.id=a.organization_membership_id AND membership.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND a.role='operator' AND membership.user_id=linex.context_user_id()))));
REVOKE ALL ON linex.project_setup_label_coordination FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_setup_label_coordination TO linex_runtime;
GRANT UPDATE(operation_id,generation,lease_until) ON linex.project_setup_provider_leases TO linex_runtime;
GRANT UPDATE(effect_id,disposition,observed_id,observed_at) ON linex.project_setup_label_coordination TO linex_runtime;

-- Project setup reuses the installation budget without connection-management authority.
CREATE POLICY github_installation_budgets_project_setup ON linex.github_installation_budgets TO linex_runtime USING (
linex.context_is_valid() AND EXISTS (
 SELECT 1 FROM linex.project_setup_operations s
 JOIN linex.projects p ON p.organization_id=s.organization_id AND p.id=s.project_id
 JOIN linex.github_connections c ON c.organization_id=s.organization_id AND c.id=s.github_connection_id
 WHERE s.id=linex.try_uuid_v7(current_setting('linex.project_setup_operation_id',true))
 AND s.organization_id=linex.context_organization_id()
 AND s.project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true))
 AND s.actor_user_id=COALESCE(linex.context_user_id(),linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
 AND s.state='running' AND s.lease_until>clock_timestamp()
 AND p.ordinary_access AND p.revision=s.project_revision
 AND c.state='active' AND c.revision=s.github_connection_revision
 AND c.app_id=github_installation_budgets.app_id AND c.installation_id=github_installation_budgets.installation_id
)) WITH CHECK (
linex.context_is_valid() AND EXISTS (
 SELECT 1 FROM linex.project_setup_operations s
 JOIN linex.projects p ON p.organization_id=s.organization_id AND p.id=s.project_id
 JOIN linex.github_connections c ON c.organization_id=s.organization_id AND c.id=s.github_connection_id
 WHERE s.id=linex.try_uuid_v7(current_setting('linex.project_setup_operation_id',true))
 AND s.organization_id=linex.context_organization_id()
 AND s.project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true))
 AND s.actor_user_id=COALESCE(linex.context_user_id(),linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
 AND s.state='running' AND s.lease_until>clock_timestamp()
 AND p.ordinary_access AND p.revision=s.project_revision
 AND c.state='active' AND c.revision=s.github_connection_revision
 AND c.app_id=github_installation_budgets.app_id AND c.installation_id=github_installation_budgets.installation_id
));
