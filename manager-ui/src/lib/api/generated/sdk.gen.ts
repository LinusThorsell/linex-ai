// Generated from openapi/manager-v1.json. Do not edit.

import type { Client, ClientMeta, Options as Options2, RequestResult, TDataShape } from './client';
import { client } from './client.gen';
import type {
  CallbackData,
  ConsumeCompletionData,
  ConsumeCompletionErrors,
  ConsumeCompletionResponses,
  CreateAuthorizationData,
  CreateAuthorizationErrors,
  CreateAuthorizationResponses,
  CsrfTokenData,
  CsrfTokenErrors,
  CsrfTokenResponses,
  GetLivenessData,
  GetLivenessResponses,
  GetReadinessData,
  GetReadinessErrors,
  GetReadinessResponses,
  LogoutData,
  LogoutErrors,
  LogoutResponses,
  MeData,
  MeErrors,
  MeResponses,
} from './types.gen';

export type Options<
  TData extends TDataShape = TDataShape,
  ThrowOnError extends boolean = boolean,
  TResponse = unknown,
> = Options2<TData, ThrowOnError, TResponse> & {
  /**
   * You can provide a client instance returned by `createClient()` instead of
   * individual options. This might be also useful if you want to implement a
   * custom client.
   */
  client?: Client;
  /**
   * You can pass arbitrary values through the `meta` object. This can be
   * used to access values that aren't defined as part of the SDK function.
   */
  meta?: keyof ClientMeta extends never ? Record<string, unknown> : ClientMeta;
};

/**
 * Return the current session's synchronizer token for in-memory browser use.
 */
export const csrfToken = <ThrowOnError extends boolean = false>(
  options?: Options<CsrfTokenData, ThrowOnError>,
): RequestResult<CsrfTokenResponses, CsrfTokenErrors, ThrowOnError> =>
  (options?.client ?? client).get<CsrfTokenResponses, CsrfTokenErrors, ThrowOnError>({
    url: '/api/v1/auth/csrf-token',
    ...options,
  });

/**
 * Create a short-lived browser-bound GitHub OAuth authorization.
 *
 * # Errors
 *
 * Returns a value-free [`ApiError`] when origin validation, rate limiting,
 * randomness, persistence, or provider URL construction fails.
 */
export const createAuthorization = <ThrowOnError extends boolean = false>(
  options: Options<CreateAuthorizationData, ThrowOnError>,
): RequestResult<CreateAuthorizationResponses, CreateAuthorizationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    CreateAuthorizationResponses,
    CreateAuthorizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/auth/github/authorizations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Consume a GitHub callback once and redirect to a fixed clean UI URL.
 */
export const callback = <ThrowOnError extends boolean = false>(
  options?: Options<CallbackData, ThrowOnError>,
): RequestResult<unknown, unknown, ThrowOnError> =>
  (options?.client ?? client).get<unknown, unknown, ThrowOnError>({
    url: '/api/v1/auth/github/callback',
    ...options,
  });

/**
 * Consume the safe result shuttle; it cannot authenticate this operation.
 */
export const consumeCompletion = <ThrowOnError extends boolean = false>(
  options?: Options<ConsumeCompletionData, ThrowOnError>,
): RequestResult<ConsumeCompletionResponses, ConsumeCompletionErrors, ThrowOnError> =>
  (options?.client ?? client).post<
    ConsumeCompletionResponses,
    ConsumeCompletionErrors,
    ThrowOnError
  >({ url: '/api/v1/auth/github/completion', ...options });

/**
 * Revoke the current session before clearing its browser cookie.
 */
export const logout = <ThrowOnError extends boolean = false>(
  options: Options<LogoutData, ThrowOnError>,
): RequestResult<LogoutResponses, LogoutErrors, ThrowOnError> =>
  (options.client ?? client).post<LogoutResponses, LogoutErrors, ThrowOnError>({
    url: '/api/v1/auth/logout',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Return the authenticated no-organization-access projection.
 *
 * # Errors
 *
 * Returns a safe [`ApiError`] when the session is missing/invalid or the
 * identity projection cannot be loaded.
 */
export const me = <ThrowOnError extends boolean = false>(
  options?: Options<MeData, ThrowOnError>,
): RequestResult<MeResponses, MeErrors, ThrowOnError> =>
  (options?.client ?? client).get<MeResponses, MeErrors, ThrowOnError>({
    url: '/api/v1/me',
    ...options,
  });

export const getLiveness = <ThrowOnError extends boolean = false>(
  options?: Options<GetLivenessData, ThrowOnError>,
): RequestResult<GetLivenessResponses, unknown, ThrowOnError> =>
  (options?.client ?? client).get<GetLivenessResponses, unknown, ThrowOnError>({
    url: '/health/live',
    ...options,
  });

export const getReadiness = <ThrowOnError extends boolean = false>(
  options?: Options<GetReadinessData, ThrowOnError>,
): RequestResult<GetReadinessResponses, GetReadinessErrors, ThrowOnError> =>
  (options?.client ?? client).get<GetReadinessResponses, GetReadinessErrors, ThrowOnError>({
    url: '/health/ready',
    ...options,
  });
