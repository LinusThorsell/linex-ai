ALTER TABLE linex.task_jobs ADD COLUMN publication_send_fence bigint;
ALTER TABLE linex.task_jobs ADD CONSTRAINT task_jobs_publication_send_fence CHECK (
    publication_send_fence IS NULL OR (
        kind = 'verify_and_publish' AND publication_send_fence > 0 AND publication_send_fence <= fence
    )
);
GRANT UPDATE (publication_send_fence) ON linex.task_jobs TO linex_runtime;

CREATE POLICY project_settings_revisions_merge_task_read ON linex.project_settings_revisions
FOR SELECT TO linex_runtime USING (
    linex.context_is_valid()
    AND organization_id = linex.context_organization_id()
    AND project_id = linex.try_uuid_v7(current_setting('linex.workflow_project', true))
    AND current_setting('linex.context_mode', true) = 'tenant'
    AND current_setting('linex.system_actor', true) = 'manager'
    AND current_setting('linex.user_id', true) = ''
    AND current_setting('linex.platform_admin_id', true) = ''
    AND EXISTS (
        SELECT 1 FROM linex.tasks t
        WHERE (t.organization_id, t.project_id, t.settings_revision_id, t.settings_number) =
              (project_settings_revisions.organization_id, project_settings_revisions.project_id,
               project_settings_revisions.id, project_settings_revisions.number)
          AND t.id = linex.try_uuid_v7(current_setting('linex.merge_settings_task', true))
          AND t.lifecycle_state IN ('merge_queued', 'merging')
    )
);
