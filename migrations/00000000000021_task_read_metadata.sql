-- Retain the setup operation head in the existing project scope.
ALTER TABLE linex.projects
    ADD COLUMN latest_setup_number bigint CHECK (latest_setup_number>0);

ALTER TABLE linex.projects NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_operations NO FORCE ROW LEVEL SECURITY;
UPDATE linex.projects p SET latest_setup_number=setup.number
FROM (SELECT organization_id,project_id,max(number) AS number
      FROM linex.project_setup_operations GROUP BY organization_id,project_id) setup
WHERE (p.organization_id,p.id)=(setup.organization_id,setup.project_id);
ALTER TABLE linex.project_setup_operations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY;

GRANT UPDATE (latest_setup_number) ON linex.projects TO linex_runtime;

CREATE TABLE linex.project_task_git_bindings (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    setup_number bigint NOT NULL CHECK (setup_number>0),
    github_connection_id uuid NOT NULL,
    github_repository_id bigint NOT NULL CHECK (github_repository_id>0),
    github_connection_revision bigint NOT NULL CHECK (github_connection_revision>0),
    github_repository_observation uuid,
    invalidated boolean NOT NULL,
    PRIMARY KEY (organization_id,project_id),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects (id,organization_id) ON DELETE CASCADE
);
CREATE INDEX project_task_git_bindings_repository ON linex.project_task_git_bindings
    (organization_id,github_connection_id,github_repository_id) WHERE NOT invalidated;

ALTER TABLE linex.projects NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_operations NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_provider_mappings NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_settings_revisions NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connections NO FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_repositories NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.project_task_git_bindings
    (organization_id,project_id,setup_number,github_connection_id,github_repository_id,
     github_connection_revision,github_repository_observation,invalidated)
SELECT p.organization_id,p.id,s.number,m.github_connection_id,m.github_repository_id,
       s.github_connection_revision,s.github_repository_observation,
       c.state<>'active' OR r.invalidated_at IS NOT NULL OR c.revision<>s.github_connection_revision
       OR r.latest_operation_id IS DISTINCT FROM s.github_repository_observation
FROM linex.projects p
JOIN linex.project_setup_operations s
  ON (s.organization_id,s.project_id,s.number)=(p.organization_id,p.id,p.latest_setup_number)
JOIN linex.project_settings_revisions settings
  ON (settings.organization_id,settings.project_id,settings.id)=(s.organization_id,s.project_id,s.settings_id)
JOIN linex.project_provider_mappings m
  ON (m.organization_id,m.project_id,m.github_connection_id)=(s.organization_id,s.project_id,s.github_connection_id)
  AND settings.mappings->>'github_repository_id'=m.github_repository_id::text
JOIN linex.github_connections c ON (c.organization_id,c.id)=(m.organization_id,m.github_connection_id)
JOIN linex.github_repositories r
  ON (r.organization_id,r.connection_id,r.external_id)=(m.organization_id,m.github_connection_id,m.github_repository_id);
ALTER TABLE linex.github_repositories FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.github_connections FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_settings_revisions FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_provider_mappings FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.project_setup_operations FORCE ROW LEVEL SECURITY;
ALTER TABLE linex.projects FORCE ROW LEVEL SECURITY;

