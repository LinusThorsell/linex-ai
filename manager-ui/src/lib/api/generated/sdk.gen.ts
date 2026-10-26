// Generated from openapi/manager-v1.json. Do not edit.

import type { Client, ClientMeta, Options as Options2, RequestResult, TDataShape } from './client';
import { client } from './client.gen';
import type {
  AddAdminMemberData,
  AddAdminMemberErrors,
  AddAdminMemberResponses,
  AddAdminProjectRoleData,
  AddAdminProjectRoleErrors,
  AddAdminProjectRoleResponses,
  AddMemberData,
  AddMemberErrors,
  AddMemberResponses,
  AddProjectRoleData,
  AddProjectRoleErrors,
  AddProjectRoleResponses,
  AdminConfigurationData,
  AdminConfigurationErrors,
  AdminConfigurationResponses,
  AdminCreatePlaneConnectionData,
  AdminCreatePlaneConnectionErrors,
  AdminCreatePlaneConnectionResponses,
  AdminListPlaneConnectionsData,
  AdminListPlaneConnectionsErrors,
  AdminListPlaneConnectionsResponses,
  AdminReadPlaneConnectionData,
  AdminReadPlaneConnectionErrors,
  AdminReadPlaneConnectionResponses,
  AdminReadPlaneOperationData,
  AdminReadPlaneOperationErrors,
  AdminReadPlaneOperationResponses,
  AdminRemovePlaneConnectionData,
  AdminRemovePlaneConnectionErrors,
  AdminRemovePlaneConnectionResponses,
  AdminRequestPlaneOperationData,
  AdminRequestPlaneOperationErrors,
  AdminRequestPlaneOperationResponses,
  CallbackData,
  ChangeAdminMemberData,
  ChangeAdminMemberErrors,
  ChangeAdminMemberResponses,
  ChangeAdminProjectRoleData,
  ChangeAdminProjectRoleErrors,
  ChangeAdminProjectRoleResponses,
  ChangeMemberData,
  ChangeMemberErrors,
  ChangeMemberResponses,
  ChangeProjectRoleData,
  ChangeProjectRoleErrors,
  ChangeProjectRoleResponses,
  ConsumeCompletionData,
  ConsumeCompletionErrors,
  ConsumeCompletionResponses,
  CreateAuthorizationData,
  CreateAuthorizationErrors,
  CreateAuthorizationResponses,
  CreateOrganizationData,
  CreateOrganizationErrors,
  CreateOrganizationResponses,
  CreatePlaneConnectionData,
  CreatePlaneConnectionErrors,
  CreatePlaneConnectionResponses,
  CsrfTokenData,
  CsrfTokenErrors,
  CsrfTokenResponses,
  GetAdminOrganizationData,
  GetAdminOrganizationErrors,
  GetAdminOrganizationResponses,
  GetAdminUserData,
  GetAdminUserErrors,
  GetAdminUserResponses,
  GetLivenessData,
  GetLivenessResponses,
  GetOrganizationData,
  GetOrganizationErrors,
  GetOrganizationResponses,
  GetProjectData,
  GetProjectErrors,
  GetProjectResponses,
  GetReadinessData,
  GetReadinessErrors,
  GetReadinessResponses,
  ListAdminMembersData,
  ListAdminMembersErrors,
  ListAdminMembersResponses,
  ListAdminOrganizationsData,
  ListAdminOrganizationsErrors,
  ListAdminOrganizationsResponses,
  ListAdminProjectRolesData,
  ListAdminProjectRolesErrors,
  ListAdminProjectRolesResponses,
  ListCurrentOrganizationsData,
  ListCurrentOrganizationsErrors,
  ListCurrentOrganizationsResponses,
  ListMembersData,
  ListMembersErrors,
  ListMembersResponses,
  ListPlaneConnectionsData,
  ListPlaneConnectionsErrors,
  ListPlaneConnectionsResponses,
  ListProjectRolesData,
  ListProjectRolesErrors,
  ListProjectRolesResponses,
  LogoutData,
  LogoutErrors,
  LogoutResponses,
  MeData,
  MeErrors,
  MeResponses,
  ReactivateOrganizationData,
  ReactivateOrganizationErrors,
  ReactivateOrganizationResponses,
  ReactivateUserData,
  ReactivateUserErrors,
  ReactivateUserResponses,
  ReadPlaneConnectionData,
  ReadPlaneConnectionErrors,
  ReadPlaneConnectionResponses,
  ReadPlaneOperationData,
  ReadPlaneOperationErrors,
  ReadPlaneOperationResponses,
  RemoveAdminMemberData,
  RemoveAdminMemberErrors,
  RemoveAdminMemberResponses,
  RemoveAdminProjectRoleData,
  RemoveAdminProjectRoleErrors,
  RemoveAdminProjectRoleResponses,
  RemoveMemberData,
  RemoveMemberErrors,
  RemoveMemberResponses,
  RemovePlaneConnectionData,
  RemovePlaneConnectionErrors,
  RemovePlaneConnectionResponses,
  RemoveProjectRoleData,
  RemoveProjectRoleErrors,
  RemoveProjectRoleResponses,
  RenameAdminOrganizationData,
  RenameAdminOrganizationErrors,
  RenameAdminOrganizationResponses,
  RenameOrganizationData,
  RenameOrganizationErrors,
  RenameOrganizationResponses,
  RequestPlaneOperationData,
  RequestPlaneOperationErrors,
  RequestPlaneOperationResponses,
  SuspendOrganizationData,
  SuspendOrganizationErrors,
  SuspendOrganizationResponses,
  SuspendUserData,
  SuspendUserErrors,
  SuspendUserResponses,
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
 * Return a non-secret platform allowlist drift fingerprint.
 */
export const adminConfiguration = <ThrowOnError extends boolean = false>(
  options?: Options<AdminConfigurationData, ThrowOnError>,
): RequestResult<AdminConfigurationResponses, AdminConfigurationErrors, ThrowOnError> =>
  (options?.client ?? client).get<
    AdminConfigurationResponses,
    AdminConfigurationErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/configuration', ...options });

/**
 * List all organizations through the durable-audited platform path.
 */
export const listAdminOrganizations = <ThrowOnError extends boolean = false>(
  options?: Options<ListAdminOrganizationsData, ThrowOnError>,
): RequestResult<ListAdminOrganizationsResponses, ListAdminOrganizationsErrors, ThrowOnError> =>
  (options?.client ?? client).get<
    ListAdminOrganizationsResponses,
    ListAdminOrganizationsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations', ...options });

/**
 * Atomically create an organization and its first Owner.
 */
export const createOrganization = <ThrowOnError extends boolean = false>(
  options: Options<CreateOrganizationData, ThrowOnError>,
): RequestResult<CreateOrganizationResponses, CreateOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    CreateOrganizationResponses,
    CreateOrganizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Inspect one organization through a reason-bearing audited admin path.
 */
export const getAdminOrganization = <ThrowOnError extends boolean = false>(
  options: Options<GetAdminOrganizationData, ThrowOnError>,
): RequestResult<GetAdminOrganizationResponses, GetAdminOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    GetAdminOrganizationResponses,
    GetAdminOrganizationErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}', ...options });

