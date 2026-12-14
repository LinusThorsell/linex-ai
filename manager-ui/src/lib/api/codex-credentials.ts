import { runAuthenticatedMutation } from './browser-session';
import { managerClient, safeApiFailure } from './client';
import type {
  CodexCredentialResponse,
  CodexDeviceAttemptResponse,
  CodexHealthResponse,
} from './generated/types.gen';
import {
  adminConnectCodexApiKey,
  adminLatestCodexDeviceAttempt,
  adminReadCodexCredential,
  adminReadCodexDeviceAttempt,
  adminRemoveCodexCredential,
  adminStartCodexDeviceAttempt,
  adminTestCodexCredential,
  connectCodexApiKey,
  latestCodexDeviceAttempt,
  readCodexCredential,
  readCodexDeviceAttempt,
  readProjectCodexHealth,
  removeCodexCredential,
  startCodexDeviceAttempt,
  testCodexCredential,
} from './generated/sdk.gen';
import { newIdempotencyKey, type UiApiResult } from './organizations';

type Result<T> = { data?: T; error?: unknown; response?: Response };
type Scope = { organizationId: string; reason?: string };

function result<T>(response: Result<T>): UiApiResult<T> {
  if (response.data !== undefined) {
    return { ok: true, value: response.data, status: response.response?.status ?? 200 };
  }
  return { ok: false, failure: safeApiFailure(response.error), status: response.response?.status };
}

async function read<T>(request: Promise<Result<T>>): Promise<UiApiResult<T>> {
  try {
    return result(await request);
  } catch {
    return { ok: false, failure: safeApiFailure(undefined) };
  }
}

function options(scope: Scope) {
  return {
    client: managerClient,
    path: { organization_id: scope.organizationId },
    cache: 'no-store' as const,
  };
}

function adminHeaders(reason: string) {
  return { 'X-Linex-Admin-Reason': reason };
}

export function loadCodex(scope: Scope) {
  const request = options(scope);
  return read<CodexCredentialResponse>(
    scope.reason === undefined
      ? readCodexCredential(request)
      : adminReadCodexCredential({ ...request, headers: adminHeaders(scope.reason) }),
  );
}

export function loadCodexAttempt(scope: Scope, id?: string) {
  const request = options(scope);
  if (!id) {
    return read<CodexDeviceAttemptResponse | null>(
      scope.reason === undefined
        ? latestCodexDeviceAttempt(request)
        : adminLatestCodexDeviceAttempt({ ...request, headers: adminHeaders(scope.reason) }),
    );
  }
  const exact = { ...request, path: { ...request.path, attempt_id: id } };
  return read<CodexDeviceAttemptResponse | null>(
    scope.reason === undefined
      ? readCodexDeviceAttempt(exact)
      : adminReadCodexDeviceAttempt({ ...exact, headers: adminHeaders(scope.reason) }),
  );
}

export function loadProjectCodex(organizationId: string, projectId: string) {
  const request = options({ organizationId });
  return read<CodexHealthResponse | null>(
    readProjectCodexHealth({ ...request, path: { ...request.path, project_id: projectId } }),
  );
}

type Action = { type: 'connect'; key: string } | { type: 'test' | 'remove' };
export async function changeCodex(
  scope: Scope,
  revision: number,
  current: () => boolean,
  action: Action,
): Promise<UiApiResult<CodexCredentialResponse>> {
  return mutate(scope, revision, current, (request, headers) => {
    const signed = { ...request, headers };
    const admin =
      scope.reason === undefined
        ? undefined
        : { ...request, headers: { ...headers, ...adminHeaders(scope.reason) } };
    switch (action.type) {
      case 'connect': {
        const body = { api_key: action.key };
        return admin
          ? adminConnectCodexApiKey({ ...admin, body })
          : connectCodexApiKey({ ...signed, body });
      }
      case 'test':
        return admin ? adminTestCodexCredential(admin) : testCodexCredential(signed);
      case 'remove':
        return admin ? adminRemoveCodexCredential(admin) : removeCodexCredential(signed);
    }
  });
}

export function beginCodexDevice(scope: Scope, revision: number, current: () => boolean) {
  const key = newIdempotencyKey();
  return mutate<CodexDeviceAttemptResponse>(scope, revision, current, (request, headers) => {
    const signed = { ...headers, 'Idempotency-Key': key };
    return scope.reason === undefined
      ? startCodexDeviceAttempt({ ...request, headers: signed })
      : adminStartCodexDeviceAttempt({
          ...request,
          headers: { ...signed, ...adminHeaders(scope.reason) },
        });
  });
}

async function mutate<T>(
  scope: Scope,
  revision: number,
  current: () => boolean,
  send: (
    request: ReturnType<typeof options>,
    headers: { 'X-CSRF-Token': string; 'If-Match': string },
  ) => Promise<Result<T>>,
): Promise<UiApiResult<T>> {
  const response = await runAuthenticatedMutation((csrf): Promise<Result<T>> =>
    current()
      ? send(options(scope), { 'X-CSRF-Token': csrf, 'If-Match': `"rev-${revision}"` })
      : Promise.resolve({}),
  );
  if (response.kind === 'response') return result(response.result);
  return {
    ok: false,
    failure: response.failure,
    status: response.kind === 'already_inactive' ? 401 : undefined,
  };
}

export const healthLabel: Record<string, string> = {
  healthy: 'Healthy',
  denied: 'Credential rejected',
  rate_limited: 'Rate limited',
  unavailable: 'Check unavailable',
  invalid_response: 'Could not verify',
};
