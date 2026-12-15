// Generated from openapi/manager-v1.json. Do not edit.

import type {
  Client,
  ClientMeta,
  Options as Options2,
  RequestResult,
  ServerSentEventsResult,
  TDataShape,
} from './client';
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
  AdminCancelTaskData,
  AdminCancelTaskErrors,
  AdminCancelTaskResponses,
  AdminChangeProjectStateData,
  AdminChangeProjectStateErrors,
  AdminChangeProjectStateResponses,
  AdminConfigurationData,
  AdminConfigurationErrors,
  AdminConfigurationResponses,
  AdminConnectCodexApiKeyData,
  AdminConnectCodexApiKeyErrors,
  AdminConnectCodexApiKeyResponses,
  AdminConnectGitInstallationData,
  AdminConnectGitInstallationErrors,
  AdminConnectGitInstallationResponses,
  AdminContinueTaskData,
  AdminContinueTaskErrors,
  AdminContinueTaskResponses,
  AdminCreateOrganizationSecretData,
  AdminCreateOrganizationSecretErrors,
  AdminCreateOrganizationSecretResponses,
  AdminCreatePlaneConnectionData,
  AdminCreatePlaneConnectionErrors,
  AdminCreatePlaneConnectionResponses,
  AdminCreateProjectData,
  AdminCreateProjectErrors,
  AdminCreateProjectResponses,
  AdminCreateProjectSecretGrantData,
  AdminCreateProjectSecretGrantErrors,
  AdminCreateProjectSecretGrantResponses,
  AdminDeleteProjectData,
  AdminDeleteProjectErrors,
  AdminDeleteProjectResponses,
  AdminEditProjectConfigurationData,
  AdminEditProjectConfigurationErrors,
  AdminEditProjectConfigurationResponses,
  AdminGetTaskOperationData,
  AdminGetTaskOperationErrors,
  AdminGetTaskOperationResponses,
  AdminLatestCodexDeviceAttemptData,
  AdminLatestCodexDeviceAttemptErrors,
  AdminLatestCodexDeviceAttemptResponses,
  AdminListGitConnectionsData,
  AdminListGitConnectionsErrors,
  AdminListGitConnectionsResponses,
  AdminListGitRepositoriesData,
  AdminListGitRepositoriesErrors,
  AdminListGitRepositoriesResponses,
  AdminListOrganizationSecretsData,
  AdminListOrganizationSecretsErrors,
  AdminListOrganizationSecretsResponses,
  AdminListOrganizationSecretVersionsData,
  AdminListOrganizationSecretVersionsErrors,
  AdminListOrganizationSecretVersionsResponses,
  AdminListPlaneConnectionsData,
  AdminListPlaneConnectionsErrors,
  AdminListPlaneConnectionsResponses,
  AdminListProjectProviderChoicesData,
  AdminListProjectProviderChoicesErrors,
  AdminListProjectProviderChoicesResponses,
  AdminListProjectsData,
  AdminListProjectSecretGrantsData,
  AdminListProjectSecretGrantsErrors,
  AdminListProjectSecretGrantsResponses,
  AdminListProjectsErrors,
  AdminListProjectsResponses,
  AdminProjectSettingsHistoryData,
  AdminProjectSettingsHistoryErrors,
  AdminProjectSettingsHistoryResponses,
  AdminReadCodexCredentialData,
  AdminReadCodexCredentialErrors,
  AdminReadCodexCredentialResponses,
  AdminReadCodexDeviceAttemptData,
  AdminReadCodexDeviceAttemptErrors,
  AdminReadCodexDeviceAttemptResponses,
  AdminReadGitConnectionData,
  AdminReadGitConnectionErrors,
  AdminReadGitConnectionResponses,
  AdminReadGitInstallationDiscoveryData,
  AdminReadGitInstallationDiscoveryErrors,
  AdminReadGitInstallationDiscoveryResponses,
  AdminReadGitOperationData,
  AdminReadGitOperationErrors,
  AdminReadGitOperationResponses,
  AdminReadPlaneConnectionData,
  AdminReadPlaneConnectionErrors,
  AdminReadPlaneConnectionResponses,
  AdminReadPlaneOperationData,
  AdminReadPlaneOperationErrors,
  AdminReadPlaneOperationResponses,
  AdminReadProjectConfigurationData,
  AdminReadProjectConfigurationErrors,
  AdminReadProjectConfigurationResponses,
  AdminReadProjectRecoveryData,
  AdminReadProjectRecoveryErrors,
  AdminReadProjectRecoveryResponses,
  AdminReadProjectSettingsData,
  AdminReadProjectSettingsErrors,
  AdminReadProjectSettingsResponses,
  AdminReadProjectSetupData,
  AdminReadProjectSetupErrors,
  AdminReadProjectSetupOperationData,
  AdminReadProjectSetupOperationErrors,
  AdminReadProjectSetupOperationResponses,
  AdminReadProjectSetupResponses,
  AdminRefreshGitInstallationData,
  AdminRefreshGitInstallationErrors,
  AdminRefreshGitInstallationResponses,
  AdminRemoveCodexCredentialData,
  AdminRemoveCodexCredentialErrors,
  AdminRemoveCodexCredentialResponses,
  AdminRemoveGitConnectionData,
  AdminRemoveGitConnectionErrors,
  AdminRemoveGitConnectionResponses,
  AdminRemoveOrganizationSecretData,
  AdminRemoveOrganizationSecretErrors,
  AdminRemoveOrganizationSecretResponses,
  AdminRemovePlaneConnectionData,
  AdminRemovePlaneConnectionErrors,
  AdminRemovePlaneConnectionResponses,
  AdminReplaceOrganizationSecretValueData,
  AdminReplaceOrganizationSecretValueErrors,
  AdminReplaceOrganizationSecretValueResponses,
  AdminReplaceProjectSettingsData,
  AdminReplaceProjectSettingsErrors,
  AdminReplaceProjectSettingsResponses,
  AdminReplaceProjectWebhookData,
  AdminReplaceProjectWebhookErrors,
  AdminReplaceProjectWebhookResponses,
  AdminRequestGitCheckData,
  AdminRequestGitCheckErrors,
  AdminRequestGitCheckResponses,
  AdminRequestPlaneOperationData,
  AdminRequestPlaneOperationErrors,
  AdminRequestPlaneOperationResponses,
  AdminRequestTaskMergeData,
  AdminRequestTaskMergeErrors,
  AdminRequestTaskMergeResponses,
  AdminRestartTaskData,
  AdminRestartTaskErrors,
  AdminRestartTaskResponses,
  AdminRestoreProjectData,
  AdminRestoreProjectErrors,
  AdminRestoreProjectResponses,
  AdminRetryTaskData,
  AdminRetryTaskErrors,
  AdminRetryTaskResponses,
  AdminRevokeOrganizationSecretVersionData,
  AdminRevokeOrganizationSecretVersionErrors,
  AdminRevokeOrganizationSecretVersionResponses,
  AdminRevokeProjectSecretGrantData,
  AdminRevokeProjectSecretGrantErrors,
  AdminRevokeProjectSecretGrantResponses,
  AdminStartCodexDeviceAttemptData,
  AdminStartCodexDeviceAttemptErrors,
  AdminStartCodexDeviceAttemptResponses,
  AdminStartGitInstallationDiscoveryData,
  AdminStartGitInstallationDiscoveryErrors,
  AdminStartGitInstallationDiscoveryResponses,
  AdminStartProjectSetupData,
  AdminStartProjectSetupErrors,
  AdminStartProjectSetupResponses,
  AdminStartTaskData,
  AdminStartTaskErrors,
  AdminStartTaskResponses,
  AdminSteerTaskData,
  AdminSteerTaskErrors,
  AdminSteerTaskResponses,
  AdminTestCodexCredentialData,
  AdminTestCodexCredentialErrors,
  AdminTestCodexCredentialResponses,
  AdminTestRegistryCredentialData,
  AdminTestRegistryCredentialErrors,
  AdminTestRegistryCredentialResponses,
  CallbackData,
  CancelTaskData,
  CancelTaskErrors,
  CancelTaskResponses,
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
  ChangeProjectStateData,
  ChangeProjectStateErrors,
  ChangeProjectStateResponses,
  ConnectCodexApiKeyData,
  ConnectCodexApiKeyErrors,
  ConnectCodexApiKeyResponses,
  ConnectGitInstallationData,
  ConnectGitInstallationErrors,
  ConnectGitInstallationResponses,
  ConsumeCompletionData,
  ConsumeCompletionErrors,
  ConsumeCompletionResponses,
  ContinueTaskData,
  ContinueTaskErrors,
  ContinueTaskResponses,
  CreateAuthorizationData,
  CreateAuthorizationErrors,
  CreateAuthorizationResponses,
  CreateOrganizationData,
  CreateOrganizationErrors,
  CreateOrganizationResponses,
  CreateOrganizationSecretData,
  CreateOrganizationSecretErrors,
  CreateOrganizationSecretResponses,
  CreatePlaneConnectionData,
  CreatePlaneConnectionErrors,
  CreatePlaneConnectionResponses,
  CreateProjectData,
  CreateProjectErrors,
  CreateProjectResponses,
  CreateProjectSecretGrantData,
  CreateProjectSecretGrantErrors,
  CreateProjectSecretGrantResponses,
  CsrfTokenData,
  CsrfTokenErrors,
  CsrfTokenResponses,
  DeleteProjectData,
  DeleteProjectErrors,
  DeleteProjectResponses,
  EditProjectConfigurationData,
  EditProjectConfigurationErrors,
  EditProjectConfigurationResponses,
  GetAdminOrganizationData,
  GetAdminOrganizationErrors,
  GetAdminOrganizationResponses,
  GetAdminTaskData,
  GetAdminTaskErrors,
  GetAdminTaskResponses,
  GetAdminUserData,
  GetAdminUserErrors,
  GetAdminUserResponses,
  GetDeveloperTaskData,
  GetDeveloperTaskErrors,
  GetDeveloperTaskResponses,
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
  GetTaskData,
  GetTaskErrors,
  GetTaskOperationData,
  GetTaskOperationErrors,
  GetTaskOperationResponses,
  GetTaskResponses,
  GithubLifecycleDeliveryData,
  GithubLifecycleDeliveryErrors,
  GithubLifecycleDeliveryResponses,
  GitInstallationCallbackData,
  LatestCodexDeviceAttemptData,
  LatestCodexDeviceAttemptErrors,
  LatestCodexDeviceAttemptResponses,
  ListAdminMembersData,
  ListAdminMembersErrors,
  ListAdminMembersResponses,
  ListAdminOrganizationsData,
  ListAdminOrganizationsErrors,
  ListAdminOrganizationsResponses,
  ListAdminProjectRolesData,
  ListAdminProjectRolesErrors,
  ListAdminProjectRolesResponses,
  ListAdminTaskEventsData,
  ListAdminTaskEventsErrors,
  ListAdminTaskEventsResponses,
  ListAdminTasksData,
  ListAdminTasksErrors,
  ListAdminTasksResponses,
  ListCurrentOrganizationsData,
  ListCurrentOrganizationsErrors,
  ListCurrentOrganizationsResponses,
  ListDeveloperTaskEventsData,
  ListDeveloperTaskEventsErrors,
  ListDeveloperTaskEventsResponses,
  ListGitConnectionsData,
  ListGitConnectionsErrors,
  ListGitConnectionsResponses,
  ListGitRepositoriesData,
  ListGitRepositoriesErrors,
  ListGitRepositoriesResponses,
  ListMembersData,
  ListMembersErrors,
  ListMembersResponses,
  ListOrganizationSecretsData,
  ListOrganizationSecretsErrors,
  ListOrganizationSecretsResponses,
  ListOrganizationSecretVersionsData,
  ListOrganizationSecretVersionsErrors,
  ListOrganizationSecretVersionsResponses,
  ListPlaneConnectionsData,
  ListPlaneConnectionsErrors,
  ListPlaneConnectionsResponses,
  ListProjectProviderChoicesData,
  ListProjectProviderChoicesErrors,
  ListProjectProviderChoicesResponses,
  ListProjectRolesData,
  ListProjectRolesErrors,
  ListProjectRolesResponses,
  ListProjectsData,
  ListProjectSecretGrantsData,
  ListProjectSecretGrantsErrors,
  ListProjectSecretGrantsResponses,
  ListProjectsErrors,
  ListProjectsResponses,
  ListTaskEventsData,
  ListTaskEventsErrors,
  ListTaskEventsResponses,
  ListTasksData,
  ListTasksErrors,
  ListTasksResponses,
  LogoutData,
  LogoutErrors,
  LogoutResponses,
  MeData,
  MeErrors,
  MeResponses,
  PlaneSetupDeliveryData,
  PlaneSetupDeliveryErrors,
  PlaneSetupDeliveryResponses,
  ProjectSettingsHistoryData,
  ProjectSettingsHistoryErrors,
  ProjectSettingsHistoryResponses,
  ReactivateOrganizationData,
  ReactivateOrganizationErrors,
  ReactivateOrganizationResponses,
  ReactivateUserData,
  ReactivateUserErrors,
  ReactivateUserResponses,
  ReadCodexCredentialData,
  ReadCodexCredentialErrors,
  ReadCodexCredentialResponses,
  ReadCodexDeviceAttemptData,
  ReadCodexDeviceAttemptErrors,
  ReadCodexDeviceAttemptResponses,
  ReadGitConnectionData,
  ReadGitConnectionErrors,
  ReadGitConnectionResponses,
  ReadGitInstallationDiscoveryData,
  ReadGitInstallationDiscoveryErrors,
  ReadGitInstallationDiscoveryResponses,
  ReadGitOperationData,
  ReadGitOperationErrors,
  ReadGitOperationResponses,
  ReadPlaneConnectionData,
  ReadPlaneConnectionErrors,
  ReadPlaneConnectionResponses,
  ReadPlaneOperationData,
  ReadPlaneOperationErrors,
  ReadPlaneOperationResponses,
  ReadProjectCodexHealthData,
  ReadProjectCodexHealthErrors,
  ReadProjectCodexHealthResponses,
  ReadProjectConfigurationData,
  ReadProjectConfigurationErrors,
  ReadProjectConfigurationResponses,
  ReadProjectRecoveryData,
  ReadProjectRecoveryErrors,
  ReadProjectRecoveryResponses,
  ReadProjectSettingsData,
  ReadProjectSettingsErrors,
  ReadProjectSettingsResponses,
  ReadProjectSetupData,
  ReadProjectSetupErrors,
  ReadProjectSetupOperationData,
  ReadProjectSetupOperationErrors,
  ReadProjectSetupOperationResponses,
  ReadProjectSetupResponses,
  RefreshGitInstallationData,
  RefreshGitInstallationErrors,
  RefreshGitInstallationResponses,
  RemoveAdminMemberData,
  RemoveAdminMemberErrors,
  RemoveAdminMemberResponses,
  RemoveAdminProjectRoleData,
  RemoveAdminProjectRoleErrors,
  RemoveAdminProjectRoleResponses,
  RemoveCodexCredentialData,
  RemoveCodexCredentialErrors,
  RemoveCodexCredentialResponses,
  RemoveGitConnectionData,
  RemoveGitConnectionErrors,
  RemoveGitConnectionResponses,
  RemoveMemberData,
  RemoveMemberErrors,
  RemoveMemberResponses,
  RemoveOrganizationSecretData,
  RemoveOrganizationSecretErrors,
  RemoveOrganizationSecretResponses,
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
  ReplaceOrganizationSecretValueData,
  ReplaceOrganizationSecretValueErrors,
  ReplaceOrganizationSecretValueResponses,
  ReplaceProjectSettingsData,
  ReplaceProjectSettingsErrors,
  ReplaceProjectSettingsResponses,
  ReplaceProjectWebhookData,
  ReplaceProjectWebhookErrors,
  ReplaceProjectWebhookResponses,
  RequestGitCheckData,
  RequestGitCheckErrors,
  RequestGitCheckResponses,
  RequestPlaneOperationData,
  RequestPlaneOperationErrors,
  RequestPlaneOperationResponses,
  RequestTaskMergeData,
  RequestTaskMergeErrors,
  RequestTaskMergeResponses,
  RestartTaskData,
  RestartTaskErrors,
  RestartTaskResponses,
  RestoreProjectData,
  RestoreProjectErrors,
  RestoreProjectResponses,
  RetryTaskData,
  RetryTaskErrors,
  RetryTaskResponses,
  RevokeOrganizationSecretVersionData,
  RevokeOrganizationSecretVersionErrors,
  RevokeOrganizationSecretVersionResponses,
  RevokeProjectSecretGrantData,
  RevokeProjectSecretGrantErrors,
  RevokeProjectSecretGrantResponses,
  StartCodexDeviceAttemptData,
  StartCodexDeviceAttemptErrors,
  StartCodexDeviceAttemptResponses,
  StartGitInstallationDiscoveryData,
  StartGitInstallationDiscoveryErrors,
  StartGitInstallationDiscoveryResponses,
  StartProjectSetupData,
  StartProjectSetupErrors,
  StartProjectSetupResponses,
  StartTaskData,
  StartTaskErrors,
  StartTaskResponses,
  SteerTaskData,
  SteerTaskErrors,
  SteerTaskResponses,
  StreamAdminTaskEventsData,
  StreamAdminTaskEventsErrors,
  StreamAdminTaskEventsResponse,
  StreamAdminTaskEventsResponses,
  StreamDeveloperTaskEventsData,
  StreamDeveloperTaskEventsErrors,
  StreamDeveloperTaskEventsResponse,
  StreamDeveloperTaskEventsResponses,
  StreamTaskEventsData,
  StreamTaskEventsErrors,
  StreamTaskEventsResponse,
  StreamTaskEventsResponses,
  SuspendOrganizationData,
  SuspendOrganizationErrors,
  SuspendOrganizationResponses,
  SuspendUserData,
  SuspendUserErrors,
  SuspendUserResponses,
  TestCodexCredentialData,
  TestCodexCredentialErrors,
  TestCodexCredentialResponses,
  TestRegistryCredentialData,
  TestRegistryCredentialErrors,
  TestRegistryCredentialResponses,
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
 * Rejects stale authority, malformed pagination and unavailable persistence.
 */
