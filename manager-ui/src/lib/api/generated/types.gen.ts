// Generated from openapi/manager-v1.json. Do not edit.

export type ClientOptions = {
  baseUrl: `${string}://${string}` | (string & {});
};

/**
 * Safe inner public error payload.
 */
export type ApiErrorBody = {
  code: string;
  message: string;
  request_id: string;
};

/**
 * Stable nested public error envelope.
 */
export type ApiErrorEnvelope = {
  error: ApiErrorBody;
};

export type CreateGitHubAuthorizationRequest = {
  [key: string]: unknown;
};

export type CreateGitHubAuthorizationResponse = {
  authorization_url: string;
  expires_at: string;
};

export type CsrfTokenResponse = {
  csrf_token: string;
};

export type CurrentUserResponse = {
  display_name?: string | null;
  github_login: string;
  id: string;
  invitation_eligible: boolean;
  organization_access: OrganizationAccessDto;
  platform_administrator: boolean;
  verified_email_status: VerifiedEmailStatusDto;
};

/**
 * Exact public health response.
 */
export type HealthResponse = {
  status: HealthStatus;
};

/**
 * Public health states; dependency detail stays private.
 */
export type HealthStatus = 'alive' | 'ready' | 'not_ready';

export type LoginCompletionResponse = {
  next_path: string;
  status: LoginCompletionStatus;
};

export type LoginCompletionStatus = 'authenticated';

export type LogoutRequest = {
  [key: string]: never;
};

export type OrganizationAccessDto = 'none';

export type VerifiedEmailStatusDto = 'available' | 'missing';

export type CsrfTokenData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/auth/csrf-token';
};

export type CsrfTokenErrors = {
  /**
   * No valid session
   */
  401: ApiErrorEnvelope;
  /**
   * Safe internal failure
   */
  500: ApiErrorEnvelope;
  /**
   * Authoritative session store unavailable
   */
  503: ApiErrorEnvelope;
};

export type CsrfTokenError = CsrfTokenErrors[keyof CsrfTokenErrors];

export type CsrfTokenResponses = {
  /**
   * Session-bound CSRF token
   */
  200: CsrfTokenResponse;
};

export type CsrfTokenResponse2 = CsrfTokenResponses[keyof CsrfTokenResponses];

export type CreateAuthorizationData = {
  body: CreateGitHubAuthorizationRequest;
  path?: never;
  query?: never;
  url: '/api/v1/auth/github/authorizations';
};

export type CreateAuthorizationErrors = {
  /**
   * Invalid browser protocol
   */
  400: ApiErrorEnvelope;
  /**
   * Pre-authentication rate limit
   */
  429: ApiErrorEnvelope;
  /**
   * Safe internal failure
   */
  500: ApiErrorEnvelope;
  /**
   * Authorization persistence unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreateAuthorizationError = CreateAuthorizationErrors[keyof CreateAuthorizationErrors];

export type CreateAuthorizationResponses = {
  /**
   * OAuth authorization created
   */
  201: CreateGitHubAuthorizationResponse;
};

export type CreateAuthorizationResponse =
  CreateAuthorizationResponses[keyof CreateAuthorizationResponses];

export type CallbackData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/auth/github/callback';
};

export type ConsumeCompletionData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/auth/github/completion';
};

export type ConsumeCompletionErrors = {
  /**
   * Invalid or consumed completion
   */
  400: ApiErrorEnvelope;
  /**
   * GitHub sign-in denied or no valid authenticated session
   */
  401: ApiErrorEnvelope;
  /**
   * Granted OAuth scopes invalid
   */
  403: ApiErrorEnvelope;
  /**
   * Pre-authentication rate limit
   */
  429: ApiErrorEnvelope;
  /**
   * Safe internal failure
   */
  500: ApiErrorEnvelope;
  /**
   * Provider unavailable
   */
  502: ApiErrorEnvelope;
  /**
   * Authoritative session or OAuth store unavailable
   */
  503: ApiErrorEnvelope;
};

export type ConsumeCompletionError = ConsumeCompletionErrors[keyof ConsumeCompletionErrors];

export type ConsumeCompletionResponses = {
  /**
   * Authentication completed
   */
  200: LoginCompletionResponse;
};

export type ConsumeCompletionResponse =
  ConsumeCompletionResponses[keyof ConsumeCompletionResponses];

export type LogoutData = {
  body: LogoutRequest;
  headers: {
    /**
     * Canonical session-bound synchronizer token
     */
    'X-CSRF-Token': string;
  };
  path?: never;
  query?: never;
  url: '/api/v1/auth/logout';
};

export type LogoutErrors = {
  /**
   * Invalid JSON request
   */
  400: ApiErrorEnvelope;
  /**
   * No valid current session
   */
  401: ApiErrorEnvelope;
  /**
   * Browser request validation failed
   */
  403: ApiErrorEnvelope;
  /**
   * Safe internal failure
   */
  500: ApiErrorEnvelope;
  /**
   * Authoritative session store unavailable
   */
  503: ApiErrorEnvelope;
};

export type LogoutError = LogoutErrors[keyof LogoutErrors];

export type LogoutResponses = {
  /**
   * Current session authoritatively revoked
   */
  204: void;
};

export type LogoutResponse = LogoutResponses[keyof LogoutResponses];

export type MeData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/me';
};

export type MeErrors = {
  /**
   * No valid session
   */
  401: ApiErrorEnvelope;
  /**
   * Safe internal failure
   */
  500: ApiErrorEnvelope;
  /**
   * Authoritative session or identity store unavailable
   */
  503: ApiErrorEnvelope;
};

export type MeError = MeErrors[keyof MeErrors];

export type MeResponses = {
  /**
   * Authenticated self projection
   */
  200: CurrentUserResponse;
};

export type MeResponse = MeResponses[keyof MeResponses];

export type GetLivenessData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/health/live';
};

export type GetLivenessResponses = {
  /**
   * The Manager process and event loop are alive
   */
  200: HealthResponse;
};

export type GetLivenessResponse = GetLivenessResponses[keyof GetLivenessResponses];

export type GetReadinessData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/health/ready';
};

export type GetReadinessErrors = {
  /**
   * The Manager is not ready for traffic
   */
  503: HealthResponse;
};

export type GetReadinessError = GetReadinessErrors[keyof GetReadinessErrors];

export type GetReadinessResponses = {
  /**
   * Configuration is valid and the database is accessible
   */
  200: HealthResponse;
};

export type GetReadinessResponse = GetReadinessResponses[keyof GetReadinessResponses];