/**
 * Rename one organization through an audited admin path.
 */
export const renameAdminOrganization = <ThrowOnError extends boolean = false>(
  options: Options<RenameAdminOrganizationData, ThrowOnError>,
): RequestResult<RenameAdminOrganizationResponses, RenameAdminOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    RenameAdminOrganizationResponses,
    RenameAdminOrganizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminListPlaneConnections = <ThrowOnError extends boolean = false>(
  options: Options<AdminListPlaneConnectionsData, ThrowOnError>,
): RequestResult<
  AdminListPlaneConnectionsResponses,
  AdminListPlaneConnectionsErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminListPlaneConnectionsResponses,
    AdminListPlaneConnectionsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/connections/plane', ...options });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminCreatePlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<AdminCreatePlaneConnectionData, ThrowOnError>,
): RequestResult<
  AdminCreatePlaneConnectionResponses,
  AdminCreatePlaneConnectionErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminCreatePlaneConnectionResponses,
    AdminCreatePlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/plane',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminRemovePlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<AdminRemovePlaneConnectionData, ThrowOnError>,
): RequestResult<
  AdminRemovePlaneConnectionResponses,
  AdminRemovePlaneConnectionErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    AdminRemovePlaneConnectionResponses,
    AdminRemovePlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminReadPlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadPlaneConnectionData, ThrowOnError>,
): RequestResult<AdminReadPlaneConnectionResponses, AdminReadPlaneConnectionErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadPlaneConnectionResponses,
    AdminReadPlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminRequestPlaneOperation = <ThrowOnError extends boolean = false>(
  options: Options<AdminRequestPlaneOperationData, ThrowOnError>,
): RequestResult<
  AdminRequestPlaneOperationResponses,
  AdminRequestPlaneOperationErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminRequestPlaneOperationResponses,
    AdminRequestPlaneOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const adminReadPlaneOperation = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadPlaneOperationData, ThrowOnError>,
): RequestResult<AdminReadPlaneOperationResponses, AdminReadPlaneOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadPlaneOperationResponses,
    AdminReadPlaneOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}',
    ...options,
  });