export const adminListGitConnections = <ThrowOnError extends boolean = false>(
  options: Options<AdminListGitConnectionsData, ThrowOnError>,
): RequestResult<AdminListGitConnectionsResponses, AdminListGitConnectionsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminListGitConnectionsResponses,
    AdminListGitConnectionsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/connections/github', ...options });

/**
 * # Errors
 * Creates a single-use encrypted authorization attempt under current authority.
 */
export const adminConnectGitInstallation = <ThrowOnError extends boolean = false>(
  options: Options<AdminConnectGitInstallationData, ThrowOnError>,
): RequestResult<
  AdminConnectGitInstallationResponses,
  AdminConnectGitInstallationErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminConnectGitInstallationResponses,
    AdminConnectGitInstallationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Invalid actor scope, protocol material or idempotency input fails closed.
 */
export const adminStartGitInstallationDiscovery = <ThrowOnError extends boolean = false>(
  options: Options<AdminStartGitInstallationDiscoveryData, ThrowOnError>,
): RequestResult<
  AdminStartGitInstallationDiscoveryResponses,
  AdminStartGitInstallationDiscoveryErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminStartGitInstallationDiscoveryResponses,
    AdminStartGitInstallationDiscoveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/discoveries',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * A discovery attempt and its pages belong to the initiating actor and organization.
 */
