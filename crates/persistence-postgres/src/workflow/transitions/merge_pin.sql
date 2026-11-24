SELECT r.effective->>'target_branch',r.effective->>'merge_method'
FROM linex.tasks t JOIN linex.project_settings_revisions r
  ON (r.organization_id,r.project_id,r.id,r.number) =
     (t.organization_id,t.project_id,t.settings_revision_id,t.settings_number)
WHERE t.organization_id=$1 AND t.project_id=$2 AND t.id=$3
