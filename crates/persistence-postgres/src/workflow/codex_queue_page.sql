SELECT id, project_id FROM linex.tasks
WHERE organization_id = $1 AND lifecycle_state IN ('queued', 'revision_queued')
  AND ($2::uuid IS NULL OR id > $2)
  AND (scheduling_status = 'eligible'
       OR pause_reason IN ('credential_unhealthy', 'credential_rate_limited'))
ORDER BY id LIMIT $3