export const adminReadGitInstallationDiscovery = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadGitInstallationDiscoveryData, ThrowOnError>,
): RequestResult<
  AdminReadGitInstallationDiscoveryResponses,
  AdminReadGitInstallationDiscoveryErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminReadGitInstallationDiscoveryResponses,
    AdminReadGitInstallationDiscoveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/discoveries/{discovery_id}',
    ...options,
  });

/**
 * # Errors
 * Requires current authority and an exact connection revision.
 */
export const adminRemoveGitConnection = <ThrowOnError extends boolean = false>(
  options: Options<AdminRemoveGitConnectionData, ThrowOnError>,
): RequestResult<AdminRemoveGitConnectionResponses, AdminRemoveGitConnectionErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    AdminRemoveGitConnectionResponses,
    AdminRemoveGitConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Invalid and inaccessible identifiers retain non-enumerating behavior.
 */
export const adminReadGitConnection = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadGitConnectionData, ThrowOnError>,
): RequestResult<AdminReadGitConnectionResponses, AdminReadGitConnectionErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadGitConnectionResponses,
    AdminReadGitConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Refresh requires the current connection revision and fresh App consent.
 */
export const adminRefreshGitInstallation = <ThrowOnError extends boolean = false>(
  options: Options<AdminRefreshGitInstallationData, ThrowOnError>,
): RequestResult<
  AdminRefreshGitInstallationResponses,
  AdminRefreshGitInstallationErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminRefreshGitInstallationResponses,
    AdminRefreshGitInstallationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/authorizations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Binds request identity to all effect inputs and its administrative audit reason.
 */
export const adminRequestGitCheck = <ThrowOnError extends boolean = false>(
  options: Options<AdminRequestGitCheckData, ThrowOnError>,
): RequestResult<AdminRequestGitCheckResponses, AdminRequestGitCheckErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminRequestGitCheckResponses,
    AdminRequestGitCheckErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/checks',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Reauthorizes each poll and resumes only repository inspection operations.
 */
export const adminReadGitOperation = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadGitOperationData, ThrowOnError>,
): RequestResult<AdminReadGitOperationResponses, AdminReadGitOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadGitOperationResponses,
    AdminReadGitOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}',
    ...options,
  });

/**
 * # Errors
 * A cursor belongs to its tenant, connection, page size and selection revision.
 */
export const adminListGitRepositories = <ThrowOnError extends boolean = false>(
  options: Options<AdminListGitRepositoriesData, ThrowOnError>,
): RequestResult<AdminListGitRepositoriesResponses, AdminListGitRepositoriesErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminListGitRepositoriesResponses,
    AdminListGitRepositoriesErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/repositories',
    ...options,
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