/**
 * List organization members through an audited admin path.
 */
export const listAdminMembers = <ThrowOnError extends boolean = false>(
  options: Options<ListAdminMembersData, ThrowOnError>,
): RequestResult<ListAdminMembersResponses, ListAdminMembersErrors, ThrowOnError> =>
  (options.client ?? client).get<ListAdminMembersResponses, ListAdminMembersErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/members',
    ...options,
  });

/**
 * Add an existing account through an audited admin path.
 */
export const addAdminMember = <ThrowOnError extends boolean = false>(
  options: Options<AddAdminMemberData, ThrowOnError>,
): RequestResult<AddAdminMemberResponses, AddAdminMemberErrors, ThrowOnError> =>
  (options.client ?? client).post<AddAdminMemberResponses, AddAdminMemberErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/members',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Remove a membership through an audited admin path.
 */
export const removeAdminMember = <ThrowOnError extends boolean = false>(
  options: Options<RemoveAdminMemberData, ThrowOnError>,
): RequestResult<RemoveAdminMemberResponses, RemoveAdminMemberErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveAdminMemberResponses,
    RemoveAdminMemberErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/members/{membership_id}', ...options });

/**
 * Change a membership through an audited admin path.
 */
export const changeAdminMember = <ThrowOnError extends boolean = false>(
  options: Options<ChangeAdminMemberData, ThrowOnError>,
): RequestResult<ChangeAdminMemberResponses, ChangeAdminMemberErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    ChangeAdminMemberResponses,
    ChangeAdminMemberErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/members/{membership_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * List explicit assignments through a reason-bearing scoped admin route.
 */
export const listAdminProjectRoles = <ThrowOnError extends boolean = false>(
  options: Options<ListAdminProjectRolesData, ThrowOnError>,
): RequestResult<ListAdminProjectRolesResponses, ListAdminProjectRolesErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListAdminProjectRolesResponses,
    ListAdminProjectRolesErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles',
    ...options,
  });

/**
 * Add one role assignment through a reason-bearing scoped admin route.
 */
export const addAdminProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<AddAdminProjectRoleData, ThrowOnError>,
): RequestResult<AddAdminProjectRoleResponses, AddAdminProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AddAdminProjectRoleResponses,
    AddAdminProjectRoleErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Remove one assignment through a reason-bearing scoped admin route.
 */
export const removeAdminProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<RemoveAdminProjectRoleData, ThrowOnError>,
): RequestResult<RemoveAdminProjectRoleResponses, RemoveAdminProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveAdminProjectRoleResponses,
    RemoveAdminProjectRoleErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}',
    ...options,
  });

/**
 * Change one assignment through a reason-bearing scoped admin route.
 */
export const changeAdminProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<ChangeAdminProjectRoleData, ThrowOnError>,
): RequestResult<ChangeAdminProjectRoleResponses, ChangeAdminProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    ChangeAdminProjectRoleResponses,
    ChangeAdminProjectRoleErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Reactivate one organization.
 */
export const reactivateOrganization = <ThrowOnError extends boolean = false>(
  options: Options<ReactivateOrganizationData, ThrowOnError>,
): RequestResult<ReactivateOrganizationResponses, ReactivateOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    ReactivateOrganizationResponses,
    ReactivateOrganizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/reactivate',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Suspend one organization without revoking global sessions.
 */
