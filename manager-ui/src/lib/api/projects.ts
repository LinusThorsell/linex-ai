import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import * as sdk from './generated/sdk.gen';
import type {
  ProjectPageResponse,
  ProjectSummaryResponse,
  ProjectConfigurationResponse,
  ProjectProviderChoicePageResponse,
  ProjectChoiceProvider,
  RecoverableProjectResponse,
  ViewerProjectResponse,
  EditProjectRequest,
} from './generated/types.gen';
import type { UiApiResult } from './organizations';
export type ProjectAccess = { administrative: false } | { administrative: true; reason: string };
type Fields<T> = { data?: T; error?: unknown; response?: Response };
type Current = () => boolean;
const adminHeaders = (access: ProjectAccess) =>
  access.administrative ? { 'X-Linex-Admin-Reason': access.reason } : {};
function withReason<T extends { headers: object }>(options: T, reason: string) {
  return { ...options, headers: { ...options.headers, 'X-Linex-Admin-Reason': reason } };
}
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
async function mutate<T>(
  current: Current,
  request: (csrf: string) => Promise<Fields<T>>,
): Promise<UiApiResult<T>> {
  const response = await runAuthenticatedMutation((csrf) =>
    current() ? request(csrf) : Promise.resolve({ error: undefined }),
  );
  if (response.kind !== 'response')
    return {
      ok: false,
      failure: response.failure,
      status: response.kind === 'already_inactive' ? 401 : undefined,
    };
  return result(response.result);
}
export function loadProjects(org: string, access: ProjectAccess, cursor?: string) {
  const options = {
    client: managerClient,
    path: { organization_id: org },
    query: { limit: 25, ...(cursor ? { cursor } : {}) },
    headers: adminHeaders(access),
  };
  return read<ProjectPageResponse>(
    access.administrative
      ? sdk.adminListProjects(withReason(options, access.reason))
      : sdk.listProjects(options),
  );
}
export function loadProject(org: string, project: string, access: ProjectAccess) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    headers: adminHeaders(access),
  };
  return read<ProjectConfigurationResponse>(
    access.administrative
      ? sdk.adminReadProjectConfiguration(withReason(options, access.reason))
      : sdk.readProjectConfiguration(options),
  );
}
export function loadProjectStatus(project: string) {
  return read<ViewerProjectResponse>(
    sdk.getProject({ client: managerClient, path: { project_id: project } }),
  );
}
export function loadProjectChoices(
  org: string,
  project: string,
  access: ProjectAccess,
  provider: ProjectChoiceProvider,
  cursor?: string,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    headers: adminHeaders(access),
    query: { provider, limit: 25, ...(cursor ? { cursor } : {}) },
  };
  return read<ProjectProviderChoicePageResponse>(
    access.administrative
      ? sdk.adminListProjectProviderChoices(withReason(options, access.reason))
      : sdk.listProjectProviderChoices(options),
  );
}
export function createOwnedProject(
  org: string,
  access: ProjectAccess,
  displayName: string,
  key: string,
  current: Current,
) {
  return mutate<ProjectSummaryResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org },
      body: { display_name: displayName },
      headers: { ...adminHeaders(access), 'Idempotency-Key': key, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminCreateProject(withReason(options, access.reason))
      : sdk.createProject(options);
  });
}
export function saveProject(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  body: EditProjectRequest,
  current: Current,
) {
  return mutate<ProjectConfigurationResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body,
      headers: { ...adminHeaders(access), 'If-Match': `"rev-${revision}"`, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminEditProjectConfiguration(withReason(options, access.reason))
      : sdk.editProjectConfiguration(options);
  });
}
export function changeProjectStatus(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  action: 'enable' | 'disable',
  current: Current,
) {
  return mutate<ProjectSummaryResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body: { action },
      headers: { ...adminHeaders(access), 'If-Match': `"rev-${revision}"`, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminChangeProjectState(withReason(options, access.reason))
      : sdk.changeProjectState(options);
  });
}
export function deleteOwnedProject(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  typedName: string,
  current: Current,
) {
  return mutate<RecoverableProjectResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      body: { typed_name: typedName },
      headers: { ...adminHeaders(access), 'If-Match': `"rev-${revision}"`, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminDeleteProject(withReason(options, access.reason))
      : sdk.deleteProject(options);
  });
}
export function loadProjectRecovery(org: string, project: string, access: ProjectAccess) {
  const options = {
    client: managerClient,
    path: { organization_id: org, project_id: project },
    headers: adminHeaders(access),
  };
  return read<RecoverableProjectResponse>(
    access.administrative
      ? sdk.adminReadProjectRecovery(withReason(options, access.reason))
      : sdk.readProjectRecovery(options),
  );
}
export function restoreOwnedProject(
  org: string,
  project: string,
  access: ProjectAccess,
  revision: number,
  current: Current,
) {
  return mutate<ProjectSummaryResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, project_id: project },
      headers: { ...adminHeaders(access), 'If-Match': `"rev-${revision}"`, 'X-CSRF-Token': csrf },
    };
    return access.administrative
      ? sdk.adminRestoreProject(withReason(options, access.reason))
      : sdk.restoreProject(options);
  });
}