export const adminRemoveCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<AdminRemoveCodexCredentialData, ThrowOnError>,
): RequestResult<
  AdminRemoveCodexCredentialResponses,
  AdminRemoveCodexCredentialErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    AdminRemoveCodexCredentialResponses,
    AdminRemoveCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/credentials/codex', ...options });

export const adminReadCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadCodexCredentialData, ThrowOnError>,
): RequestResult<AdminReadCodexCredentialResponses, AdminReadCodexCredentialErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadCodexCredentialResponses,
    AdminReadCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/credentials/codex', ...options });

export const adminConnectCodexApiKey = <ThrowOnError extends boolean = false>(
  options: Options<AdminConnectCodexApiKeyData, ThrowOnError>,
): RequestResult<AdminConnectCodexApiKeyResponses, AdminConnectCodexApiKeyErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    AdminConnectCodexApiKeyResponses,
    AdminConnectCodexApiKeyErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/credentials/codex',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminLatestCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<AdminLatestCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<
  AdminLatestCodexDeviceAttemptResponses,
  AdminLatestCodexDeviceAttemptErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminLatestCodexDeviceAttemptResponses,
    AdminLatestCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts',
    ...options,
  });

export const adminStartCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<AdminStartCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<
  AdminStartCodexDeviceAttemptResponses,
  AdminStartCodexDeviceAttemptErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminStartCodexDeviceAttemptResponses,
    AdminStartCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts',
    ...options,
  });

export const adminReadCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<
  AdminReadCodexDeviceAttemptResponses,
  AdminReadCodexDeviceAttemptErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminReadCodexDeviceAttemptResponses,
    AdminReadCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}',
    ...options,
  });

export const adminTestCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<AdminTestCodexCredentialData, ThrowOnError>,
): RequestResult<AdminTestCodexCredentialResponses, AdminTestCodexCredentialErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminTestCodexCredentialResponses,
    AdminTestCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/test', ...options });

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

export const adminListProjects = <ThrowOnError extends boolean = false>(
  options: Options<AdminListProjectsData, ThrowOnError>,
): RequestResult<AdminListProjectsResponses, AdminListProjectsErrors, ThrowOnError> =>
  (options.client ?? client).get<AdminListProjectsResponses, AdminListProjectsErrors, ThrowOnError>(
    { url: '/api/v1/admin/organizations/{organization_id}/projects', ...options },
  );

export const adminCreateProject = <ThrowOnError extends boolean = false>(
  options: Options<AdminCreateProjectData, ThrowOnError>,
): RequestResult<AdminCreateProjectResponses, AdminCreateProjectErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminCreateProjectResponses,
    AdminCreateProjectErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminDeleteProject = <ThrowOnError extends boolean = false>(
  options: Options<AdminDeleteProjectData, ThrowOnError>,
): RequestResult<AdminDeleteProjectResponses, AdminDeleteProjectErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    AdminDeleteProjectResponses,
    AdminDeleteProjectErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminReadProjectConfiguration = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadProjectConfigurationData, ThrowOnError>,
): RequestResult<
  AdminReadProjectConfigurationResponses,
  AdminReadProjectConfigurationErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminReadProjectConfigurationResponses,
    AdminReadProjectConfigurationErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}', ...options });

export const adminEditProjectConfiguration = <ThrowOnError extends boolean = false>(
  options: Options<AdminEditProjectConfigurationData, ThrowOnError>,
): RequestResult<
  AdminEditProjectConfigurationResponses,
  AdminEditProjectConfigurationErrors,
  ThrowOnError
> =>
  (options.client ?? client).patch<
    AdminEditProjectConfigurationResponses,
    AdminEditProjectConfigurationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminListProjectProviderChoices = <ThrowOnError extends boolean = false>(
  options: Options<AdminListProjectProviderChoicesData, ThrowOnError>,
): RequestResult<
  AdminListProjectProviderChoicesResponses,
  AdminListProjectProviderChoicesErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminListProjectProviderChoicesResponses,
    AdminListProjectProviderChoicesErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/provider-choices',
    ...options,
  });

export const adminReadProjectRecovery = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadProjectRecoveryData, ThrowOnError>,
): RequestResult<AdminReadProjectRecoveryResponses, AdminReadProjectRecoveryErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadProjectRecoveryResponses,
    AdminReadProjectRecoveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/recovery',
    ...options,
  });

export const adminRestoreProject = <ThrowOnError extends boolean = false>(
  options: Options<AdminRestoreProjectData, ThrowOnError>,
): RequestResult<AdminRestoreProjectResponses, AdminRestoreProjectErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminRestoreProjectResponses,
    AdminRestoreProjectErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/restore',
    ...options,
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

export const adminListProjectSecretGrants = <ThrowOnError extends boolean = false>(
  options: Options<AdminListProjectSecretGrantsData, ThrowOnError>,
): RequestResult<
  AdminListProjectSecretGrantsResponses,
  AdminListProjectSecretGrantsErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminListProjectSecretGrantsResponses,
    AdminListProjectSecretGrantsErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants',
    ...options,
  });

export const adminCreateProjectSecretGrant = <ThrowOnError extends boolean = false>(
  options: Options<AdminCreateProjectSecretGrantData, ThrowOnError>,
): RequestResult<
  AdminCreateProjectSecretGrantResponses,
  AdminCreateProjectSecretGrantErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminCreateProjectSecretGrantResponses,
    AdminCreateProjectSecretGrantErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminRevokeProjectSecretGrant = <ThrowOnError extends boolean = false>(
  options: Options<AdminRevokeProjectSecretGrantData, ThrowOnError>,
): RequestResult<
  AdminRevokeProjectSecretGrantResponses,
  AdminRevokeProjectSecretGrantErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    AdminRevokeProjectSecretGrantResponses,
    AdminRevokeProjectSecretGrantErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}',
    ...options,
  });

export const adminReadProjectSettings = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadProjectSettingsData, ThrowOnError>,
): RequestResult<AdminReadProjectSettingsResponses, AdminReadProjectSettingsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadProjectSettingsResponses,
    AdminReadProjectSettingsErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings',
    ...options,
  });

export const adminReplaceProjectSettings = <ThrowOnError extends boolean = false>(
  options: Options<AdminReplaceProjectSettingsData, ThrowOnError>,
): RequestResult<
  AdminReplaceProjectSettingsResponses,
  AdminReplaceProjectSettingsErrors,
  ThrowOnError
> =>
  (options.client ?? client).patch<
    AdminReplaceProjectSettingsResponses,
    AdminReplaceProjectSettingsErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminProjectSettingsHistory = <ThrowOnError extends boolean = false>(
  options: Options<AdminProjectSettingsHistoryData, ThrowOnError>,
): RequestResult<
  AdminProjectSettingsHistoryResponses,
  AdminProjectSettingsHistoryErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminProjectSettingsHistoryResponses,
    AdminProjectSettingsHistoryErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings/history',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const adminReadProjectSetup = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadProjectSetupData, ThrowOnError>,
): RequestResult<AdminReadProjectSetupResponses, AdminReadProjectSetupErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminReadProjectSetupResponses,
    AdminReadProjectSetupErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const adminStartProjectSetup = <ThrowOnError extends boolean = false>(
  options: Options<AdminStartProjectSetupData, ThrowOnError>,
): RequestResult<AdminStartProjectSetupResponses, AdminStartProjectSetupErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminStartProjectSetupResponses,
    AdminStartProjectSetupErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const adminReadProjectSetupOperation = <ThrowOnError extends boolean = false>(
  options: Options<AdminReadProjectSetupOperationData, ThrowOnError>,
): RequestResult<
  AdminReadProjectSetupOperationResponses,
  AdminReadProjectSetupOperationErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminReadProjectSetupOperationResponses,
    AdminReadProjectSetupOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const adminReplaceProjectWebhook = <ThrowOnError extends boolean = false>(
  options: Options<AdminReplaceProjectWebhookData, ThrowOnError>,
): RequestResult<
  AdminReplaceProjectWebhookResponses,
  AdminReplaceProjectWebhookErrors,
  ThrowOnError
