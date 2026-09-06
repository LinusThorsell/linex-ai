import { env } from '$env/dynamic/public';

import { createClient } from './generated/client';
import { consumeCompletion, createAuthorization, me } from './generated/sdk.gen';

const fallbackManagerUrl = 'http://127.0.0.1:8080';
const configuredManagerUrl = env.LINEX_PUBLIC_MANAGER_URL?.replace(/\/+$/, '');

export const managerClient = createClient({
  baseUrl: configuredManagerUrl || fallbackManagerUrl,
  credentials: 'include',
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