ALTER TABLE linex.project_task_git_bindings ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_task_git_bindings FORCE ROW LEVEL SECURITY;
CREATE POLICY project_task_git_bindings_read ON linex.project_task_git_bindings
FOR SELECT TO linex_runtime USING (
    (linex.context_is_valid() AND organization_id=linex.context_organization_id()
     AND EXISTS (SELECT 1 FROM linex.projects p
                 WHERE (p.organization_id,p.id)=(project_task_git_bindings.organization_id,project_task_git_bindings.project_id)
                   AND p.ordinary_access)
     AND (current_setting('linex.context_mode',true)='platform_organization'
          OR linex.current_user_is_owner(organization_id)
          OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m
                     ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                     WHERE (a.organization_id,a.project_id)=(project_task_git_bindings.organization_id,project_task_git_bindings.project_id)
                       AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator'))))
    OR EXISTS (SELECT 1 FROM linex.github_repositories r
               WHERE (r.organization_id,r.connection_id,r.external_id)=(project_task_git_bindings.organization_id,
                      project_task_git_bindings.github_connection_id,project_task_git_bindings.github_repository_id))
);
CREATE POLICY project_task_git_bindings_replace ON linex.project_task_git_bindings
FOR DELETE TO linex_runtime USING (
    project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true))
    AND (current_setting('linex.context_mode',true)='platform_organization' OR
     (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()))
    AND EXISTS (SELECT 1 FROM linex.project_provider_mappings m
                WHERE (m.organization_id,m.project_id)=(project_task_git_bindings.organization_id,project_task_git_bindings.project_id))
);
CREATE POLICY project_task_git_bindings_record ON linex.project_task_git_bindings
FOR INSERT TO linex_runtime WITH CHECK (
    NOT invalidated
    AND project_id=linex.try_uuid_v7(current_setting('linex.project_configuration_id',true))
    AND (current_setting('linex.context_mode',true)='platform_organization' OR
         (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()))
    AND EXISTS (
      SELECT 1 FROM linex.projects p JOIN linex.project_provider_mappings m ON (m.organization_id,m.project_id)=(p.organization_id,p.id)
      JOIN linex.project_setup_operations s ON (s.organization_id,s.project_id,s.number)=(p.organization_id,p.id,p.latest_setup_number)
      JOIN linex.github_connections c ON (c.organization_id,c.id)=(m.organization_id,m.github_connection_id)
      JOIN linex.github_repositories r
        ON (r.organization_id,r.connection_id,r.external_id)=(m.organization_id,m.github_connection_id,m.github_repository_id)
      WHERE (p.organization_id,p.id,p.latest_setup_number)=(project_task_git_bindings.organization_id,
            project_task_git_bindings.project_id,project_task_git_bindings.setup_number)
        AND (m.github_connection_id,m.github_repository_id)=(project_task_git_bindings.github_connection_id,
            project_task_git_bindings.github_repository_id)
        AND s.github_connection_id=c.id AND s.github_connection_revision=c.revision
        AND s.github_repository_observation IS NOT DISTINCT FROM r.latest_operation_id
        AND c.state='active' AND r.invalidated_at IS NULL
        AND c.revision=project_task_git_bindings.github_connection_revision
        AND r.latest_operation_id IS NOT DISTINCT FROM project_task_git_bindings.github_repository_observation)
);
CREATE POLICY project_task_git_bindings_invalidate ON linex.project_task_git_bindings
FOR UPDATE TO linex_runtime USING (
    NOT invalidated AND EXISTS (
      SELECT 1 FROM linex.github_connections c JOIN linex.github_repositories r
        ON (r.organization_id,r.connection_id)=(c.organization_id,c.id)
      WHERE (c.organization_id,c.id,r.external_id)=(project_task_git_bindings.organization_id,
             project_task_git_bindings.github_connection_id,project_task_git_bindings.github_repository_id)
        AND (c.state<>'active' OR r.invalidated_at IS NOT NULL
             OR c.revision<>project_task_git_bindings.github_connection_revision
             OR r.latest_operation_id IS DISTINCT FROM project_task_git_bindings.github_repository_observation))
) WITH CHECK (invalidated);
REVOKE ALL ON linex.project_task_git_bindings FROM PUBLIC;
GRANT SELECT,INSERT,DELETE ON linex.project_task_git_bindings TO linex_runtime;
GRANT UPDATE (invalidated) ON linex.project_task_git_bindings TO linex_runtime;

-- M4.6 operational list metadata. Existing tasks have no authoritative observation.
ALTER TABLE linex.tasks
    ADD COLUMN work_item_title text CHECK (octet_length(work_item_title) BETWEEN 1 AND 512
        AND work_item_title !~ '[[:cntrl:]]'),
    ADD COLUMN work_item_priority smallint CHECK (work_item_priority BETWEEN 0 AND 4),
    ADD COLUMN work_item_author text CHECK (octet_length(work_item_author) BETWEEN 1 AND 256
        AND work_item_author !~ '[[:cntrl:]]'),
    ADD COLUMN work_item_metadata_at timestamptz,
    ADD COLUMN work_item_eligibility text
        CHECK (work_item_eligibility IN ('eligible','unrecognized_assignee','ineligible')),
    ADD COLUMN work_item_eligibility_revision bigint CHECK (work_item_eligibility_revision>0),
    ADD COLUMN work_item_eligibility_at timestamptz,
    ADD COLUMN work_item_eligibility_setup_at timestamptz,
    ADD COLUMN work_item_eligibility_setup_number bigint CHECK (work_item_eligibility_setup_number>0),
    ADD COLUMN work_item_priority_band smallint GENERATED ALWAYS AS
        (LEAST(COALESCE(work_item_priority,3::smallint),3::smallint)) STORED,
    ADD CONSTRAINT tasks_verified_ticket_shape CHECK (
        (work_item_eligibility IS NULL)=(work_item_eligibility_revision IS NULL) AND
        (work_item_eligibility IS NULL)=(work_item_eligibility_at IS NULL) AND
        (work_item_eligibility IS NULL)=(work_item_eligibility_setup_at IS NULL) AND
        (work_item_eligibility IS NULL)=(work_item_eligibility_setup_number IS NULL)
    );

