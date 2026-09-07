import { csrfToken as fetchCsrfToken, logout } from './generated/sdk.gen';
import { managerClient, safeApiFailure, type SafeApiFailure } from './client';

const logoutChannelName = 'linex-auth';

let csrfTokenInMemory: string | undefined;
let csrfRequest: Promise<CsrfLoadResult> | undefined;

type CsrfLoadResult =
  | { kind: 'available'; token: string }
  | { kind: 'already_inactive'; failure: SafeApiFailure }
  | { kind: 'failure'; failure: SafeApiFailure };

export type LogoutResult =
  | { kind: 'committed' }
  | { kind: 'already_inactive'; failure: SafeApiFailure }
  | { kind: 'failure'; failure: SafeApiFailure };

type ApiOperationResult = {
  data?: unknown;
  error?: unknown;
  response?: Response;
};

export type AuthenticatedMutationResult<T extends ApiOperationResult> =
  | { kind: 'response'; result: T }
  | { kind: 'already_inactive'; failure: SafeApiFailure }
  | { kind: 'failure'; failure: SafeApiFailure };

function clearCsrfToken() {
  csrfTokenInMemory = undefined;
  csrfRequest = undefined;
}

async function requestCsrfToken(): Promise<CsrfLoadResult> {
  try {
    const result = await fetchCsrfToken({ client: managerClient });
    if (result.data) {
      csrfTokenInMemory = result.data.csrf_token;
      return { kind: 'available', token: csrfTokenInMemory };
    }
    const failure = safeApiFailure(result.error);
    return result.response?.status === 401
      ? { kind: 'already_inactive', failure }
      : { kind: 'failure', failure };
  } catch {
    return { kind: 'failure', failure: safeApiFailure(undefined) };
  }
}

async function loadCsrfToken(): Promise<CsrfLoadResult> {
  if (csrfTokenInMemory) return { kind: 'available', token: csrfTokenInMemory };
  csrfRequest ??= requestCsrfToken();
  const result = await csrfRequest;
  csrfRequest = undefined;
  return result;
}

export async function runAuthenticatedMutation<T extends ApiOperationResult>(
  operation: (csrfToken: string) => Promise<T>,
): Promise<AuthenticatedMutationResult<T>> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    const csrf = await loadCsrfToken();
    if (csrf.kind !== 'available') return csrf;
    try {
      const result = await operation(csrf.token);
      const failure = safeApiFailure(result.error);
      if (result.response?.status === 401) {
        clearCsrfToken();
        return { kind: 'already_inactive', failure };
      }
      if (
        result.response?.status === 403 &&
        failure.code === 'csrf_validation_failed' &&
        attempt === 0
      ) {
        clearCsrfToken();
        continue;
      }
      return { kind: 'response', result };
    } catch {
      return { kind: 'failure', failure: safeApiFailure(undefined) };
    }
  }
  return { kind: 'failure', failure: safeApiFailure(undefined) };
}

export async function logoutCurrentSession(): Promise<LogoutResult> {
  for (let attempt = 0; attempt < 2; attempt += 1) {
    const csrf = await loadCsrfToken();
    if (csrf.kind !== 'available') return csrf;
    try {
      const result = await logout({
        client: managerClient,
        body: {},
        headers: { 'X-CSRF-Token': csrf.token },
      });
      if (result.response?.status === 204) {
        clearCsrfToken();
        return { kind: 'committed' };
      }
      const failure = safeApiFailure(result.error);
      if (result.response?.status === 401) {
        clearCsrfToken();
        return { kind: 'already_inactive', failure };
      }
      if (
        result.response?.status === 403 &&
        failure.code === 'csrf_validation_failed' &&
        attempt === 0
      ) {
        clearCsrfToken();
        continue;
      }
      return { kind: 'failure', failure };
    } catch {
      return { kind: 'failure', failure: safeApiFailure(undefined) };
    }
  }
  return { kind: 'failure', failure: safeApiFailure(undefined) };
}

export function publishCommittedLogout() {
  if (typeof BroadcastChannel === 'undefined') return;
  const channel = new BroadcastChannel(logoutChannelName);
  channel.postMessage({ type: 'signed_out' });
  channel.close();
}

export function listenForCommittedLogout(listener: () => void): () => void {
  if (typeof BroadcastChannel === 'undefined') return () => undefined;
  const channel = new BroadcastChannel(logoutChannelName);
  channel.addEventListener('message', (event: MessageEvent<unknown>) => {
    if (
      event.data &&
      typeof event.data === 'object' &&
      'type' in event.data &&
      event.data.type === 'signed_out'
    ) {
      clearCsrfToken();
      listener();
    }
  });
  return () => channel.close();
}
