SELECT id, project_id FROM linex.tasks
WHERE organization_id = $1 AND lifecycle_state IN ('queued', 'revision_queued')
  AND ($2::uuid IS NULL OR id > $2)
ORDER BY id LIMIT $3
