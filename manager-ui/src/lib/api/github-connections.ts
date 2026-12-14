import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import {
  listGitConnections,
  adminListGitConnections,
  readGitConnection,
  adminReadGitConnection,
  connectGitInstallation,
  adminConnectGitInstallation,
  startGitInstallationDiscovery,
  adminStartGitInstallationDiscovery,
  readGitInstallationDiscovery,
  adminReadGitInstallationDiscovery,
  refreshGitInstallation,
  adminRefreshGitInstallation,
  removeGitConnection,
  adminRemoveGitConnection,
  listGitRepositories,
  adminListGitRepositories,
  requestGitCheck,
  adminRequestGitCheck,
  readGitOperation,
  adminReadGitOperation,
} from './generated/sdk.gen';
import type {
  ConnectGitInstallationRequest,
  GitAuthorizationResponse,
  StartGitDiscoveryResponse,
  GitDiscoveryResponse,
  GitConnectionResponse,
  GitConnectionPageResponse,
  GitRepositoryPageResponse,
  GitOperationResponse,
} from './generated/types.gen';
import type { UiApiResult } from './organizations';

export type GitAccess = { administrative: false } | { administrative: true; reason: string };
type Fields<T> = { data?: T; error?: unknown; response?: Response };
type Current = () => boolean;
function result<T>(r: Fields<T>): UiApiResult<T> {
  if (r.data !== undefined) return { ok: true, value: r.data, status: r.response?.status ?? 200 };
  if (r.response?.status === 204) return { ok: true, value: undefined as T, status: 204 };
  return { ok: false, failure: safeApiFailure(r.error), status: r.response?.status };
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
export function loadGitConnections(org: string, access: GitAccess, cursor?: string) {
  const options = {
    client: managerClient,
    path: { organization_id: org },
    query: cursor ? { limit: 25, cursor } : { limit: 25 },
  };
  return read<GitConnectionPageResponse>(
    access.administrative
      ? adminListGitConnections({ ...options, headers: { 'X-Linex-Admin-Reason': access.reason } })
      : listGitConnections(options),
  );
}
export function loadGitConnection(org: string, connection: string, access: GitAccess) {
  const options = {
    client: managerClient,
    path: { organization_id: org, connection_id: connection },
  };
  return read<GitConnectionResponse>(
    access.administrative
      ? adminReadGitConnection({ ...options, headers: { 'X-Linex-Admin-Reason': access.reason } })
      : readGitConnection(options),
  );
}
export function loadGitRepositories(
  org: string,
  connection: string,
  access: GitAccess,
  cursor?: string,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, connection_id: connection },
    query: cursor ? { limit: 25, cursor } : { limit: 25 },
  };
  return read<GitRepositoryPageResponse>(
    access.administrative
      ? adminListGitRepositories({ ...options, headers: { 'X-Linex-Admin-Reason': access.reason } })
      : listGitRepositories(options),
  );
}
export function loadGitOperation(
  org: string,
  connection: string,
  operation: string,
  access: GitAccess,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, connection_id: connection, operation_id: operation },
  };
  return read<GitOperationResponse>(
    access.administrative
      ? adminReadGitOperation({ ...options, headers: { 'X-Linex-Admin-Reason': access.reason } })
      : readGitOperation(options),
  );
}
export function beginGitDiscovery(org: string, key: string, access: GitAccess, current: Current) {
  return mutate<StartGitDiscoveryResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org },
      body: {},
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': key },
    };
    return access.administrative
      ? adminStartGitInstallationDiscovery({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : startGitInstallationDiscovery(options);
  });
}
export function loadGitDiscovery(
  org: string,
  discoveryId: string,
  access: GitAccess,
  cursor?: string,
) {
  const options = {
    client: managerClient,
    path: { organization_id: org, discovery_id: discoveryId },
    query: cursor ? { limit: 25, cursor } : { limit: 25 },
  };
  return read<GitDiscoveryResponse>(
    access.administrative
      ? adminReadGitInstallationDiscovery({
          ...options,
          headers: { 'X-Linex-Admin-Reason': access.reason },
        })
      : readGitInstallationDiscovery(options),
  );
}
export function beginGitInstallation(
  org: string,
  body: ConnectGitInstallationRequest,
  key: string,
  access: GitAccess,
  current: Current,
) {
  return mutate<GitAuthorizationResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org },
      body,
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': key },
    };
    return access.administrative
      ? adminConnectGitInstallation({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : connectGitInstallation(options);
  });
}
export function refreshGitInstallationSelection(
  org: string,
  connection: string,
  revision: number,
  key: string,
  access: GitAccess,
  current: Current,
) {
  return mutate<GitAuthorizationResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, connection_id: connection },
      body: {},
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': key, 'If-Match': `"rev-${revision}"` },
    };
    return access.administrative
      ? adminRefreshGitInstallation({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : refreshGitInstallation(options);
  });
}
export function checkGitRepository(
  org: string,
  connection: string,
  repository: string,
  revision: number,
  key: string,
  access: GitAccess,
  current: Current,
) {
  return mutate<GitOperationResponse>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, connection_id: connection },
      body: { repository_id: repository },
      headers: { 'X-CSRF-Token': csrf, 'Idempotency-Key': key, 'If-Match': `"rev-${revision}"` },
    };
    return access.administrative
      ? adminRequestGitCheck({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : requestGitCheck(options);
  });
}
export function deleteGitConnection(
  org: string,
  connection: string,
  revision: number,
  access: GitAccess,
  current: Current,
) {
  return mutate<void>(current, (csrf) => {
    const options = {
      client: managerClient,
      path: { organization_id: org, connection_id: connection },
      headers: { 'X-CSRF-Token': csrf, 'If-Match': `"rev-${revision}"` },
    };
    return access.administrative
      ? adminRemoveGitConnection({
          ...options,
          headers: { ...options.headers, 'X-Linex-Admin-Reason': access.reason },
        })
      : removeGitConnection(options);
  });
}
export const gitHealthLabels: Record<string, string> = {
  unchecked: 'Not checked',
  ready: 'Permissions confirmed',
  permission_missing: 'Missing permissions',
  archived: 'Archived repository',
  disabled: 'Disabled repository',
  empty: 'Empty repository',
  denied: 'Access denied',
  missing: 'Repository unavailable',
  rate_limited: 'Rate limited',
  unavailable: 'Temporarily unavailable',
  invalid_response: 'Unsupported provider response',
  verification_required: 'Verification required',
  removed: 'Access removed',
  forbidden: 'Authority revoked',
};
export const gitHealthGuidance: Record<string, string> = {
  unchecked: 'Check repository access to verify the permissions needed for automation.',
  ready:
    'The last check confirmed the required permissions. Project automation requires separate setup.',
  permission_missing:
    'Grant the missing GitHub App permissions, then check access again. Workflow changes require separate project authorization.',
  archived: 'Unarchive this repository in GitHub before using it for new work.',
  disabled: 'Restore repository access in GitHub before using it for new work.',
  empty:
    'Create a default branch and an initial commit in GitHub, then refresh repository discovery.',
  denied:
    'Review the App installation and selected repository access in GitHub, then verify the installation again.',
  missing:
    'The repository is no longer accessible. Review the installation and refresh repository discovery.',
  rate_limited:
    'GitHub has paused requests. Wait until the retry time, if shown, before checking again.',
  unavailable: 'GitHub could not be reached. Retry the operation after the retry time, if shown.',
  invalid_response:
    'GitHub returned an unsupported response. Retry or contact a platform administrator.',
  verification_required:
    'Verify this installation with GitHub again before using its repositories.',
  removed:
    'This repository was removed from the installation. Select it in GitHub and verify the installation again.',
  forbidden:
    'The initiating authority changed. An authorized Owner or Administrator must start a new operation.',
};
export function validGitHubAuthorizationUrl(value: string): string | undefined {
  try {
    const url = new URL(value);
    return url.protocol === 'https:' &&
      url.hostname === 'github.com' &&
      url.port === '' &&
      url.pathname === '/login/oauth/authorize' &&
      url.username === '' &&
      url.password === '' &&
      url.hash === ''
      ? url.href
      : undefined;
  } catch {
    return undefined;
  }
}
