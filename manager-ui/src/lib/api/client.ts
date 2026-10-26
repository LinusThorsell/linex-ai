import { env } from '$env/dynamic/public';

import { createClient } from './generated/client';
import { consumeCompletion, createAuthorization, me } from './generated/sdk.gen';

const fallbackManagerUrl = 'http://127.0.0.1:8080';
const configuredManagerUrl = env.LINEX_PUBLIC_MANAGER_URL?.replace(/\/+$/, '');

export const managerClient = createClient({
  baseUrl: configuredManagerUrl || fallbackManagerUrl,
  credentials: 'include',
});

managerClient.interceptors.request.use((request) => {
  // The generated Fetch client removes Content-Type when no body is present.
  // Restore the Manager's JSON CSRF proof after that normalization, including
  // for bodyless DELETEs. Reads and requests without a CSRF proof are unchanged.
  if (
    request.body === null &&
    request.headers.has('X-CSRF-Token') &&
    !['GET', 'HEAD', 'OPTIONS'].includes(request.method)
  ) {
    request.headers.set('Content-Type', 'application/json');
  }
  return request;
});

export type SafeApiFailure = {
  code: string;
  message: string;
  requestId?: string;
};

export function safeApiFailure(value: unknown): SafeApiFailure {
  const fallback = {
    code: 'request_failed',
    message: 'Linex could not complete the request. Please try again.',
  };
  if (!value || typeof value !== 'object' || !('error' in value)) return fallback;
  const error = value.error;
  if (!error || typeof error !== 'object') return fallback;
  const code = 'code' in error && typeof error.code === 'string' ? error.code : fallback.code;
  const requestId =
    'request_id' in error && typeof error.request_id === 'string' ? error.request_id : undefined;
  const messages: Record<string, string> = {
    authentication_required: 'Your sign-in is no longer valid. Please sign in again.',
    oauth_flow_invalid: 'This sign-in attempt is invalid or has expired. Please start again.',
    oauth_provider_denied: 'GitHub sign-in was cancelled.',
    oauth_email_verification_required:
      'Verify your primary email address on GitHub, then try signing in again.',
    oauth_provider_unavailable: 'GitHub sign-in is temporarily unavailable. Please try again.',
    oauth_scope_invalid: 'GitHub did not grant the exact permissions Linex requires.',
    rate_limited: 'There have been too many sign-in attempts. Please wait and try again.',
    csrf_validation_failed: 'The secure browser check failed. Please try again.',
    account_suspended: 'This Linex account is suspended. Contact a platform administrator.',
    organization_suspended:
      'This organization is suspended. A platform administrator can reactivate it.',
    eligible_account_not_found:
      'No eligible existing Linex account was found for that exact verified email.',
    membership_exists: 'That account is already a member of this organization.',
    final_owner_required: 'An organization must retain at least one Owner.',
    administrator_lockout_prevented:
      'That change would leave Linex without a usable configured platform administrator.',
    revision_conflict: 'This record changed since it was loaded. Refresh and try again.',
    precondition_required: 'Refresh this record before changing it.',
    idempotency_key_required: 'The safe retry key is missing. Please try again.',
    idempotency_key_reused:
      'This safe retry key was already used for a different request. Please try again.',
    invalid_transition: 'That state transition is no longer valid. Refresh and try again.',
    forbidden: 'You do not have permission to perform this action.',
    not_found: 'The requested resource is unavailable.',
    validation_failed: 'Check the submitted values and try again.',
    invalid_request: 'The request could not be processed. Refresh and try again.',
    service_unavailable: 'Linex is temporarily unavailable. Your session has not been discarded.',
  };
  return { code, message: messages[code] ?? fallback.message, requestId };
}

export function beginGitHubAuthorization() {
  return createAuthorization({ client: managerClient, body: {} });
}

export function finishGitHubAuthorization() {
  return consumeCompletion({
    client: managerClient,
    headers: { 'x-linex-auth-completion': '1' },
  });
}

export function loadCurrentUser() {
  return me({ client: managerClient });
}
