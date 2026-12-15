import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import * as sdk from './generated/sdk.gen';
import type {
  CreateSecretGrantRequest,
  OrganizationSecretResponse,
  ProjectSecretGrantResponse,
  RegistryCredentialTestRequest,
  RegistryCredentialTestResponse,
  SecretPageOrganizationSecretResponse,
  SecretPageProjectSecretGrantResponse,
  SecretPageSecretVersionResponse,
  SecretValueInputWritable,
} from './generated/types.gen';
import { newIdempotencyKey, type UiApiResult } from './organizations';
import type { ProjectAccess } from './projects';

type Result<T> = { data?: T; error?: unknown; response?: Response };
type Scope = { organizationId: string; access: ProjectAccess };

function safe<T>(result: Result<T>): UiApiResult<T> {
  const status = result.response?.status;
  return result.data !== undefined
    ? { ok: true, value: result.data, status: status ?? 200 }
    : { ok: false, failure: safeApiFailure(result.error), status };
}

async function read<T>(request: Promise<Result<T>>): Promise<UiApiResult<T>> {
  try {
    return safe(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}

function options(scope: Scope) {
  return {
    client: managerClient,
    path: { organization_id: scope.organizationId },
    cache: 'no-store' as const,
    headers: scope.access.administrative ? { 'X-Linex-Admin-Reason': scope.access.reason } : {},
  };
}

function pagination(cursor?: string) {
  return cursor ? { cursor } : {};
}

export function loadSecrets(scope: Scope, cursor?: string) {
  const request = { ...options(scope), query: pagination(cursor) };
  return read<SecretPageOrganizationSecretResponse>(
    scope.access.administrative
      ? sdk.adminListOrganizationSecrets({
          ...request,
          headers: { 'X-Linex-Admin-Reason': scope.access.reason },
        })
      : sdk.listOrganizationSecrets(request),
  );
}

export function loadSecretVersions(scope: Scope, secret: string, cursor?: string) {
  const base = options(scope);
  const request = {
    ...base,
    path: { ...base.path, secret_id: secret },
    query: pagination(cursor),
  };
  return read<SecretPageSecretVersionResponse>(
    scope.access.administrative
      ? sdk.adminListOrganizationSecretVersions({
          ...request,
          headers: { 'X-Linex-Admin-Reason': scope.access.reason },
        })
      : sdk.listOrganizationSecretVersions(request),
  );
}

export function loadSecretGrants(scope: Scope, projectId: string, cursor?: string) {
  const base = options(scope);
  const request = {
    ...base,
    path: { ...base.path, project_id: projectId },
    query: pagination(cursor),
  };
  return read<SecretPageProjectSecretGrantResponse>(
    scope.access.administrative
      ? sdk.adminListProjectSecretGrants({
          ...request,
          headers: { 'X-Linex-Admin-Reason': scope.access.reason },
        })
      : sdk.listProjectSecretGrants(request),
  );
}

async function mutate<T>(
  current: () => boolean,
  send: (csrf: string) => Promise<Result<T>>,
  empty?: () => T,
): Promise<UiApiResult<T>> {
  const response = await runAuthenticatedMutation<Result<T>>((csrf) =>
    current() ? send(csrf) : Promise.resolve({}),
  );
  if (response.kind === 'response') {
    if (empty && response.result.response?.status === 204)
      return { ok: true, value: empty(), status: 204 };
    return safe(response.result);
  }
  return {
    ok: false,
    failure: response.failure,
    status: response.kind === 'already_inactive' ? 401 : undefined,
  };
}

type SecretWrite =
  | { kind: 'create'; displayName: string; value: SecretValueInputWritable }
  | { kind: 'replace'; secret: OrganizationSecretResponse; value: SecretValueInputWritable }
  | { kind: 'remove'; secret: OrganizationSecretResponse }
  | { kind: 'revoke'; secret: OrganizationSecretResponse; version: string };

export function writeSecret(scope: Scope, action: SecretWrite, current: () => boolean) {
  const base = options(scope);
  const key = newIdempotencyKey();
  return mutate<OrganizationSecretResponse>(current, (csrf) => {
    const headers = { ...base.headers, 'X-CSRF-Token': csrf };
    if (action.kind === 'create') {
      const body = { display_name: action.displayName, value: action.value };
      const request = { ...base, body, headers: { ...headers, 'Idempotency-Key': key } };
      return scope.access.administrative
        ? sdk.adminCreateOrganizationSecret({
            ...request,
            headers: { ...request.headers, 'X-Linex-Admin-Reason': scope.access.reason },
          })
        : sdk.createOrganizationSecret(request);
    }
    const request = {
      ...base,
      path: { ...base.path, secret_id: action.secret.id },
      headers: { ...headers, 'If-Match': `"rev-${action.secret.revision}"` },
    };
    const adminRequest = scope.access.administrative
      ? {
          ...request,
          headers: { ...request.headers, 'X-Linex-Admin-Reason': scope.access.reason },
        }
      : undefined;
    if (action.kind === 'replace') {
      return adminRequest
        ? sdk.adminReplaceOrganizationSecretValue({ ...adminRequest, body: action.value })
        : sdk.replaceOrganizationSecretValue({ ...request, body: action.value });
    }
    if (action.kind === 'remove') {
      return adminRequest
        ? sdk.adminRemoveOrganizationSecret(adminRequest)
        : sdk.removeOrganizationSecret(request);
    }
    const path = { ...request.path, version_id: action.version };
    return adminRequest
      ? sdk.adminRevokeOrganizationSecretVersion({ ...adminRequest, path })
      : sdk.revokeOrganizationSecretVersion({ ...request, path });
  });
}

export function testRegistryCredential(
  scope: Scope,
  secret: OrganizationSecretResponse,
  version: string,
  body: RegistryCredentialTestRequest,
  current: () => boolean,
) {
  const base = options(scope);
  return mutate<RegistryCredentialTestResponse>(current, (csrf) => {
    const request = {
      ...base,
      path: { ...base.path, secret_id: secret.id, version_id: version },
      body,
      headers: { ...base.headers, 'X-CSRF-Token': csrf, 'If-Match': `"rev-${secret.revision}"` },
    };
    return scope.access.administrative
      ? sdk.adminTestRegistryCredential({
          ...request,
          headers: { ...request.headers, 'X-Linex-Admin-Reason': scope.access.reason },
        })
      : sdk.testRegistryCredential(request);
  });
}

export function approveProjectSecret(
  scope: Scope,
  projectId: string,
  body: CreateSecretGrantRequest,
  current: () => boolean,
) {
  const base = options(scope);
  const key = newIdempotencyKey();
  return mutate<ProjectSecretGrantResponse>(current, (csrf) => {
    const request = {
      ...base,
      path: { ...base.path, project_id: projectId },
      body,
      headers: { ...base.headers, 'X-CSRF-Token': csrf, 'Idempotency-Key': key },
    };
    return scope.access.administrative
      ? sdk.adminCreateProjectSecretGrant({
          ...request,
          headers: { ...request.headers, 'X-Linex-Admin-Reason': scope.access.reason },
        })
      : sdk.createProjectSecretGrant(request);
  });
}

export function revokeProjectSecret(
  scope: Scope,
  projectId: string,
  grantId: string,
  revision: number,
  current: () => boolean,
) {
  const base = options(scope);
  return mutate<unknown>(
    current,
    (csrf) => {
      const request = {
        ...base,
        path: { ...base.path, project_id: projectId, grant_id: grantId },
        headers: { ...base.headers, 'X-CSRF-Token': csrf, 'If-Match': `"rev-${revision}"` },
      };
      return scope.access.administrative
        ? sdk.adminRevokeProjectSecretGrant({
            ...request,
            headers: { ...request.headers, 'X-Linex-Admin-Reason': scope.access.reason },
          })
        : sdk.revokeProjectSecretGrant(request);
    },
    () => null,
  );
}