GRANT UPDATE (work_item_title,work_item_priority,work_item_author,work_item_metadata_at,
              work_item_eligibility,work_item_eligibility_revision,work_item_eligibility_at,
              work_item_eligibility_setup_at,work_item_eligibility_setup_number)
    ON linex.tasks TO linex_runtime;

CREATE INDEX tasks_api_list ON linex.tasks
    (organization_id,work_item_priority_band,created_at,id);
CREATE INDEX tasks_api_project_list ON linex.tasks
    (organization_id,project_id,work_item_priority_band,created_at,id);

-- Operational completion health carries no provider result identity or payload.
CREATE TABLE linex.task_sync_health (
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    task_id uuid NOT NULL,
    task_revision bigint NOT NULL,
    effect_id uuid NOT NULL,
    kind text NOT NULL CHECK (kind='plane_completed'),
    disposition text NOT NULL CHECK (disposition IN (
        'pending','uncertain','succeeded','dead_letter','obsolete','deferred','discarded'
    )),
    last_code text CHECK (last_code IN (
        'transient','rate_limited','forbidden','missing_scope','invalid_scope','permanent','unsupported',
        'unsupported_version','obsolete','uncertain','exhausted','released'
    )),
    PRIMARY KEY (organization_id,effect_id),
    CONSTRAINT task_sync_health_task_revision UNIQUE (organization_id,project_id,task_id,task_revision),
    FOREIGN KEY (organization_id,effect_id,project_id,task_id,task_revision,kind)
        REFERENCES linex.task_transition_intents (organization_id,id,project_id,task_id,task_revision,kind),
    FOREIGN KEY (organization_id,effect_id) REFERENCES linex.provider_effects (organization_id,id)
);

ALTER TABLE linex.provider_effects NO FORCE ROW LEVEL SECURITY;
INSERT INTO linex.task_sync_health
    (organization_id,project_id,task_id,task_revision,effect_id,kind,disposition,last_code)
SELECT organization_id,project_id,task_id,task_revision,id,kind,disposition,last_code
FROM linex.provider_effects WHERE kind='plane_completed';
ALTER TABLE linex.provider_effects FORCE ROW LEVEL SECURITY;

ALTER TABLE linex.task_sync_health ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.task_sync_health FORCE ROW LEVEL SECURITY;

CREATE POLICY task_sync_health_read ON linex.task_sync_health
FOR SELECT TO linex_runtime USING (
    EXISTS (SELECT 1 FROM linex.tasks t
            WHERE (t.organization_id,t.project_id,t.id) =
                  (task_sync_health.organization_id,task_sync_health.project_id,task_sync_health.task_id))
    OR EXISTS (SELECT 1 FROM linex.provider_effects e
               WHERE (e.organization_id,e.id) =
                     (task_sync_health.organization_id,task_sync_health.effect_id))
);
CREATE POLICY task_sync_health_issue ON linex.task_sync_health
FOR INSERT TO linex_runtime WITH CHECK (
    effect_id=linex.try_uuid_v7(current_setting('linex.provider_effect_enqueue',true))
    AND disposition='pending' AND last_code IS NULL
    AND EXISTS (SELECT 1 FROM linex.task_transition_intents i
                WHERE (i.organization_id,i.id,i.kind) =
                      (task_sync_health.organization_id,task_sync_health.effect_id,task_sync_health.kind))
);
CREATE POLICY task_sync_health_update ON linex.task_sync_health
FOR UPDATE TO linex_runtime USING (
    effect_id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
    AND EXISTS (SELECT 1 FROM linex.provider_effects e
            WHERE (e.organization_id,e.id) =
                  (task_sync_health.organization_id,task_sync_health.effect_id))
) WITH CHECK (
    effect_id=linex.try_uuid_v7(current_setting('linex.provider_effect_id',true))
    AND EXISTS (SELECT 1 FROM linex.provider_effects e
            WHERE (e.organization_id,e.id,e.disposition) =
                  (task_sync_health.organization_id,task_sync_health.effect_id,task_sync_health.disposition)
              AND e.last_code IS NOT DISTINCT FROM task_sync_health.last_code)
);
REVOKE ALL ON linex.task_sync_health FROM PUBLIC;
GRANT SELECT,INSERT ON linex.task_sync_health TO linex_runtime;
GRANT UPDATE (disposition,last_code) ON linex.task_sync_health TO linex_runtime;