export const suspendOrganization = <ThrowOnError extends boolean = false>(
  options: Options<SuspendOrganizationData, ThrowOnError>,
): RequestResult<SuspendOrganizationResponses, SuspendOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    SuspendOrganizationResponses,
    SuspendOrganizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/suspend',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Inspect a user by an already known internal ID through an audited admin path.
 */
export const getAdminUser = <ThrowOnError extends boolean = false>(
  options: Options<GetAdminUserData, ThrowOnError>,
): RequestResult<GetAdminUserResponses, GetAdminUserErrors, ThrowOnError> =>
  (options.client ?? client).get<GetAdminUserResponses, GetAdminUserErrors, ThrowOnError>({
    url: '/api/v1/admin/users/{user_id}',
    ...options,
  });

/**
 * Reactivate a user without reviving old sessions.
 */
export const reactivateUser = <ThrowOnError extends boolean = false>(
  options: Options<ReactivateUserData, ThrowOnError>,
): RequestResult<ReactivateUserResponses, ReactivateUserErrors, ThrowOnError> =>
  (options.client ?? client).post<ReactivateUserResponses, ReactivateUserErrors, ThrowOnError>({
    url: '/api/v1/admin/users/{user_id}/reactivate',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Suspend a user atomically with all-session revocation and audit.
 */
export const suspendUser = <ThrowOnError extends boolean = false>(
  options: Options<SuspendUserData, ThrowOnError>,
): RequestResult<SuspendUserResponses, SuspendUserErrors, ThrowOnError> =>
  (options.client ?? client).post<SuspendUserResponses, SuspendUserErrors, ThrowOnError>({
    url: '/api/v1/admin/users/{user_id}/suspend',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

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

/**
 * List organizations currently known to the authenticated user.
 */
export const listCurrentOrganizations = <ThrowOnError extends boolean = false>(
  options?: Options<ListCurrentOrganizationsData, ThrowOnError>,
): RequestResult<ListCurrentOrganizationsResponses, ListCurrentOrganizationsErrors, ThrowOnError> =>
  (options?.client ?? client).get<
    ListCurrentOrganizationsResponses,
    ListCurrentOrganizationsErrors,
    ThrowOnError
  >({ url: '/api/v1/me/organizations', ...options });

/**
 * Return one active organization to one of its members.
 */
export const getOrganization = <ThrowOnError extends boolean = false>(
  options: Options<GetOrganizationData, ThrowOnError>,
): RequestResult<GetOrganizationResponses, GetOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).get<GetOrganizationResponses, GetOrganizationErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}',
    ...options,
  });

/**
 * Rename an active organization as an Owner.
 */
export const renameOrganization = <ThrowOnError extends boolean = false>(
  options: Options<RenameOrganizationData, ThrowOnError>,
): RequestResult<RenameOrganizationResponses, RenameOrganizationErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    RenameOrganizationResponses,
    RenameOrganizationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const listPlaneConnections = <ThrowOnError extends boolean = false>(
  options: Options<ListPlaneConnectionsData, ThrowOnError>,
): RequestResult<ListPlaneConnectionsResponses, ListPlaneConnectionsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListPlaneConnectionsResponses,
    ListPlaneConnectionsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/connections/plane', ...options });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const createPlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<CreatePlaneConnectionData, ThrowOnError>,
): RequestResult<CreatePlaneConnectionResponses, CreatePlaneConnectionErrors, ThrowOnError> =>
  (options.client ?? client).post<
    CreatePlaneConnectionResponses,
    CreatePlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/plane',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const removePlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<RemovePlaneConnectionData, ThrowOnError>,
): RequestResult<RemovePlaneConnectionResponses, RemovePlaneConnectionErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemovePlaneConnectionResponses,
    RemovePlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const readPlaneConnection = <ThrowOnError extends boolean = false>(
  options: Options<ReadPlaneConnectionData, ThrowOnError>,
): RequestResult<ReadPlaneConnectionResponses, ReadPlaneConnectionErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadPlaneConnectionResponses,
    ReadPlaneConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const requestPlaneOperation = <ThrowOnError extends boolean = false>(
  options: Options<RequestPlaneOperationData, ThrowOnError>,
): RequestResult<RequestPlaneOperationResponses, RequestPlaneOperationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    RequestPlaneOperationResponses,
    RequestPlaneOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Maps authorization, protocol, validation and persistence failures to the safe API envelope.
 */
