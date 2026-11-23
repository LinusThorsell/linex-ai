import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import * as sdk from './generated/sdk.gen';
import type {
  CurrentSettingsResponse,
  SettingsHistoryResponse,
  SettingsRevisionResponse,
  ReplaceSettingsRequest,
} from './generated/types.gen';
import type { ProjectAccess } from './projects';
import type { UiApiResult } from './organizations';

type Fields<T> = { data?: T; error?: unknown; response?: Response };
const reasonHeaders = (access: ProjectAccess) =>
  access.administrative ? { 'X-Linex-Admin-Reason': access.reason } : {};
function result<T>(response: Fields<T>): UiApiResult<T> {
  return response.data !== undefined
    ? { ok: true, value: response.data, status: response.response?.status ?? 200 }
    : { ok: false, failure: safeApiFailure(response.error), status: response.response?.status };
}
async function read<T>(request: Promise<Fields<T>>): Promise<UiApiResult<T>> {
  try {
    return result(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}
export function loadProjectSettings(org: string, project: string, access: ProjectAccess) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    headers: reasonHeaders(access),
  };
  return read<CurrentSettingsResponse>(
    access.administrative
      ? sdk.adminReadProjectSettings({
          ...options,
          headers: { 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.readProjectSettings(options),
  );
}
export function loadProjectSettingsHistory(
  org: string,
  project: string,
  access: ProjectAccess,
  cursor?: string,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    query: { limit: 10, ...(cursor ? { cursor } : {}) },
    headers: reasonHeaders(access),
  };
  return read<SettingsHistoryResponse>(
    access.administrative
      ? sdk.adminProjectSettingsHistory({
          ...options,
          headers: { 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.projectSettingsHistory(options),
  );
}
export async function replaceProjectSettings(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  body: ReplaceSettingsRequest,
  current: () => boolean,
): Promise<UiApiResult<SettingsRevisionResponse> & { validationField?: string }> {
  const response = await runAuthenticatedMutation<Fields<SettingsRevisionResponse>>((csrf) => {
    if (!current()) return Promise.resolve({ error: undefined });
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body,
      headers: { ...reasonHeaders(access), 'X-CSRF-Token': csrf, 'If-Match': `"rev-${revision}"` },
    };
    return access.administrative
      ? sdk.adminReplaceProjectSettings({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.replaceProjectSettings(options);
  });
  if (response.kind !== 'response')
    return {
      ok: false,
      failure: response.failure,
      status: response.kind === 'already_inactive' ? 401 : undefined,
    };
  const outcome = result(response.result);
  const field = response.result.response?.headers.get('X-Linex-Validation-Field');
  const allowedFields = new Set([
    'trigger_label',
    'plane_automation_identity',
    'target_branch',
    'in_progress_state',
    'done_state',
    'workflow_files',
    'merge_method',
    'delete_merged_branch',
    'public_recursive_submodules',
    'machine',
    'codex_model',
    'reasoning_effort',
    'agent_instructions',
    'bootstrap',
    'app_start',
    'validation',
    'app_stop',
    'evidence_policy',
    'retention_days',
    'concurrency',
    'secrets',
  ]);
  return !outcome.ok && field && allowedFields.has(field)
    ? { ...outcome, validationField: field }
    : outcome;
}