> =>
  (options.client ?? client).put<
    AdminReplaceProjectWebhookResponses,
    AdminReplaceProjectWebhookErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/webhook',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminChangeProjectState = <ThrowOnError extends boolean = false>(
  options: Options<AdminChangeProjectStateData, ThrowOnError>,
): RequestResult<AdminChangeProjectStateResponses, AdminChangeProjectStateErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminChangeProjectStateResponses,
    AdminChangeProjectStateErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/state',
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

export const adminListOrganizationSecrets = <ThrowOnError extends boolean = false>(
  options: Options<AdminListOrganizationSecretsData, ThrowOnError>,
): RequestResult<
  AdminListOrganizationSecretsResponses,
  AdminListOrganizationSecretsErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminListOrganizationSecretsResponses,
    AdminListOrganizationSecretsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/secrets', ...options });

export const adminCreateOrganizationSecret = <ThrowOnError extends boolean = false>(
  options: Options<AdminCreateOrganizationSecretData, ThrowOnError>,
): RequestResult<
  AdminCreateOrganizationSecretResponses,
  AdminCreateOrganizationSecretErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminCreateOrganizationSecretResponses,
    AdminCreateOrganizationSecretErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/secrets',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminRemoveOrganizationSecret = <ThrowOnError extends boolean = false>(
  options: Options<AdminRemoveOrganizationSecretData, ThrowOnError>,
): RequestResult<
  AdminRemoveOrganizationSecretResponses,
  AdminRemoveOrganizationSecretErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    AdminRemoveOrganizationSecretResponses,
    AdminRemoveOrganizationSecretErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}', ...options });

export const adminReplaceOrganizationSecretValue = <ThrowOnError extends boolean = false>(
  options: Options<AdminReplaceOrganizationSecretValueData, ThrowOnError>,
): RequestResult<
  AdminReplaceOrganizationSecretValueResponses,
  AdminReplaceOrganizationSecretValueErrors,
  ThrowOnError
> =>
  (options.client ?? client).patch<
    AdminReplaceOrganizationSecretValueResponses,
    AdminReplaceOrganizationSecretValueErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminListOrganizationSecretVersions = <ThrowOnError extends boolean = false>(
  options: Options<AdminListOrganizationSecretVersionsData, ThrowOnError>,
): RequestResult<
  AdminListOrganizationSecretVersionsResponses,
  AdminListOrganizationSecretVersionsErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    AdminListOrganizationSecretVersionsResponses,
    AdminListOrganizationSecretVersionsErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions',
    ...options,
  });

export const adminRevokeOrganizationSecretVersion = <ThrowOnError extends boolean = false>(
  options: Options<AdminRevokeOrganizationSecretVersionData, ThrowOnError>,
): RequestResult<
  AdminRevokeOrganizationSecretVersionResponses,
  AdminRevokeOrganizationSecretVersionErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    AdminRevokeOrganizationSecretVersionResponses,
    AdminRevokeOrganizationSecretVersionErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}',
    ...options,
  });

export const adminTestRegistryCredential = <ThrowOnError extends boolean = false>(
  options: Options<AdminTestRegistryCredentialData, ThrowOnError>,
): RequestResult<
  AdminTestRegistryCredentialResponses,
  AdminTestRegistryCredentialErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    AdminTestRegistryCredentialResponses,
    AdminTestRegistryCredentialErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test',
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

export const listAdminTasks = <ThrowOnError extends boolean = false>(
  options: Options<ListAdminTasksData, ThrowOnError>,
): RequestResult<ListAdminTasksResponses, ListAdminTasksErrors, ThrowOnError> =>
  (options.client ?? client).get<ListAdminTasksResponses, ListAdminTasksErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks',
    ...options,
  });

export const getAdminTask = <ThrowOnError extends boolean = false>(
  options: Options<GetAdminTaskData, ThrowOnError>,
): RequestResult<GetAdminTaskResponses, GetAdminTaskErrors, ThrowOnError> =>
  (options.client ?? client).get<GetAdminTaskResponses, GetAdminTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}',
    ...options,
  });

export const adminCancelTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminCancelTaskData, ThrowOnError>,
): RequestResult<AdminCancelTaskResponses, AdminCancelTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<AdminCancelTaskResponses, AdminCancelTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/cancel',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminContinueTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminContinueTaskData, ThrowOnError>,
): RequestResult<AdminContinueTaskResponses, AdminContinueTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminContinueTaskResponses,
    AdminContinueTaskErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/continue',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminRequestTaskMerge = <ThrowOnError extends boolean = false>(
  options: Options<AdminRequestTaskMergeData, ThrowOnError>,
): RequestResult<AdminRequestTaskMergeResponses, AdminRequestTaskMergeErrors, ThrowOnError> =>
  (options.client ?? client).post<
    AdminRequestTaskMergeResponses,
    AdminRequestTaskMergeErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/merge',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminRestartTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminRestartTaskData, ThrowOnError>,
): RequestResult<AdminRestartTaskResponses, AdminRestartTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<AdminRestartTaskResponses, AdminRestartTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/restart',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminRetryTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminRetryTaskData, ThrowOnError>,
): RequestResult<AdminRetryTaskResponses, AdminRetryTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<AdminRetryTaskResponses, AdminRetryTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/retry',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminStartTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminStartTaskData, ThrowOnError>,
): RequestResult<AdminStartTaskResponses, AdminStartTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<AdminStartTaskResponses, AdminStartTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/start',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const adminSteerTask = <ThrowOnError extends boolean = false>(
  options: Options<AdminSteerTaskData, ThrowOnError>,
): RequestResult<AdminSteerTaskResponses, AdminSteerTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<AdminSteerTaskResponses, AdminSteerTaskErrors, ThrowOnError>({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/steer',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const listAdminTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<ListAdminTaskEventsData, ThrowOnError>,
): RequestResult<ListAdminTaskEventsResponses, ListAdminTaskEventsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListAdminTaskEventsResponses,
    ListAdminTaskEventsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/events', ...options });

export const adminGetTaskOperation = <ThrowOnError extends boolean = false>(
  options: Options<AdminGetTaskOperationData, ThrowOnError>,
): RequestResult<AdminGetTaskOperationResponses, AdminGetTaskOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    AdminGetTaskOperationResponses,
    AdminGetTaskOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}',
    ...options,
  });

