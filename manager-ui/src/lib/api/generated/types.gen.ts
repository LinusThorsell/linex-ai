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