-- An authorized browser refresh is scoped to one current task and its active setup.

CREATE POLICY project_provider_mappings_browser_refresh ON linex.project_provider_mappings
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_provider_mappings.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_provider_mappings.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND ((t.project_id,t.plane_connection_id,t.plane_workspace,t.plane_project_id,t.plane_discovery_id)=(project_provider_mappings.project_id,project_provider_mappings.plane_connection_id,project_provider_mappings.plane_workspace,project_provider_mappings.plane_project_id,project_provider_mappings.plane_discovery_id))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY project_settings_revisions_browser_refresh ON linex.project_settings_revisions
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_settings_revisions.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_settings_revisions.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.project_id=project_settings_revisions.project_id
        AND project_settings_revisions.number=(SELECT h.number FROM linex.project_settings_heads h
            WHERE (h.organization_id,h.project_id)=(t.organization_id,t.project_id)))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY project_webhooks_browser_refresh ON linex.project_webhooks
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_webhooks.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_webhooks.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.project_id=project_webhooks.project_id)
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY project_webhook_receipts_browser_refresh ON linex.project_webhook_receipts
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_webhook_receipts.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_webhook_receipts.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND ((t.project_id,t.plane_connection_id,t.plane_project_id)=(project_webhook_receipts.project_id,project_webhook_receipts.plane_connection_id,project_webhook_receipts.plane_project_id)
        AND project_webhook_receipts.project_revision=p.revision)
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY project_setup_operations_browser_refresh ON linex.project_setup_operations
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_setup_operations.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_setup_operations.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND ((t.project_id,t.plane_connection_id,p.latest_setup_number,p.revision)=(project_setup_operations.project_id,project_setup_operations.plane_connection_id,project_setup_operations.number,project_setup_operations.project_revision))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY project_setup_observations_browser_refresh ON linex.project_setup_observations
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND project_setup_observations.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=project_setup_observations.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.project_id=project_setup_observations.project_id
        AND EXISTS (SELECT 1 FROM linex.project_setup_operations s
            WHERE (s.organization_id,s.project_id,s.id,s.number)=(t.organization_id,t.project_id,project_setup_observations.operation_id,p.latest_setup_number)))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY plane_connections_browser_refresh ON linex.plane_connections
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND plane_connections.organization_id=linex.context_organization_id()
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=plane_connections.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.plane_connection_id=plane_connections.id
        AND plane_connections.removed_at IS NULL)
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY sessions_browser_refresh ON linex.sessions FOR SELECT TO linex_runtime USING (
    linex.context_is_valid()
    AND current_setting('linex.context_mode',true) IN ('tenant','platform_organization')
    AND user_id=COALESCE(linex.context_user_id(),
                linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
    AND id=linex.try_uuid_v7(current_setting('linex.browser_plane_session',true))
    AND pg_catalog.encode(verifier_hash,'hex')=current_setting('linex.browser_plane_verifier',true)
    AND revoked_at IS NULL AND clock_timestamp()<LEAST(absolute_expires_at,inactivity_expires_at)
);

CREATE POLICY plane_credential_versions_browser_refresh ON linex.plane_credential_versions
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND plane_credential_versions.organization_id=linex.context_organization_id()
    AND EXISTS (SELECT 1 FROM linex.sessions session
        WHERE session.id=linex.try_uuid_v7(current_setting('linex.browser_plane_session',true))
          AND pg_catalog.encode(session.verifier_hash,'hex')=current_setting('linex.browser_plane_verifier',true)
          AND session.user_id=COALESCE(linex.context_user_id(),
                   linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
          AND session.revoked_at IS NULL
          AND clock_timestamp()<LEAST(session.absolute_expires_at,session.inactivity_expires_at))
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=plane_credential_versions.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.plane_connection_id=plane_credential_versions.connection_id
        AND plane_credential_versions.id=linex.try_uuid_v7(current_setting('linex.browser_plane_credential',true))
        AND EXISTS (SELECT 1 FROM linex.plane_connections c JOIN linex.project_setup_operations s
            ON (s.organization_id,s.plane_connection_id,s.plane_connection_revision,s.plane_credential_version)=(c.organization_id,c.id,c.revision,c.current_version_id)
            WHERE (c.organization_id,c.id,c.current_version_id)=(t.organization_id,t.plane_connection_id,plane_credential_versions.id)
              AND (s.project_id,s.number)=(t.project_id,p.latest_setup_number)
              AND s.state='succeeded' AND c.removed_at IS NULL))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY plane_connection_limits_browser_refresh_read ON linex.plane_connection_limits
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid() AND plane_connection_limits.organization_id=linex.context_organization_id()
    AND EXISTS (SELECT 1 FROM linex.sessions session
        WHERE session.id=linex.try_uuid_v7(current_setting('linex.browser_plane_session',true))
          AND pg_catalog.encode(session.verifier_hash,'hex')=current_setting('linex.browser_plane_verifier',true)
          AND session.user_id=COALESCE(linex.context_user_id(),
                   linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
          AND session.revoked_at IS NULL
          AND clock_timestamp()<LEAST(session.absolute_expires_at,session.inactivity_expires_at))
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=plane_connection_limits.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.plane_connection_id=plane_connection_limits.connection_id
        AND EXISTS (SELECT 1 FROM linex.plane_connections c
            WHERE (c.organization_id,c.id)=(t.organization_id,t.plane_connection_id) AND c.removed_at IS NULL))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);