export const streamAdminTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<StreamAdminTaskEventsData, ThrowOnError, StreamAdminTaskEventsResponse>,
): Promise<ServerSentEventsResult<StreamAdminTaskEventsResponses>> =>
  (options.client ?? client).sse.get<
    StreamAdminTaskEventsResponses,
    StreamAdminTaskEventsErrors,
    ThrowOnError
  >({ url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/stream', ...options });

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
 * Always consumes the browser protocol cookie and returns a clean fixed-origin URL.
 */
export const gitInstallationCallback = <ThrowOnError extends boolean = false>(
  options?: Options<GitInstallationCallbackData, ThrowOnError>,
): RequestResult<unknown, unknown, ThrowOnError> =>
  (options?.client ?? client).get<unknown, unknown, ThrowOnError>({
    url: '/api/v1/connections/github/callback',
    ...options,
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
 * Rejects stale authority, malformed pagination and unavailable persistence.
 */
export const listGitConnections = <ThrowOnError extends boolean = false>(
  options: Options<ListGitConnectionsData, ThrowOnError>,
): RequestResult<ListGitConnectionsResponses, ListGitConnectionsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListGitConnectionsResponses,
    ListGitConnectionsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/connections/github', ...options });

/**
 * # Errors
 * Creates a single-use encrypted authorization attempt under current authority.
 */
export const connectGitInstallation = <ThrowOnError extends boolean = false>(
  options: Options<ConnectGitInstallationData, ThrowOnError>,
): RequestResult<ConnectGitInstallationResponses, ConnectGitInstallationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    ConnectGitInstallationResponses,
    ConnectGitInstallationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Invalid actor scope, protocol material or idempotency input fails closed.
 */
export const startGitInstallationDiscovery = <ThrowOnError extends boolean = false>(
  options: Options<StartGitInstallationDiscoveryData, ThrowOnError>,
): RequestResult<
  StartGitInstallationDiscoveryResponses,
  StartGitInstallationDiscoveryErrors,
  ThrowOnError
> =>
  (options.client ?? client).post<
    StartGitInstallationDiscoveryResponses,
    StartGitInstallationDiscoveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github/discoveries',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * A discovery attempt and its pages belong to the initiating actor and organization.
 */
export const readGitInstallationDiscovery = <ThrowOnError extends boolean = false>(
  options: Options<ReadGitInstallationDiscoveryData, ThrowOnError>,
): RequestResult<
  ReadGitInstallationDiscoveryResponses,
  ReadGitInstallationDiscoveryErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    ReadGitInstallationDiscoveryResponses,
    ReadGitInstallationDiscoveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github/discoveries/{discovery_id}',
    ...options,
  });

/**
 * # Errors
 * Requires current authority and an exact connection revision.
 */
export const removeGitConnection = <ThrowOnError extends boolean = false>(
  options: Options<RemoveGitConnectionData, ThrowOnError>,
): RequestResult<RemoveGitConnectionResponses, RemoveGitConnectionErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveGitConnectionResponses,
    RemoveGitConnectionErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}',
    ...options,
  });

/**
 * # Errors
 * Invalid and inaccessible identifiers retain non-enumerating behavior.
 */
export const readGitConnection = <ThrowOnError extends boolean = false>(
  options: Options<ReadGitConnectionData, ThrowOnError>,
): RequestResult<ReadGitConnectionResponses, ReadGitConnectionErrors, ThrowOnError> =>
  (options.client ?? client).get<ReadGitConnectionResponses, ReadGitConnectionErrors, ThrowOnError>(
    {
      url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}',
      ...options,
    },
  );

/**
 * # Errors
 * Refresh requires the current connection revision and fresh App consent.
 */
export const refreshGitInstallation = <ThrowOnError extends boolean = false>(
  options: Options<RefreshGitInstallationData, ThrowOnError>,
): RequestResult<RefreshGitInstallationResponses, RefreshGitInstallationErrors, ThrowOnError> =>
  (options.client ?? client).post<
    RefreshGitInstallationResponses,
    RefreshGitInstallationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/authorizations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Binds request identity to all effect inputs and its administrative audit reason.
 */
export const requestGitCheck = <ThrowOnError extends boolean = false>(
  options: Options<RequestGitCheckData, ThrowOnError>,
): RequestResult<RequestGitCheckResponses, RequestGitCheckErrors, ThrowOnError> =>
  (options.client ?? client).post<RequestGitCheckResponses, RequestGitCheckErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/checks',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Reauthorizes each poll and resumes only repository inspection operations.
 */
export const readGitOperation = <ThrowOnError extends boolean = false>(
  options: Options<ReadGitOperationData, ThrowOnError>,
): RequestResult<ReadGitOperationResponses, ReadGitOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<ReadGitOperationResponses, ReadGitOperationErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}',
    ...options,
  });

/**
 * # Errors
 * A cursor belongs to its tenant, connection, page size and selection revision.
 */
export const listGitRepositories = <ThrowOnError extends boolean = false>(
  options: Options<ListGitRepositoriesData, ThrowOnError>,
): RequestResult<ListGitRepositoriesResponses, ListGitRepositoriesErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListGitRepositoriesResponses,
    ListGitRepositoriesErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/repositories',
    ...options,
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

export const removeCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<RemoveCodexCredentialData, ThrowOnError>,
): RequestResult<RemoveCodexCredentialResponses, RemoveCodexCredentialErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveCodexCredentialResponses,
    RemoveCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/credentials/codex', ...options });

export const readCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<ReadCodexCredentialData, ThrowOnError>,
): RequestResult<ReadCodexCredentialResponses, ReadCodexCredentialErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadCodexCredentialResponses,
    ReadCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/credentials/codex', ...options });

export const connectCodexApiKey = <ThrowOnError extends boolean = false>(
  options: Options<ConnectCodexApiKeyData, ThrowOnError>,
): RequestResult<ConnectCodexApiKeyResponses, ConnectCodexApiKeyErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    ConnectCodexApiKeyResponses,
    ConnectCodexApiKeyErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/credentials/codex',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const latestCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<LatestCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<LatestCodexDeviceAttemptResponses, LatestCodexDeviceAttemptErrors, ThrowOnError> =>
  (options.client ?? client).get<
    LatestCodexDeviceAttemptResponses,
    LatestCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts',
    ...options,
  });

export const startCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<StartCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<StartCodexDeviceAttemptResponses, StartCodexDeviceAttemptErrors, ThrowOnError> =>
  (options.client ?? client).post<
    StartCodexDeviceAttemptResponses,
    StartCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts',
    ...options,
  });

export const readCodexDeviceAttempt = <ThrowOnError extends boolean = false>(
  options: Options<ReadCodexDeviceAttemptData, ThrowOnError>,
): RequestResult<ReadCodexDeviceAttemptResponses, ReadCodexDeviceAttemptErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadCodexDeviceAttemptResponses,
    ReadCodexDeviceAttemptErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}',
    ...options,
  });

export const testCodexCredential = <ThrowOnError extends boolean = false>(
  options: Options<TestCodexCredentialData, ThrowOnError>,
): RequestResult<TestCodexCredentialResponses, TestCodexCredentialErrors, ThrowOnError> =>
  (options.client ?? client).post<
    TestCodexCredentialResponses,
    TestCodexCredentialErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/credentials/codex/test', ...options });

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

export const listProjects = <ThrowOnError extends boolean = false>(
  options: Options<ListProjectsData, ThrowOnError>,
): RequestResult<ListProjectsResponses, ListProjectsErrors, ThrowOnError> =>
  (options.client ?? client).get<ListProjectsResponses, ListProjectsErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/projects',
    ...options,
  });

