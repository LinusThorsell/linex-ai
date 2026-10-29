-- M3.5: immutable typed configuration payloads; Rust owns resolution and policy.
CREATE TABLE linex.project_settings_revisions (
    id uuid PRIMARY KEY CHECK (uuid_extract_version(id) IS NOT DISTINCT FROM 7::smallint),
    organization_id uuid NOT NULL,
    project_id uuid NOT NULL,
    number bigint NOT NULL CHECK (number > 0),
    project_revision bigint NOT NULL CHECK (project_revision > 0),
    grant_generation bigint NOT NULL CHECK (grant_generation > 0),
    author_user_id uuid NOT NULL REFERENCES linex.users(id),
    created_at timestamptz NOT NULL,
    requested jsonb NOT NULL CHECK (jsonb_typeof(requested)='object' AND octet_length(requested::text)<=524288),
    defaults jsonb NOT NULL CHECK (jsonb_typeof(defaults)='object' AND octet_length(defaults::text)<=65536),
    effective jsonb NOT NULL CHECK (jsonb_typeof(effective)='object' AND octet_length(effective::text)<=524288),
    mappings jsonb CHECK (jsonb_typeof(mappings)='object' AND octet_length(mappings::text)<=4096),
    UNIQUE (organization_id,project_id,number),
    UNIQUE (organization_id,project_id,id),
    UNIQUE (organization_id,project_id,project_revision),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id)
);
CREATE INDEX project_settings_revisions_author ON linex.project_settings_revisions(author_user_id);
CREATE INDEX project_settings_revisions_project ON linex.project_settings_revisions(project_id,organization_id);
CREATE TABLE linex.project_settings_heads (
    project_id uuid PRIMARY KEY,
    organization_id uuid NOT NULL,
    number bigint NOT NULL CHECK (number > 0),
    FOREIGN KEY (project_id,organization_id) REFERENCES linex.projects(id,organization_id),
    FOREIGN KEY (organization_id,project_id,number) REFERENCES linex.project_settings_revisions(organization_id,project_id,number)
);
CREATE INDEX project_settings_heads_scope ON linex.project_settings_heads(organization_id,project_id,number);
ALTER TABLE linex.audit_events DROP CONSTRAINT audit_events_project_action_consistent;
ALTER TABLE linex.audit_events ADD CONSTRAINT audit_events_project_action_consistent CHECK ((action IN ('project_roles.list_as_admin','project_role.add','project_role.change','project_role.remove','project_role.implicit_revoke','project.create','project.edit','project.enable','project.disable','project.delete','project.restore','project.read_as_admin','project.recovery','project.settings.replace','project.settings.read_as_admin','project.settings.history_as_admin')) = (project_id IS NOT NULL));

ALTER TABLE linex.project_settings_revisions ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_settings_revisions FORCE ROW LEVEL SECURITY;
CREATE POLICY project_settings_revisions_configuration ON linex.project_settings_revisions TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_settings_revisions.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_settings_revisions.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_settings_revisions FROM PUBLIC;

ALTER TABLE linex.project_settings_heads ENABLE ROW LEVEL SECURITY;
ALTER TABLE linex.project_settings_heads FORCE ROW LEVEL SECURITY;
CREATE POLICY project_settings_heads_configuration ON linex.project_settings_heads TO linex_runtime USING ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_settings_heads.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator')))) WITH CHECK ((linex.context_is_valid() AND organization_id=linex.context_organization_id() AND ((current_setting('linex.context_mode',true)='tenant' AND linex.context_user_is_active() AND EXISTS (SELECT 1 FROM linex.organizations o WHERE o.id=organization_id AND o.lifecycle_state='active')) OR (current_setting('linex.context_mode',true)='platform_organization' AND EXISTS (SELECT 1 FROM linex.users u WHERE u.id=linex.try_uuid_v7(current_setting('linex.platform_admin_id',true)) AND u.lifecycle_state='active')))) AND EXISTS (SELECT 1 FROM linex.projects p WHERE p.ordinary_access AND p.id=project_id AND p.organization_id=project_settings_heads.organization_id AND (current_setting('linex.context_mode',true)='platform_organization' OR linex.current_user_is_owner(p.organization_id) OR EXISTS (SELECT 1 FROM linex.project_role_assignments a JOIN linex.organization_memberships m ON m.id=a.organization_membership_id AND m.organization_id=a.organization_id WHERE a.project_id=p.id AND a.organization_id=p.organization_id AND m.user_id=linex.context_user_id() AND a.role='operator'))));
REVOKE ALL ON linex.project_settings_heads FROM PUBLIC;
GRANT SELECT,INSERT ON linex.project_settings_revisions TO linex_runtime;
GRANT SELECT,INSERT ON linex.project_settings_heads TO linex_runtime;
GRANT UPDATE(number) ON linex.project_settings_heads TO linex_runtime;