CREATE POLICY plane_connection_limits_browser_refresh_update ON linex.plane_connection_limits
FOR UPDATE TO linex_runtime USING (
    linex.context_is_valid() AND plane_connection_limits.organization_id=linex.context_organization_id()
    AND EXISTS (SELECT 1 FROM linex.sessions session
        WHERE session.id=linex.try_uuid_v7(current_setting('linex.browser_plane_session',true))
          AND pg_catalog.encode(session.verifier_hash,'hex')=current_setting('linex.browser_plane_verifier',true)
          AND session.user_id=COALESCE(linex.context_user_id(),
                   linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)))
          AND session.revoked_at IS NULL
          AND clock_timestamp()<LEAST(session.absolute_expires_at,session.inactivity_expires_at))
    AND EXISTS (
      SELECT 1 FROM linex.tasks t JOIN linex.projects p
        ON (p.organization_id,p.id)=(t.organization_id,t.project_id)
      WHERE t.organization_id=plane_connection_limits.organization_id
        AND t.id=linex.try_uuid_v7(current_setting('linex.browser_plane_task',true))
        AND t.revision::text=current_setting('linex.browser_plane_task_revision',true)
        AND p.lifecycle_state='enabled'
        AND (t.plane_connection_id=plane_connection_limits.connection_id
        AND EXISTS (SELECT 1 FROM linex.plane_connections c
            WHERE (c.organization_id,c.id)=(t.organization_id,t.plane_connection_id) AND c.removed_at IS NULL))
        AND (current_setting('linex.context_mode',true)='platform_organization'
          OR (current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active()
            AND (linex.current_user_is_owner(t.organization_id)
              OR EXISTS (SELECT 1 FROM linex.project_role_assignments a
                JOIN linex.organization_memberships m
                  ON (m.organization_id,m.id)=(a.organization_id,a.organization_membership_id)
                WHERE (a.organization_id,a.project_id)=(t.organization_id,t.project_id)
                  AND m.user_id=linex.context_user_id() AND a.role IN ('developer','operator')))))
    )
);



ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_project_action_consistent;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_project_action_consistent CHECK ((action IN (
    'project_roles.list_as_admin','project_role.add','project_role.change','project_role.remove',
    'project_role.implicit_revoke','project.create','project.edit','project.enable','project.disable','project.delete',
    'project.restore','project.read_as_admin','project.recovery','project.settings.replace',
    'project.settings.read_as_admin','project.settings.history_as_admin','project.setup.start','project.setup.complete',
    'project.setup.label_intent','project.setup.label_result','project.setup.credential_use','project.setup.labels_observed',
    'project.webhook.replace','workflow.task_create','workflow.command_record','workflow.execution_create',
    'workflow.execution_append','workflow.correction_append','workflow.read_as_admin','outbox.retry','outbox.discard',
    'workflow.ticket_refresh'
)) = (project_id IS NOT NULL));