export const createProject = <ThrowOnError extends boolean = false>(
  options: Options<CreateProjectData, ThrowOnError>,
): RequestResult<CreateProjectResponses, CreateProjectErrors, ThrowOnError> =>
  (options.client ?? client).post<CreateProjectResponses, CreateProjectErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/projects',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const deleteProject = <ThrowOnError extends boolean = false>(
  options: Options<DeleteProjectData, ThrowOnError>,
): RequestResult<DeleteProjectResponses, DeleteProjectErrors, ThrowOnError> =>
  (options.client ?? client).delete<DeleteProjectResponses, DeleteProjectErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const readProjectConfiguration = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectConfigurationData, ThrowOnError>,
): RequestResult<ReadProjectConfigurationResponses, ReadProjectConfigurationErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadProjectConfigurationResponses,
    ReadProjectConfigurationErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/projects/{project_id}', ...options });

export const editProjectConfiguration = <ThrowOnError extends boolean = false>(
  options: Options<EditProjectConfigurationData, ThrowOnError>,
): RequestResult<EditProjectConfigurationResponses, EditProjectConfigurationErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    EditProjectConfigurationResponses,
    EditProjectConfigurationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const readProjectCodexHealth = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectCodexHealthData, ThrowOnError>,
): RequestResult<ReadProjectCodexHealthResponses, ReadProjectCodexHealthErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadProjectCodexHealthResponses,
    ReadProjectCodexHealthErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/codex-health',
    ...options,
  });

export const listProjectProviderChoices = <ThrowOnError extends boolean = false>(
  options: Options<ListProjectProviderChoicesData, ThrowOnError>,
): RequestResult<
  ListProjectProviderChoicesResponses,
  ListProjectProviderChoicesErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    ListProjectProviderChoicesResponses,
    ListProjectProviderChoicesErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/provider-choices',
    ...options,
  });

export const readProjectRecovery = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectRecoveryData, ThrowOnError>,
): RequestResult<ReadProjectRecoveryResponses, ReadProjectRecoveryErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadProjectRecoveryResponses,
    ReadProjectRecoveryErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/projects/{project_id}/recovery', ...options });

export const restoreProject = <ThrowOnError extends boolean = false>(
  options: Options<RestoreProjectData, ThrowOnError>,
): RequestResult<RestoreProjectResponses, RestoreProjectErrors, ThrowOnError> =>
  (options.client ?? client).post<RestoreProjectResponses, RestoreProjectErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/restore',
    ...options,
  });

export const listProjectSecretGrants = <ThrowOnError extends boolean = false>(
  options: Options<ListProjectSecretGrantsData, ThrowOnError>,
): RequestResult<ListProjectSecretGrantsResponses, ListProjectSecretGrantsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListProjectSecretGrantsResponses,
    ListProjectSecretGrantsErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants',
    ...options,
  });

export const createProjectSecretGrant = <ThrowOnError extends boolean = false>(
  options: Options<CreateProjectSecretGrantData, ThrowOnError>,
): RequestResult<CreateProjectSecretGrantResponses, CreateProjectSecretGrantErrors, ThrowOnError> =>
  (options.client ?? client).post<
    CreateProjectSecretGrantResponses,
    CreateProjectSecretGrantErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const revokeProjectSecretGrant = <ThrowOnError extends boolean = false>(
  options: Options<RevokeProjectSecretGrantData, ThrowOnError>,
): RequestResult<RevokeProjectSecretGrantResponses, RevokeProjectSecretGrantErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RevokeProjectSecretGrantResponses,
    RevokeProjectSecretGrantErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}',
    ...options,
  });

export const readProjectSettings = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectSettingsData, ThrowOnError>,
): RequestResult<ReadProjectSettingsResponses, ReadProjectSettingsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ReadProjectSettingsResponses,
    ReadProjectSettingsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings', ...options });

export const replaceProjectSettings = <ThrowOnError extends boolean = false>(
  options: Options<ReplaceProjectSettingsData, ThrowOnError>,
): RequestResult<ReplaceProjectSettingsResponses, ReplaceProjectSettingsErrors, ThrowOnError> =>
  (options.client ?? client).patch<
    ReplaceProjectSettingsResponses,
    ReplaceProjectSettingsErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const projectSettingsHistory = <ThrowOnError extends boolean = false>(
  options: Options<ProjectSettingsHistoryData, ThrowOnError>,
): RequestResult<ProjectSettingsHistoryResponses, ProjectSettingsHistoryErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ProjectSettingsHistoryResponses,
    ProjectSettingsHistoryErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings/history',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const readProjectSetup = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectSetupData, ThrowOnError>,
): RequestResult<ReadProjectSetupResponses, ReadProjectSetupErrors, ThrowOnError> =>
  (options.client ?? client).get<ReadProjectSetupResponses, ReadProjectSetupErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const startProjectSetup = <ThrowOnError extends boolean = false>(
  options: Options<StartProjectSetupData, ThrowOnError>,
): RequestResult<StartProjectSetupResponses, StartProjectSetupErrors, ThrowOnError> =>
  (options.client ?? client).post<
    StartProjectSetupResponses,
    StartProjectSetupErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const readProjectSetupOperation = <ThrowOnError extends boolean = false>(
  options: Options<ReadProjectSetupOperationData, ThrowOnError>,
): RequestResult<
  ReadProjectSetupOperationResponses,
  ReadProjectSetupOperationErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    ReadProjectSetupOperationResponses,
    ReadProjectSetupOperationErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}',
    ...options,
  });

/**
 * # Errors
 * Invalid extractors, stale conditions and current authorization failures use the stable API envelope.
 */
export const replaceProjectWebhook = <ThrowOnError extends boolean = false>(
  options: Options<ReplaceProjectWebhookData, ThrowOnError>,
): RequestResult<ReplaceProjectWebhookResponses, ReplaceProjectWebhookErrors, ThrowOnError> =>
  (options.client ?? client).put<
    ReplaceProjectWebhookResponses,
    ReplaceProjectWebhookErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/webhook',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const changeProjectState = <ThrowOnError extends boolean = false>(
  options: Options<ChangeProjectStateData, ThrowOnError>,
): RequestResult<ChangeProjectStateResponses, ChangeProjectStateErrors, ThrowOnError> =>
  (options.client ?? client).post<
    ChangeProjectStateResponses,
    ChangeProjectStateErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/projects/{project_id}/state',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const listOrganizationSecrets = <ThrowOnError extends boolean = false>(
  options: Options<ListOrganizationSecretsData, ThrowOnError>,
): RequestResult<ListOrganizationSecretsResponses, ListOrganizationSecretsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListOrganizationSecretsResponses,
    ListOrganizationSecretsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/secrets', ...options });

export const createOrganizationSecret = <ThrowOnError extends boolean = false>(
  options: Options<CreateOrganizationSecretData, ThrowOnError>,
): RequestResult<CreateOrganizationSecretResponses, CreateOrganizationSecretErrors, ThrowOnError> =>
  (options.client ?? client).post<
    CreateOrganizationSecretResponses,
    CreateOrganizationSecretErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/secrets',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const removeOrganizationSecret = <ThrowOnError extends boolean = false>(
  options: Options<RemoveOrganizationSecretData, ThrowOnError>,
): RequestResult<RemoveOrganizationSecretResponses, RemoveOrganizationSecretErrors, ThrowOnError> =>
  (options.client ?? client).delete<
    RemoveOrganizationSecretResponses,
    RemoveOrganizationSecretErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}', ...options });

export const replaceOrganizationSecretValue = <ThrowOnError extends boolean = false>(
  options: Options<ReplaceOrganizationSecretValueData, ThrowOnError>,
): RequestResult<
  ReplaceOrganizationSecretValueResponses,
  ReplaceOrganizationSecretValueErrors,
  ThrowOnError