export const readPlaneOperation = <ThrowOnError extends boolean = false>(
  options: Options<ReadPlaneOperationData, ThrowOnError>,
): RequestResult<ReadPlaneOperationResponses, ReadPlaneOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadPlaneOperationResponses,
    ReadPlaneOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}',
    ...options,
  });

/**
 * List members without exposing verified-email snapshots.
 */
export const listMembers = <ThrowOnError extends boolean = false>(
  options: Options<ListMembersData, ThrowOnError>,
): RequestResult<ListMembersResponses, ListMembersErrors, ThrowOnError> =>
  (options.client ?? client).get<ListMembersResponses, ListMembersErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/members',
    ...options,
  });

/**
 * Admit one existing active account by exact current verified email.
 */
export const addMember = <ThrowOnError extends boolean = false>(
  options: Options<AddMemberData, ThrowOnError>,
): RequestResult<AddMemberResponses, AddMemberErrors, ThrowOnError> =>
  (options.client ?? client).post<AddMemberResponses, AddMemberErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/members',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Remove one membership as an Owner.
 */
export const removeMember = <ThrowOnError extends boolean = false>(
  options: Options<RemoveMemberData, ThrowOnError>,
): RequestResult<RemoveMemberResponses, RemoveMemberErrors, ThrowOnError> =>
  (options.client ?? client).delete<RemoveMemberResponses, RemoveMemberErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/members/{membership_id}',
    ...options,
  });

/**
 * Change one membership role as an Owner.
 */
export const changeMember = <ThrowOnError extends boolean = false>(
  options: Options<ChangeMemberData, ThrowOnError>,
): RequestResult<ChangeMemberResponses, ChangeMemberErrors, ThrowOnError> =>
  (options.client ?? client).patch<ChangeMemberResponses, ChangeMemberErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/members/{membership_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Read the minimal operational project projection available to a Viewer.
 */
export const getProject = <ThrowOnError extends boolean = false>(
  options: Options<GetProjectData, ThrowOnError>,
): RequestResult<GetProjectResponses, GetProjectErrors, ThrowOnError> =>
  (options.client ?? client).get<GetProjectResponses, GetProjectErrors, ThrowOnError>({
    url: '/api/v1/projects/{project_id}',
    ...options,
  });

/**
 * List explicit role assignments as the current Organization Owner.
 */
export const listProjectRoles = <ThrowOnError extends boolean = false>(
  options: Options<ListProjectRolesData, ThrowOnError>,
): RequestResult<ListProjectRolesResponses, ListProjectRolesErrors, ThrowOnError> =>
  (options.client ?? client).get<ListProjectRolesResponses, ListProjectRolesErrors, ThrowOnError>({
    url: '/api/v1/projects/{project_id}/roles',
    ...options,
  });

/**
 * Add one role assignment as the current Organization Owner.
 */
export const addProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<AddProjectRoleData, ThrowOnError>,
): RequestResult<AddProjectRoleResponses, AddProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).post<AddProjectRoleResponses, AddProjectRoleErrors, ThrowOnError>({
    url: '/api/v1/projects/{project_id}/roles',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * Remove one role assignment using a strong revision precondition.
 */
export const removeProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<RemoveProjectRoleData, ThrowOnError>,
): RequestResult<RemoveProjectRoleResponses, RemoveProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveProjectRoleResponses,
    RemoveProjectRoleErrors,
    ThrowOnError
  >({ url: '/api/v1/projects/{project_id}/roles/{assignment_id}', ...options });

/**
 * Change one role assignment using a strong revision precondition.
 */
export const changeProjectRole = <ThrowOnError extends boolean = false>(
  options: Options<ChangeProjectRoleData, ThrowOnError>,
): RequestResult<ChangeProjectRoleResponses, ChangeProjectRoleErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    ChangeProjectRoleResponses,
    ChangeProjectRoleErrors,
    ThrowOnError
  >({
    url: '/api/v1/projects/{project_id}/roles/{assignment_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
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
