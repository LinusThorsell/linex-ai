import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import * as sdk from './generated/sdk.gen';
import type {
  ProjectSetupResponse,
  ProjectSetupOperationResponse,
  WebhookSetupResponse,
} from './generated/types.gen';
import type { ProjectAccess } from './projects';
import type { UiApiResult } from './organizations';
type Fields<T> = { data?: T; error?: unknown; response?: Response };
const reasonHeaders = (access: ProjectAccess) =>
  access.administrative ? { 'X-Linex-Admin-Reason': access.reason } : {};
function result<T>(r: Fields<T>): UiApiResult<T> {
  return r.data !== undefined
    ? { ok: true, value: r.data, status: r.response?.status ?? 200 }
    : { ok: false, failure: safeApiFailure(r.error), status: r.response?.status };
}
async function read<T>(request: Promise<Fields<T>>): Promise<UiApiResult<T>> {
  try {
    return result(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}
async function mutate<T>(
  current: () => boolean,
  request: (csrf: string) => Promise<Fields<T>>,
): Promise<UiApiResult<T>> {
  const r = await runAuthenticatedMutation((csrf) =>
    current() ? request(csrf) : Promise.resolve({ error: undefined }),
  );
  if (r.kind !== 'response')
    return {
      ok: false,
      failure: r.failure,
      status: r.kind === 'already_inactive' ? 401 : undefined,
    };
  return result(r.result);
}
export function loadProjectSetup(org: string, project: string, access: ProjectAccess) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    headers: reasonHeaders(access),
  };
  return read<ProjectSetupResponse>(
    access.administrative
      ? sdk.adminReadProjectSetup({
          ...options,
          headers: { 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.readProjectSetup(options),
  );
}
export function loadSetupOperation(
  org: string,
  project: string,
  operation: string,
  access: ProjectAccess,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project, operation_id: operation },
    headers: reasonHeaders(access),
  };
  return read<ProjectSetupOperationResponse>(
    access.administrative
      ? sdk.adminReadProjectSetupOperation({
          ...options,
          headers: { 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.readProjectSetupOperation(options),
  );
}
export function startProjectSetup(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  key: string,
  current: () => boolean,
) {
  return mutate<ProjectSetupOperationResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body: {},
      headers: {
        ...reasonHeaders(access),
        'If-Match': `"rev-${revision}"`,
        'Idempotency-Key': key,
        'X-CSRF-Token': csrf,
      },
    };
    return access.administrative
      ? sdk.adminStartProjectSetup({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.startProjectSetup(options);
  });
}
export function replaceProjectWebhook(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  secret: string,
  current: () => boolean,
) {
  return mutate<WebhookSetupResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body: { secret },
      headers: { ...reasonHeaders(access), 'If-Match': `"rev-${revision}"`, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminReplaceProjectWebhook({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : sdk.replaceProjectWebhook(options);
  });
}