> =>
  (options.client ?? client).patch<
    ReplaceOrganizationSecretValueResponses,
    ReplaceOrganizationSecretValueErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const listOrganizationSecretVersions = <ThrowOnError extends boolean = false>(
  options: Options<ListOrganizationSecretVersionsData, ThrowOnError>,
): RequestResult<
  ListOrganizationSecretVersionsResponses,
  ListOrganizationSecretVersionsErrors,
  ThrowOnError
> =>
  (options.client ?? client).get<
    ListOrganizationSecretVersionsResponses,
    ListOrganizationSecretVersionsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions', ...options });

export const revokeOrganizationSecretVersion = <ThrowOnError extends boolean = false>(
  options: Options<RevokeOrganizationSecretVersionData, ThrowOnError>,
): RequestResult<
  RevokeOrganizationSecretVersionResponses,
  RevokeOrganizationSecretVersionErrors,
  ThrowOnError
> =>
  (options.client ?? client).delete<
    RevokeOrganizationSecretVersionResponses,
    RevokeOrganizationSecretVersionErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}',
    ...options,
  });

export const testRegistryCredential = <ThrowOnError extends boolean = false>(
  options: Options<TestRegistryCredentialData, ThrowOnError>,
): RequestResult<TestRegistryCredentialResponses, TestRegistryCredentialErrors, ThrowOnError> =>
  (options.client ?? client).post<
    TestRegistryCredentialResponses,
    TestRegistryCredentialErrors,
    ThrowOnError
  >({
    url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const listTasks = <ThrowOnError extends boolean = false>(
  options: Options<ListTasksData, ThrowOnError>,
): RequestResult<ListTasksResponses, ListTasksErrors, ThrowOnError> =>
  (options.client ?? client).get<ListTasksResponses, ListTasksErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks',
    ...options,
  });

export const getTask = <ThrowOnError extends boolean = false>(
  options: Options<GetTaskData, ThrowOnError>,
): RequestResult<GetTaskResponses, GetTaskErrors, ThrowOnError> =>
  (options.client ?? client).get<GetTaskResponses, GetTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}',
    ...options,
  });

export const cancelTask = <ThrowOnError extends boolean = false>(
  options: Options<CancelTaskData, ThrowOnError>,
): RequestResult<CancelTaskResponses, CancelTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<CancelTaskResponses, CancelTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/cancel',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const continueTask = <ThrowOnError extends boolean = false>(
  options: Options<ContinueTaskData, ThrowOnError>,
): RequestResult<ContinueTaskResponses, ContinueTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<ContinueTaskResponses, ContinueTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/continue',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const requestTaskMerge = <ThrowOnError extends boolean = false>(
  options: Options<RequestTaskMergeData, ThrowOnError>,
): RequestResult<RequestTaskMergeResponses, RequestTaskMergeErrors, ThrowOnError> =>
  (options.client ?? client).post<RequestTaskMergeResponses, RequestTaskMergeErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/merge',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const restartTask = <ThrowOnError extends boolean = false>(
  options: Options<RestartTaskData, ThrowOnError>,
): RequestResult<RestartTaskResponses, RestartTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<RestartTaskResponses, RestartTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/restart',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const retryTask = <ThrowOnError extends boolean = false>(
  options: Options<RetryTaskData, ThrowOnError>,
): RequestResult<RetryTaskResponses, RetryTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<RetryTaskResponses, RetryTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/retry',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const startTask = <ThrowOnError extends boolean = false>(
  options: Options<StartTaskData, ThrowOnError>,
): RequestResult<StartTaskResponses, StartTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<StartTaskResponses, StartTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/start',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const steerTask = <ThrowOnError extends boolean = false>(
  options: Options<SteerTaskData, ThrowOnError>,
): RequestResult<SteerTaskResponses, SteerTaskErrors, ThrowOnError> =>
  (options.client ?? client).post<SteerTaskResponses, SteerTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/steer',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });

export const getDeveloperTask = <ThrowOnError extends boolean = false>(
  options: Options<GetDeveloperTaskData, ThrowOnError>,
): RequestResult<GetDeveloperTaskResponses, GetDeveloperTaskErrors, ThrowOnError> =>
  (options.client ?? client).get<GetDeveloperTaskResponses, GetDeveloperTaskErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details',
    ...options,
  });

export const listDeveloperTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<ListDeveloperTaskEventsData, ThrowOnError>,
): RequestResult<ListDeveloperTaskEventsResponses, ListDeveloperTaskEventsErrors, ThrowOnError> =>
  (options.client ?? client).get<
    ListDeveloperTaskEventsResponses,
    ListDeveloperTaskEventsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details/events', ...options });

export const streamDeveloperTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<StreamDeveloperTaskEventsData, ThrowOnError, StreamDeveloperTaskEventsResponse>,
): Promise<ServerSentEventsResult<StreamDeveloperTaskEventsResponses>> =>
  (options.client ?? client).sse.get<
    StreamDeveloperTaskEventsResponses,
    StreamDeveloperTaskEventsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details/stream', ...options });

export const listTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<ListTaskEventsData, ThrowOnError>,
): RequestResult<ListTaskEventsResponses, ListTaskEventsErrors, ThrowOnError> =>
  (options.client ?? client).get<ListTaskEventsResponses, ListTaskEventsErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/events',
    ...options,
  });

export const getTaskOperation = <ThrowOnError extends boolean = false>(
  options: Options<GetTaskOperationData, ThrowOnError>,
): RequestResult<GetTaskOperationResponses, GetTaskOperationErrors, ThrowOnError> =>
  (options.client ?? client).get<GetTaskOperationResponses, GetTaskOperationErrors, ThrowOnError>({
    url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}',
    ...options,
  });

export const streamTaskEvents = <ThrowOnError extends boolean = false>(
  options: Options<StreamTaskEventsData, ThrowOnError, StreamTaskEventsResponse>,
): Promise<ServerSentEventsResult<StreamTaskEventsResponses>> =>
  (options.client ?? client).sse.get<
    StreamTaskEventsResponses,
    StreamTaskEventsErrors,
    ThrowOnError
  >({ url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/stream', ...options });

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

/**
 * # Errors
 * Rejects ambiguous headers, oversized bodies and invalid signatures through
 * the stable public envelope, without reflecting webhook material.
 */
export const githubLifecycleDelivery = <ThrowOnError extends boolean = false>(
  options: Options<GithubLifecycleDeliveryData, ThrowOnError>,
): RequestResult<GithubLifecycleDeliveryResponses, GithubLifecycleDeliveryErrors, ThrowOnError> =>
  (options.client ?? client).post<
    GithubLifecycleDeliveryResponses,
    GithubLifecycleDeliveryErrors,
    ThrowOnError
  >({
    url: '/api/v1/webhooks/github',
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

/**
 * # Errors
 * Returns a safe envelope for protocol, admission or storage failure.
 */
export const planeSetupDelivery = <ThrowOnError extends boolean = false>(
  options: Options<PlaneSetupDeliveryData, ThrowOnError>,
): RequestResult<PlaneSetupDeliveryResponses, PlaneSetupDeliveryErrors, ThrowOnError> =>
  (options.client ?? client).post<
    PlaneSetupDeliveryResponses,
    PlaneSetupDeliveryErrors,
    ThrowOnError
  >({
    url: '/webhooks/plane/{locator}',
    ...options,
    headers: {
      'Content-Type': 'application/json',
      ...options.headers,
    },
  });
