// Generated from openapi/manager-v1.json. Do not edit.

export type ClientOptions = {
  baseUrl: `${string}://${string}` | (string & {});
};

export type AddMembershipRequest = {
  email: string;
  role: OrganizationRoleDto;
};

export type AddProjectRoleRequest = {
  organization_membership_id: string;
  role: ProjectRoleDto;
};

export type AdminConfigurationResponse = {
  platform_admin_allowlist_fingerprint: string;
  platform_admin_count: number;
};

export type AdminMembershipPageResponse = {
  items: Array<AdminMembershipResponse>;
  next_cursor?: string | null;
};

export type AdminMembershipResponse = {
  created_at: string;
  display_name?: string | null;
  github_login: string;
  id: string;
  revision: number;
  role: OrganizationRoleDto;
  suspended_user: boolean;
  user_id: string;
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

export type ChangeMembershipRequest = {
  role: OrganizationRoleDto;
};

export type ChangeProjectRoleRequest = {
  role: ProjectRoleDto;
};

export type ChangeProjectStateRequest = {
  action: ProjectStateChange;
};

export type ClassicSignaturePolicy = 'unknown';

export type CodexApiKeyRequest = {
  api_key: string;
};

export type CodexCredentialResponse = {
  credential?: null | CodexHealthResponse;
  device_login_available: boolean;
  revision: number;
};

export type CodexDeviceAttemptResponse = {
  credential_url?: string | null;
  error_code?: string | null;
  expires_at: string;
  finished_at?: string | null;
  id: string;
  state: string;
  user_code?: string | null;
  verification_url?: string | null;
};

export type CodexHealthResponse = {
  checked_at: string;
  health: string;
  kind: string;
  last_four?: string | null;
  last_success_at?: string | null;
  masked_identity?: string | null;
  plan?: string | null;
  resets_at?: string | null;
  used_percent?: number | null;
};

export type ConnectGitInstallationRequest = {
  display_name: string;
  installation_id: string;
};

export type CreateGitHubAuthorizationRequest = {
  [key: string]: unknown;
};

export type CreateGitHubAuthorizationResponse = {
  authorization_url: string;
  expires_at: string;
};

export type CreateOrganizationRequest = {
  display_name: string;
  first_owner_email: string;
};

export type CreatePlaneConnectionRequest = {
  display_name: string;
  workspace_slug: string;
};

export type CreateProjectRequest = {
  display_name: string;
};

export type CreateSecretGrantRequest = {
  scope: SecretGrantScope;
  secret_id: string;
};

export type CreateSecretRequest = {
  display_name: string;
  value: SecretValueInput;
};

export type CsrfTokenResponse = {
  csrf_token: string;
};

export type CurrentOrganizationPageResponse = {
  items: Array<CurrentOrganizationResponse>;
  next_cursor?: string | null;
};

export type CurrentOrganizationResponse = OrganizationResponse & {
  membership_created_at: string;
  membership_id: string;
  membership_revision: number;
  role: OrganizationRoleDto;
};

export type CurrentSettingsResponse = {
  defaults: SettingsDefaultsDto;
  head: null | SettingsRevisionResponse;
  initial: ProjectSettingsDto;
  /**
   * Current project aggregate revision; also the `ETag` for conditional save.
   */
  revision: number;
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

export type DeleteProjectRequest = {
  typed_name: string;
};

export type DeveloperTaskEventResponse = {
  actor_user_id?: string | null;
  command_id?: string | null;
  event: TaskEventResponse;
};

export type DeveloperTaskResponse = {
  allowed_actions: Array<string>;
  author?: string | null;
  executions: Array<TaskExecutionResponse>;
  has_older_executions: boolean;
  merge_head?: string | null;
  settings_revision_id: string;
  task: TaskResponse;
};

export type DeveloperTaskStreamData = TaskResponse | DeveloperTaskEventResponse | TaskResync;

export type DeveloperTaskTimelineResponse = {
  items: Array<DeveloperTaskEventResponse>;
  next_cursor?: string | null;
};

export type EditProjectRequest = {
  display_name: string;
  mappings: null | ProjectMappingsDto;
};

export type EffectiveProjectSettingsDto = {
  agent_instructions: string;
  app_start: EffectiveScriptDto;
  app_stop: EffectiveScriptDto;
  bootstrap: EffectiveScriptDto;
  codex_model: string | null;
  concurrency: number;
  delete_merged_branch: boolean;
  done_state: string | null;
  evidence_policy: EvidencePolicyDto;
  in_progress_state: string | null;
  machine: null | MachineSelectionDto;
  merge_method: MergeMethodDto;
  plane_automation_identity?: string | null;
  public_recursive_submodules: boolean;
  reasoning_effort: string | null;
  retention_days: number;
  secrets: Array<SecretReferenceDto>;
  target_branch: string | null;
  trigger_label: string;
  validation: EffectiveScriptDto;
  workflow_files: WorkflowPolicyDto;
};

export type EffectiveScriptDto = {
  body: string;
  timeout_seconds: number;
};

export type EnvironmentStageDto = 'bootstrap' | 'codex' | 'app_start' | 'validation' | 'app_stop';

export type EvidencePolicyDto = 'auto' | 'required' | 'disabled';

export type GitAuthorizationResponse = {
  authorization_url?: string | null;
  connection: GitConnectionResponse;
  operation: GitOperationResponse;
};

export type GitCheckRequest = {
  repository_id: string;
};

export type GitConnectionPageResponse = {
  authorization_available: boolean;
  discovery_available: boolean;
  items: Array<GitConnectionResponse>;
  next_cursor?: string | null;
};

export type GitConnectionResponse = {
  account_id?: string | null;
  account_name?: string | null;
  created_at: string;
  display_name: string;
  id: string;
  installation_id: string;
  revision: number;
  state: string;
  verified_at?: string | null;
};

export type GitDiscoveryResponse = {
  discovery_id: string;
  expires_at: string;
  health: string;
  installations: Array<GitInstallationChoice>;
  next_cursor?: string | null;
  state: string;
};

export type GitInstallationChoice = {
  account_name: string;
  installation_id: string;
};

export type GitOperationResponse = {
  connection_id: string;
  created_at: string;
  expires_at?: string | null;
  finished_at?: string | null;
  health: string;
  id: string;
  kind: string;
  repository_id?: string | null;
  retry_at?: string | null;
  state: string;
};

export type GitPermissionResponse = {
  level: string;
  permission: string;
};

export type GitRepositoryPageResponse = {
  items: Array<GitRepositoryResponse>;
  next_cursor?: string | null;
  revision: number;
};

export type GitRepositoryResponse = {
  archived: boolean;
  checked_at?: string | null;
  default_branch?: string | null;
  disabled: boolean;
  display_name: string;
  health: string;
  id: string;
  invalidated_at?: string | null;
  missing_permissions: Array<GitPermissionResponse>;
};

export type GithubSetupResponse = {
  archived: boolean;
  /**
   * Classic branch protection remains unknown and must be verified before execution.
   */
  classic_signature_policy: ClassicSignaturePolicy;
  commit: string;
  disabled: boolean;
  missing_permissions: Array<string>;
  reference: string;
  ruleset_signatures_required: boolean;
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

export type MachineSelectionDto = {
  architecture: string;
  image: string;
  location: string;
  server_type: string;
};

export type MembershipPageResponse = {
  items: Array<MembershipResponse>;
  next_cursor?: string | null;
};

export type MembershipResponse = {
  created_at: string;
  display_name?: string | null;
  github_login: string;
  id: string;
  revision: number;
  role: OrganizationRoleDto;
  suspended_user: boolean;
};

export type MergeMethodDto = 'squash' | 'merge' | 'rebase';

export type MergeTaskRequest = {
  expected_head: string;
  expected_state: string;
};

export type OrganizationAccessDto = 'none' | 'available';

export type OrganizationCreationResponse = {
  first_owner: AdminMembershipResponse;
  organization: OrganizationResponse;
};

export type OrganizationPageResponse = {
  items: Array<OrganizationResponse>;
  next_cursor?: string | null;
};

export type OrganizationResponse = {
  created_at: string;
  display_name: string;
  id: string;
  revision: number;
  state: OrganizationStateDto;
  suspended_at?: string | null;
  updated_at: string;
};

export type OrganizationRoleDto = 'owner' | 'member';

export type OrganizationSecretResponse = {
  created_at: string;
  current_version_id?: string | null;
  display_name: string;
  id: string;
  kind: string;
  removed_at?: string | null;
  revision: number;
};

export type OrganizationStateDto = 'active' | 'suspended';

export type PlaneConnectionPageResponse = {
  items: Array<PlaneConnectionResponse>;
  next_cursor?: string | null;
};

export type PlaneConnectionResponse = {
  checked_at?: string | null;
  created_at: string;
  display_name: string;
  health: string;
  id: string;
  removed_at?: string | null;
  retry_at?: string | null;
  revision: number;
  workspace_slug: string;
};

export type PlaneDiscoveredProjectResponse = {
  id: string;
  name: string;
};

export type PlaneOperationKind = 'test' | 'discover';

export type PlaneOperationResponse = {
  complete: boolean;
  connection_id: string;
  connection_url?: string | null;
  created_at: string;
  error_code?: string | null;
  finished_at?: string | null;
  health: string;
  id: string;
  kind: string;
  projects: Array<PlaneDiscoveredProjectResponse>;
  retry_at?: string | null;
  state: string;
  workspace_slug: string;
};

export type PlaneSetupResponse = {
  done_valid: boolean;
  in_progress_valid: boolean;
  labels: Array<SetupLabelResponse>;
  manual_labels: Array<string>;
  states: Array<SetupStateResponse>;
  uncertain_labels: Array<string>;
};

export type ProjectChoiceProvider = 'plane' | 'github';

export type ProjectConfigurationResponse = {
  mappings?: null | ProjectMappingsDto;
  project: ProjectSummaryResponse;
  readiness_blockers: Array<string>;
};

export type ProjectLifecycleDto = 'draft' | 'enabled' | 'disabled' | 'deleting';

export type ProjectMappingsDto = {
  github_connection_id: string;
  /**
   * Exact decimal numeric identity, never a JavaScript floating-point number.
   */
  github_repository_id: string;
  plane_connection_id: string;
  plane_discovery_id: string;
  plane_project_id: string;
  plane_workspace: string;
};

export type ProjectPageResponse = {
  items: Array<ProjectSummaryResponse>;
  next_cursor?: string | null;
};

export type ProjectProviderChoicePageResponse = {
  items: Array<ProjectProviderChoiceResponse>;
  next_cursor?: string | null;
};

export type ProjectProviderChoiceResponse = {
  connection_id: string;
  connection_name: string;
  display_name: string;
  external_id: string;
  plane_discovery_id?: string | null;
  plane_workspace?: string | null;
};

export type ProjectRoleAssignmentPageResponse = {
  items: Array<ProjectRoleAssignmentResponse>;
  next_cursor?: string | null;
};

export type ProjectRoleAssignmentResponse = {
  created_at: string;
  display_name?: string | null;
  github_login: string;
  id: string;
  organization_membership_id: string;
  project_id: string;
  revision: number;
  role: ProjectRoleDto;
  updated_at: string;
};

export type ProjectRoleDto = 'operator' | 'developer' | 'viewer';

export type ProjectSecretGrantResponse = {
  created_at: string;
  id: string;
  revoked_at?: string | null;
  scope: SecretGrantScope;
  secret: OrganizationSecretResponse;
};

/**
 * Replacement settings with an optional Plane automation account.
 */
export type ProjectSettingsDto = {
  agent_instructions: SettingDtoString;
  app_start: ScriptSettingDto;
  app_stop: ScriptSettingDto;
  bootstrap: ScriptSettingDto;
  codex_model: string | null;
  concurrency: SettingDtoU16;
  delete_merged_branch: SettingDtoBool;
  done_state: string | null;
  evidence_policy: SettingDtoEvidencePolicyDto;
  in_progress_state: string | null;
  machine: SettingDtoOptionMachineSelectionDto;
  merge_method: SettingDtoMergeMethodDto;
  plane_automation_identity?: string | null;
  public_recursive_submodules: SettingDtoBool;
  reasoning_effort: string | null;
  retention_days: SettingDtoU16;
  secrets: Array<SecretReferenceDto>;
  target_branch: SettingDtoOptionString;
  trigger_label: SettingDtoString;
  validation: ScriptSettingDto;
  workflow_files: SettingDtoWorkflowPolicyDto;
};

export type ProjectSetupOperationResponse = {
  created_at: string;
  error_code?: string | null;
  finished_at?: string | null;
  id: string;
  number: number;
  retry_at?: string | null;
  state: string;
};

export type ProjectSetupResponse = {
  github?: null | GithubSetupResponse;
  github_error?: string | null;
  latest_operation?: null | ProjectSetupOperationResponse;
  observation_current: boolean;
  observed_at?: string | null;
  plane?: null | PlaneSetupResponse;
  webhook: WebhookSetupResponse;
};

export type ProjectStateChange = 'enable' | 'disable';

export type ProjectSummaryResponse = {
  created_at: string;
  display_name: string;
  id: string;
  revision: number;
  state: ProjectLifecycleDto;
  updated_at: string;
};

export type RecoverableProjectResponse = {
  deleted_at: string;
  display_name: string;
  id: string;
  recovery_deadline: string;
  revision: number;
};

export type RefreshGitInstallationRequest = {
  [key: string]: never;
};

export type RegistryCredentialTestRequest = {
  hostname: string;
  repository: string;
};

export type RegistryCredentialTestResponse = {
  checked_at: string;
  health: string;
  hostname: string;
  repository: string;
  version_id: string;
};

export type RenameOrganizationRequest = {
  display_name: string;
};

export type ReplaceProjectWebhookRequest = {
  secret: string;
};

export type ReplaceSettingsRequest = {
  expected_settings_number: number | null;
  requested: ProjectSettingsDto;
};

export type RequestPlaneOperationRequest = {
  kind: PlaneOperationKind;
  workspace_slug: string;
};

export type ScriptSettingDto = {
  body: string;
  timeout_seconds: SettingDtoU32;
};

export type SecretGrantScope =
  | {
      hostname: string;
      kind: 'oci_registry';
      namespace_prefix: string;
    }
  | {
      kind: 'agent_environment';
      stages?: Array<EnvironmentStageDto>;
    };

export type SecretPageOrganizationSecretResponse = {
  items: Array<{
    created_at: string;
    current_version_id?: string | null;
    display_name: string;
    id: string;
    kind: string;
    removed_at?: string | null;
    revision: number;
  }>;
  next_cursor?: string | null;
};

export type SecretPageProjectSecretGrantResponse = {
  items: Array<{
    created_at: string;
    id: string;
    revoked_at?: string | null;
    scope: SecretGrantScope;
    secret: OrganizationSecretResponse;
  }>;
  next_cursor?: string | null;
};

export type SecretPageSecretVersionResponse = {
  items: Array<{
    created_at: string;
    id: string;
    number: number;
    revoked_at?: string | null;
  }>;
  next_cursor?: string | null;
};

/**
 * Reference metadata only. M5 must independently authorize and verify it.
 */
export type SecretReferenceDto = {
  environment_name: string | null;
  grant_id: string;
  stages: Array<EnvironmentStageDto>;
  version_id: string;
};

export type SecretValueInput =
  | {
      kind: 'oci_registry';
    }
  | {
      kind: 'agent_environment';
    };

export type SecretVersionResponse = {
  created_at: string;
  id: string;
  number: number;
  revoked_at?: string | null;
};

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoEvidencePolicyDto =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: 'auto' | 'required' | 'disabled';
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoMergeMethodDto =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: 'squash' | 'merge' | 'rebase';
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoOptionMachineSelectionDto =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: null | {
        architecture: string;
        image: string;
        location: string;
        server_type: string;
      };
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoOptionString =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: null | string;
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoString =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: string;
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoWorkflowPolicyDto =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: 'reject' | 'allow';
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoBool =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: boolean;
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoU16 =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: number;
    };

/**
 * Absence is represented explicitly. An empty override remains an override.
 */
export type SettingDtoU32 =
  | {
      mode: 'inherit';
    }
  | {
      mode: 'override';
      value: number;
    };

/**
 * Versioned resolution inputs are stored with each revision. Unavailable
 * organization machine/repository defaults remain unknown, never fabricated.
 */
export type SettingsDefaultsDto = {
  agent_instructions: string;
  concurrency: number;
  delete_merged_branch: boolean;
  evidence_policy: EvidencePolicyDto;
  format_version: number;
  machine: null | MachineSelectionDto;
  merge_method: MergeMethodDto;
  public_recursive_submodules: boolean;
  retention_days: number;
  script_timeouts: Array<number>;
  target_branch: string | null;
  timeout_max_seconds: number;
  timeout_min_seconds: number;
  trigger_label: string;
  workflow_files: WorkflowPolicyDto;
};

export type SettingsHistoryResponse = {
  items: Array<SettingsRevisionResponse>;
  next_cursor?: string | null;
};

export type SettingsRevisionResponse = {
  author_user_id: string;
  created_at: string;
  defaults: SettingsDefaultsDto;
  effective: EffectiveProjectSettingsDto;
  grant_generation: number;
  id: string;
  mappings: null | ProjectMappingsDto;
  number: number;
  requested: ProjectSettingsDto;
  /**
   * Project aggregate revision when the settings were appended.
   */
  revision: number;
};

export type SetupLabelResponse = {
  name: string;
  observed_ids: Array<string>;
};

export type SetupStateResponse = {
  group: string;
  id: string;
  name: string;
};

export type StartGitDiscoveryRequest = {
  [key: string]: never;
};

export type StartGitDiscoveryResponse = {
  authorization_url?: string | null;
  discovery: GitDiscoveryResponse;
};

export type StartProjectSetupRequest = {
  [key: string]: never;
};

export type SteerTaskRequest = {
  expected_state: string;
  instruction: string;
};

export type TaskAcceptanceResponse = {
  accepted_revision: number;
  operation_id: string;
  operation_url: string;
};

export type TaskEventResponse = {
  id: string;
  lifecycle_state: string;
  origin: string;
  prior_state?: string | null;
  reason_code: string;
  recorded_at: string;
  revision: number;
  scheduling: TaskSchedulingResponse;
};

export type TaskExecutionResponse = {
  attempt_number: number;
  attempt_type: string;
  created_at: string;
  ended_at?: string | null;
  id: string;
  phase: string;
  settings_revision_id: string;
  started_at?: string | null;
};

export type TaskOperationResponse = {
  accepted_at: string;
  accepted_revision: number;
  error_code?: string | null;
  id: string;
  kind: string;
  settled_at?: string | null;
  state: TaskOperationStatusResponse;
  task_url: string;
};

export type TaskOperationStatusResponse = 'accepted' | 'applied' | 'failed' | 'superseded';

export type TaskPageResponse = {
  items: Array<TaskResponse>;
  next_cursor?: string | null;
};

export type TaskPriorityResponse = 'urgent' | 'high' | 'medium' | 'low' | 'none';

export type TaskResponse = {
  created_at: string;
  id: string;
  lifecycle_state: string;
  plane_sync?: null | TaskSyncResponse;
  priority?: null | TaskPriorityResponse;
  project_id: string;
  revision: number;
  scheduling: TaskSchedulingResponse;
  title?: string | null;
  updated_at: string;
  work_item_id: string;
};

export type TaskResync = {
  reason: string;
};

export type TaskSchedulingResponse = {
  pause_reason?: string | null;
  pause_until?: string | null;
  status: string;
};

export type TaskStateCommandRequest = {
  expected_state: string;
};

export type TaskStreamData = TaskResponse | TaskEventResponse | TaskResync;

export type TaskSyncResponse = {
  diagnostic_code?: string | null;
  disposition: string;
  status: TaskSyncStatusResponse;
};

export type TaskSyncStatusResponse = 'sync_pending' | 'synchronized' | 'sync_failed';

export type TaskTimelineResponse = {
  items: Array<TaskEventResponse>;
  next_cursor?: string | null;
};

export type TransitionRequest = {
  [key: string]: never;
};

export type UserResponse = {
  created_at: string;
  display_name?: string | null;
  github_login: string;
  id: string;
  revision: number;
  state: UserStateDto;
  suspended_at?: string | null;
  updated_at: string;
};

export type UserStateDto = 'active' | 'suspended';

export type VerifiedEmailStatusDto = 'available' | 'missing';

/**
 * Operational project data safe for a Viewer response.
 *
 * This transport type deliberately has no source, repository, provider,
 * credential, prompt, log, attachment, or artifact fields.
 */
export type ViewerProjectResponse = {
  created_at: string;
  display_name: string;
  id: string;
  revision: number;
  state: ProjectLifecycleDto;
};

export type WebhookSetupResponse = {
  callback_url?: string | null;
  /**
   * Always false until M4.2 implements durable ingestion.
   */
  ingestion_available: boolean;
  last_authenticated_at?: string | null;
  replaced_at?: string | null;
  revision: number;
  secret_number?: number | null;
};

export type WorkflowPolicyDto = 'reject' | 'allow';

export type CreatePlaneConnectionRequestWritable = {
  api_key: string;
  display_name: string;
  workspace_slug: string;
};

export type CreateSecretRequestWritable = {
  display_name: string;
  value: SecretValueInputWritable;
};

export type SecretValueInputWritable =
  | {
      kind: 'oci_registry';
      password: string;
      username: string;
    }
  | {
      kind: 'agent_environment';
      value: string;
    };

export type AdminConfigurationData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/admin/configuration';
};

export type AdminConfigurationErrors = {
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminConfigurationError = AdminConfigurationErrors[keyof AdminConfigurationErrors];

export type AdminConfigurationResponses = {
  200: AdminConfigurationResponse;
};

export type AdminConfigurationResponse2 =
  AdminConfigurationResponses[keyof AdminConfigurationResponses];

export type ListAdminOrganizationsData = {
  body?: never;
  path?: never;
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations';
};

export type ListAdminOrganizationsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListAdminOrganizationsError =
  ListAdminOrganizationsErrors[keyof ListAdminOrganizationsErrors];

export type ListAdminOrganizationsResponses = {
  200: OrganizationPageResponse;
};

export type ListAdminOrganizationsResponse =
  ListAdminOrganizationsResponses[keyof ListAdminOrganizationsResponses];

export type CreateOrganizationData = {
  body: CreateOrganizationRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
  };
  path?: never;
  query?: never;
  url: '/api/v1/admin/organizations';
};

export type CreateOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreateOrganizationError = CreateOrganizationErrors[keyof CreateOrganizationErrors];

export type CreateOrganizationResponses = {
  201: OrganizationCreationResponse;
};

export type CreateOrganizationResponse =
  CreateOrganizationResponses[keyof CreateOrganizationResponses];

export type GetAdminOrganizationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}';
};

export type GetAdminOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type GetAdminOrganizationError =
  GetAdminOrganizationErrors[keyof GetAdminOrganizationErrors];

export type GetAdminOrganizationResponses = {
  200: OrganizationResponse;
};

export type GetAdminOrganizationResponse =
  GetAdminOrganizationResponses[keyof GetAdminOrganizationResponses];

export type RenameAdminOrganizationData = {
  body: RenameOrganizationRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}';
};

export type RenameAdminOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RenameAdminOrganizationError =
  RenameAdminOrganizationErrors[keyof RenameAdminOrganizationErrors];

export type RenameAdminOrganizationResponses = {
  200: OrganizationResponse;
};

export type RenameAdminOrganizationResponse =
  RenameAdminOrganizationResponses[keyof RenameAdminOrganizationResponses];

export type AdminListGitConnectionsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/connections/github';
};

export type AdminListGitConnectionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListGitConnectionsError =
  AdminListGitConnectionsErrors[keyof AdminListGitConnectionsErrors];

export type AdminListGitConnectionsResponses = {
  200: GitConnectionPageResponse;
};

export type AdminListGitConnectionsResponse =
  AdminListGitConnectionsResponses[keyof AdminListGitConnectionsResponses];

export type AdminConnectGitInstallationData = {
  body: ConnectGitInstallationRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github';
};

export type AdminConnectGitInstallationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminConnectGitInstallationError =
  AdminConnectGitInstallationErrors[keyof AdminConnectGitInstallationErrors];

export type AdminConnectGitInstallationResponses = {
  202: GitAuthorizationResponse;
};

export type AdminConnectGitInstallationResponse =
  AdminConnectGitInstallationResponses[keyof AdminConnectGitInstallationResponses];

export type AdminStartGitInstallationDiscoveryData = {
  body: StartGitDiscoveryRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/discoveries';
};

export type AdminStartGitInstallationDiscoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminStartGitInstallationDiscoveryError =
  AdminStartGitInstallationDiscoveryErrors[keyof AdminStartGitInstallationDiscoveryErrors];

export type AdminStartGitInstallationDiscoveryResponses = {
  202: StartGitDiscoveryResponse;
};

export type AdminStartGitInstallationDiscoveryResponse =
  AdminStartGitInstallationDiscoveryResponses[keyof AdminStartGitInstallationDiscoveryResponses];

export type AdminReadGitInstallationDiscoveryData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    discovery_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/discoveries/{discovery_id}';
};

export type AdminReadGitInstallationDiscoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadGitInstallationDiscoveryError =
  AdminReadGitInstallationDiscoveryErrors[keyof AdminReadGitInstallationDiscoveryErrors];

export type AdminReadGitInstallationDiscoveryResponses = {
  200: GitDiscoveryResponse;
};

export type AdminReadGitInstallationDiscoveryResponse =
  AdminReadGitInstallationDiscoveryResponses[keyof AdminReadGitInstallationDiscoveryResponses];

export type AdminRemoveGitConnectionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}';
};

export type AdminRemoveGitConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRemoveGitConnectionError =
  AdminRemoveGitConnectionErrors[keyof AdminRemoveGitConnectionErrors];

export type AdminRemoveGitConnectionResponses = {
  204: void;
};

export type AdminRemoveGitConnectionResponse =
  AdminRemoveGitConnectionResponses[keyof AdminRemoveGitConnectionResponses];

export type AdminReadGitConnectionData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}';
};

export type AdminReadGitConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadGitConnectionError =
  AdminReadGitConnectionErrors[keyof AdminReadGitConnectionErrors];

export type AdminReadGitConnectionResponses = {
  200: GitConnectionResponse;
};

export type AdminReadGitConnectionResponse =
  AdminReadGitConnectionResponses[keyof AdminReadGitConnectionResponses];

export type AdminRefreshGitInstallationData = {
  body: RefreshGitInstallationRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/authorizations';
};

export type AdminRefreshGitInstallationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRefreshGitInstallationError =
  AdminRefreshGitInstallationErrors[keyof AdminRefreshGitInstallationErrors];

export type AdminRefreshGitInstallationResponses = {
  202: GitAuthorizationResponse;
};

export type AdminRefreshGitInstallationResponse =
  AdminRefreshGitInstallationResponses[keyof AdminRefreshGitInstallationResponses];

export type AdminRequestGitCheckData = {
  body: GitCheckRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/checks';
};

export type AdminRequestGitCheckErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRequestGitCheckError =
  AdminRequestGitCheckErrors[keyof AdminRequestGitCheckErrors];

export type AdminRequestGitCheckResponses = {
  202: GitOperationResponse;
};

export type AdminRequestGitCheckResponse =
  AdminRequestGitCheckResponses[keyof AdminRequestGitCheckResponses];

export type AdminReadGitOperationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}';
};

export type AdminReadGitOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadGitOperationError =
  AdminReadGitOperationErrors[keyof AdminReadGitOperationErrors];

export type AdminReadGitOperationResponses = {
  200: GitOperationResponse;
};

export type AdminReadGitOperationResponse =
  AdminReadGitOperationResponses[keyof AdminReadGitOperationResponses];

export type AdminListGitRepositoriesData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/connections/github/{connection_id}/repositories';
};

export type AdminListGitRepositoriesErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListGitRepositoriesError =
  AdminListGitRepositoriesErrors[keyof AdminListGitRepositoriesErrors];

export type AdminListGitRepositoriesResponses = {
  200: GitRepositoryPageResponse;
};

export type AdminListGitRepositoriesResponse =
  AdminListGitRepositoriesResponses[keyof AdminListGitRepositoriesResponses];

export type AdminListPlaneConnectionsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane';
};

export type AdminListPlaneConnectionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListPlaneConnectionsError =
  AdminListPlaneConnectionsErrors[keyof AdminListPlaneConnectionsErrors];

export type AdminListPlaneConnectionsResponses = {
  200: PlaneConnectionPageResponse;
};

export type AdminListPlaneConnectionsResponse =
  AdminListPlaneConnectionsResponses[keyof AdminListPlaneConnectionsResponses];

export type AdminCreatePlaneConnectionData = {
  body: CreatePlaneConnectionRequestWritable;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane';
};

export type AdminCreatePlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminCreatePlaneConnectionError =
  AdminCreatePlaneConnectionErrors[keyof AdminCreatePlaneConnectionErrors];

export type AdminCreatePlaneConnectionResponses = {
  201: PlaneConnectionResponse;
};

export type AdminCreatePlaneConnectionResponse =
  AdminCreatePlaneConnectionResponses[keyof AdminCreatePlaneConnectionResponses];

export type AdminRemovePlaneConnectionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}';
};

export type AdminRemovePlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRemovePlaneConnectionError =
  AdminRemovePlaneConnectionErrors[keyof AdminRemovePlaneConnectionErrors];

export type AdminRemovePlaneConnectionResponses = {
  204: void;
};

export type AdminRemovePlaneConnectionResponse =
  AdminRemovePlaneConnectionResponses[keyof AdminRemovePlaneConnectionResponses];

export type AdminReadPlaneConnectionData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}';
};

export type AdminReadPlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadPlaneConnectionError =
  AdminReadPlaneConnectionErrors[keyof AdminReadPlaneConnectionErrors];

export type AdminReadPlaneConnectionResponses = {
  200: PlaneConnectionResponse;
};

export type AdminReadPlaneConnectionResponse =
  AdminReadPlaneConnectionResponses[keyof AdminReadPlaneConnectionResponses];

export type AdminRequestPlaneOperationData = {
  body: RequestPlaneOperationRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations';
};

export type AdminRequestPlaneOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRequestPlaneOperationError =
  AdminRequestPlaneOperationErrors[keyof AdminRequestPlaneOperationErrors];

export type AdminRequestPlaneOperationResponses = {
  202: PlaneOperationResponse;
};

export type AdminRequestPlaneOperationResponse =
  AdminRequestPlaneOperationResponses[keyof AdminRequestPlaneOperationResponses];

export type AdminReadPlaneOperationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}';
};

export type AdminReadPlaneOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadPlaneOperationError =
  AdminReadPlaneOperationErrors[keyof AdminReadPlaneOperationErrors];

export type AdminReadPlaneOperationResponses = {
  200: PlaneOperationResponse;
};

export type AdminReadPlaneOperationResponse =
  AdminReadPlaneOperationResponses[keyof AdminReadPlaneOperationResponses];

export type AdminRemoveCodexCredentialData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex';
};

export type AdminRemoveCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRemoveCodexCredentialError =
  AdminRemoveCodexCredentialErrors[keyof AdminRemoveCodexCredentialErrors];

export type AdminRemoveCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type AdminRemoveCodexCredentialResponse =
  AdminRemoveCodexCredentialResponses[keyof AdminRemoveCodexCredentialResponses];

export type AdminReadCodexCredentialData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex';
};

export type AdminReadCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadCodexCredentialError =
  AdminReadCodexCredentialErrors[keyof AdminReadCodexCredentialErrors];

export type AdminReadCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type AdminReadCodexCredentialResponse =
  AdminReadCodexCredentialResponses[keyof AdminReadCodexCredentialResponses];

export type AdminConnectCodexApiKeyData = {
  body: CodexApiKeyRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex';
};

export type AdminConnectCodexApiKeyErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminConnectCodexApiKeyError =
  AdminConnectCodexApiKeyErrors[keyof AdminConnectCodexApiKeyErrors];

export type AdminConnectCodexApiKeyResponses = {
  200: CodexCredentialResponse;
};

export type AdminConnectCodexApiKeyResponse =
  AdminConnectCodexApiKeyResponses[keyof AdminConnectCodexApiKeyResponses];

export type AdminLatestCodexDeviceAttemptData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts';
};

export type AdminLatestCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminLatestCodexDeviceAttemptError =
  AdminLatestCodexDeviceAttemptErrors[keyof AdminLatestCodexDeviceAttemptErrors];

export type AdminLatestCodexDeviceAttemptResponses = {
  200: null | CodexDeviceAttemptResponse;
};

export type AdminLatestCodexDeviceAttemptResponse =
  AdminLatestCodexDeviceAttemptResponses[keyof AdminLatestCodexDeviceAttemptResponses];

export type AdminStartCodexDeviceAttemptData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'Idempotency-Key': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts';
};

export type AdminStartCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminStartCodexDeviceAttemptError =
  AdminStartCodexDeviceAttemptErrors[keyof AdminStartCodexDeviceAttemptErrors];

export type AdminStartCodexDeviceAttemptResponses = {
  202: CodexDeviceAttemptResponse;
};

export type AdminStartCodexDeviceAttemptResponse =
  AdminStartCodexDeviceAttemptResponses[keyof AdminStartCodexDeviceAttemptResponses];

export type AdminReadCodexDeviceAttemptData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    attempt_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}';
};

export type AdminReadCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadCodexDeviceAttemptError =
  AdminReadCodexDeviceAttemptErrors[keyof AdminReadCodexDeviceAttemptErrors];

export type AdminReadCodexDeviceAttemptResponses = {
  200: CodexDeviceAttemptResponse;
};

export type AdminReadCodexDeviceAttemptResponse =
  AdminReadCodexDeviceAttemptResponses[keyof AdminReadCodexDeviceAttemptResponses];

export type AdminTestCodexCredentialData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/credentials/codex/test';
};

export type AdminTestCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminTestCodexCredentialError =
  AdminTestCodexCredentialErrors[keyof AdminTestCodexCredentialErrors];

export type AdminTestCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type AdminTestCodexCredentialResponse =
  AdminTestCodexCredentialResponses[keyof AdminTestCodexCredentialResponses];

export type ListAdminMembersData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/members';
};

export type ListAdminMembersErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListAdminMembersError = ListAdminMembersErrors[keyof ListAdminMembersErrors];

export type ListAdminMembersResponses = {
  200: AdminMembershipPageResponse;
};

export type ListAdminMembersResponse = ListAdminMembersResponses[keyof ListAdminMembersResponses];

export type AddAdminMemberData = {
  body: AddMembershipRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/members';
};

export type AddAdminMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AddAdminMemberError = AddAdminMemberErrors[keyof AddAdminMemberErrors];

export type AddAdminMemberResponses = {
  201: AdminMembershipResponse;
};

export type AddAdminMemberResponse = AddAdminMemberResponses[keyof AddAdminMemberResponses];

export type RemoveAdminMemberData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    membership_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/members/{membership_id}';
};

export type RemoveAdminMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveAdminMemberError = RemoveAdminMemberErrors[keyof RemoveAdminMemberErrors];

export type RemoveAdminMemberResponses = {
  204: void;
};

export type RemoveAdminMemberResponse =
  RemoveAdminMemberResponses[keyof RemoveAdminMemberResponses];

export type ChangeAdminMemberData = {
  body: ChangeMembershipRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    membership_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/members/{membership_id}';
};

export type ChangeAdminMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ChangeAdminMemberError = ChangeAdminMemberErrors[keyof ChangeAdminMemberErrors];

export type ChangeAdminMemberResponses = {
  200: AdminMembershipResponse;
};

export type ChangeAdminMemberResponse =
  ChangeAdminMemberResponses[keyof ChangeAdminMemberResponses];

export type AdminListProjectsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/projects';
};

export type AdminListProjectsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListProjectsError = AdminListProjectsErrors[keyof AdminListProjectsErrors];

export type AdminListProjectsResponses = {
  200: ProjectPageResponse;
};

export type AdminListProjectsResponse =
  AdminListProjectsResponses[keyof AdminListProjectsResponses];

export type AdminCreateProjectData = {
  body: CreateProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects';
};

export type AdminCreateProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminCreateProjectError = AdminCreateProjectErrors[keyof AdminCreateProjectErrors];

export type AdminCreateProjectResponses = {
  201: ProjectSummaryResponse;
};

export type AdminCreateProjectResponse =
  AdminCreateProjectResponses[keyof AdminCreateProjectResponses];

export type AdminDeleteProjectData = {
  body: DeleteProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}';
};

export type AdminDeleteProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminDeleteProjectError = AdminDeleteProjectErrors[keyof AdminDeleteProjectErrors];

export type AdminDeleteProjectResponses = {
  200: RecoverableProjectResponse;
};

export type AdminDeleteProjectResponse =
  AdminDeleteProjectResponses[keyof AdminDeleteProjectResponses];

export type AdminReadProjectConfigurationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}';
};

export type AdminReadProjectConfigurationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadProjectConfigurationError =
  AdminReadProjectConfigurationErrors[keyof AdminReadProjectConfigurationErrors];

export type AdminReadProjectConfigurationResponses = {
  200: ProjectConfigurationResponse;
};

export type AdminReadProjectConfigurationResponse =
  AdminReadProjectConfigurationResponses[keyof AdminReadProjectConfigurationResponses];

export type AdminEditProjectConfigurationData = {
  body: EditProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}';
};

export type AdminEditProjectConfigurationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminEditProjectConfigurationError =
  AdminEditProjectConfigurationErrors[keyof AdminEditProjectConfigurationErrors];

export type AdminEditProjectConfigurationResponses = {
  200: ProjectConfigurationResponse;
};

export type AdminEditProjectConfigurationResponse =
  AdminEditProjectConfigurationResponses[keyof AdminEditProjectConfigurationResponses];

export type AdminListProjectProviderChoicesData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query: {
    provider: ProjectChoiceProvider;
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/provider-choices';
};

export type AdminListProjectProviderChoicesErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListProjectProviderChoicesError =
  AdminListProjectProviderChoicesErrors[keyof AdminListProjectProviderChoicesErrors];

export type AdminListProjectProviderChoicesResponses = {
  200: ProjectProviderChoicePageResponse;
};

export type AdminListProjectProviderChoicesResponse =
  AdminListProjectProviderChoicesResponses[keyof AdminListProjectProviderChoicesResponses];

export type AdminReadProjectRecoveryData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/recovery';
};

export type AdminReadProjectRecoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadProjectRecoveryError =
  AdminReadProjectRecoveryErrors[keyof AdminReadProjectRecoveryErrors];

export type AdminReadProjectRecoveryResponses = {
  200: RecoverableProjectResponse;
};

export type AdminReadProjectRecoveryResponse =
  AdminReadProjectRecoveryResponses[keyof AdminReadProjectRecoveryResponses];

export type AdminRestoreProjectData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/restore';
};

export type AdminRestoreProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRestoreProjectError = AdminRestoreProjectErrors[keyof AdminRestoreProjectErrors];

export type AdminRestoreProjectResponses = {
  200: ProjectSummaryResponse;
};

export type AdminRestoreProjectResponse =
  AdminRestoreProjectResponses[keyof AdminRestoreProjectResponses];

export type ListAdminProjectRolesData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles';
};

export type ListAdminProjectRolesErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListAdminProjectRolesError =
  ListAdminProjectRolesErrors[keyof ListAdminProjectRolesErrors];

export type ListAdminProjectRolesResponses = {
  200: ProjectRoleAssignmentPageResponse;
};

export type ListAdminProjectRolesResponse =
  ListAdminProjectRolesResponses[keyof ListAdminProjectRolesResponses];

export type AddAdminProjectRoleData = {
  body: AddProjectRoleRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles';
};

export type AddAdminProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AddAdminProjectRoleError = AddAdminProjectRoleErrors[keyof AddAdminProjectRoleErrors];

export type AddAdminProjectRoleResponses = {
  201: ProjectRoleAssignmentResponse;
};

export type AddAdminProjectRoleResponse =
  AddAdminProjectRoleResponses[keyof AddAdminProjectRoleResponses];

export type RemoveAdminProjectRoleData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
    assignment_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}';
};

export type RemoveAdminProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveAdminProjectRoleError =
  RemoveAdminProjectRoleErrors[keyof RemoveAdminProjectRoleErrors];

export type RemoveAdminProjectRoleResponses = {
  204: void;
};

export type RemoveAdminProjectRoleResponse =
  RemoveAdminProjectRoleResponses[keyof RemoveAdminProjectRoleResponses];

export type ChangeAdminProjectRoleData = {
  body: ChangeProjectRoleRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
    assignment_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/roles/{assignment_id}';
};

export type ChangeAdminProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ChangeAdminProjectRoleError =
  ChangeAdminProjectRoleErrors[keyof ChangeAdminProjectRoleErrors];

export type ChangeAdminProjectRoleResponses = {
  200: ProjectRoleAssignmentResponse;
};

export type ChangeAdminProjectRoleResponse =
  ChangeAdminProjectRoleResponses[keyof ChangeAdminProjectRoleResponses];

export type AdminListProjectSecretGrantsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants';
};

export type AdminListProjectSecretGrantsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListProjectSecretGrantsError =
  AdminListProjectSecretGrantsErrors[keyof AdminListProjectSecretGrantsErrors];

export type AdminListProjectSecretGrantsResponses = {
  200: SecretPageProjectSecretGrantResponse;
};

export type AdminListProjectSecretGrantsResponse =
  AdminListProjectSecretGrantsResponses[keyof AdminListProjectSecretGrantsResponses];

export type AdminCreateProjectSecretGrantData = {
  body: CreateSecretGrantRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants';
};

export type AdminCreateProjectSecretGrantErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminCreateProjectSecretGrantError =
  AdminCreateProjectSecretGrantErrors[keyof AdminCreateProjectSecretGrantErrors];

export type AdminCreateProjectSecretGrantResponses = {
  201: ProjectSecretGrantResponse;
};

export type AdminCreateProjectSecretGrantResponse =
  AdminCreateProjectSecretGrantResponses[keyof AdminCreateProjectSecretGrantResponses];

export type AdminRevokeProjectSecretGrantData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
    grant_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}';
};

export type AdminRevokeProjectSecretGrantErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRevokeProjectSecretGrantError =
  AdminRevokeProjectSecretGrantErrors[keyof AdminRevokeProjectSecretGrantErrors];

export type AdminRevokeProjectSecretGrantResponses = {
  204: void;
};

export type AdminRevokeProjectSecretGrantResponse =
  AdminRevokeProjectSecretGrantResponses[keyof AdminRevokeProjectSecretGrantResponses];

export type AdminReadProjectSettingsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings';
};

export type AdminReadProjectSettingsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadProjectSettingsError =
  AdminReadProjectSettingsErrors[keyof AdminReadProjectSettingsErrors];

export type AdminReadProjectSettingsResponses = {
  200: CurrentSettingsResponse;
};

export type AdminReadProjectSettingsResponse =
  AdminReadProjectSettingsResponses[keyof AdminReadProjectSettingsResponses];

export type AdminReplaceProjectSettingsData = {
  body: ReplaceSettingsRequest;
  headers: {
    /**
     * Required strong project aggregate ETag
     */
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings';
};

export type AdminReplaceProjectSettingsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReplaceProjectSettingsError =
  AdminReplaceProjectSettingsErrors[keyof AdminReplaceProjectSettingsErrors];

export type AdminReplaceProjectSettingsResponses = {
  200: SettingsRevisionResponse;
};

export type AdminReplaceProjectSettingsResponse =
  AdminReplaceProjectSettingsResponses[keyof AdminReplaceProjectSettingsResponses];

export type AdminProjectSettingsHistoryData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/settings/history';
};

export type AdminProjectSettingsHistoryErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminProjectSettingsHistoryError =
  AdminProjectSettingsHistoryErrors[keyof AdminProjectSettingsHistoryErrors];

export type AdminProjectSettingsHistoryResponses = {
  200: SettingsHistoryResponse;
};

export type AdminProjectSettingsHistoryResponse =
  AdminProjectSettingsHistoryResponses[keyof AdminProjectSettingsHistoryResponses];

export type AdminReadProjectSetupData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup';
};

export type AdminReadProjectSetupErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadProjectSetupError =
  AdminReadProjectSetupErrors[keyof AdminReadProjectSetupErrors];

export type AdminReadProjectSetupResponses = {
  200: ProjectSetupResponse;
};

export type AdminReadProjectSetupResponse =
  AdminReadProjectSetupResponses[keyof AdminReadProjectSetupResponses];

export type AdminStartProjectSetupData = {
  body: StartProjectSetupRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations';
};

export type AdminStartProjectSetupErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminStartProjectSetupError =
  AdminStartProjectSetupErrors[keyof AdminStartProjectSetupErrors];

export type AdminStartProjectSetupResponses = {
  202: ProjectSetupOperationResponse;
};

export type AdminStartProjectSetupResponse =
  AdminStartProjectSetupResponses[keyof AdminStartProjectSetupResponses];

export type AdminReadProjectSetupOperationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}';
};

export type AdminReadProjectSetupOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReadProjectSetupOperationError =
  AdminReadProjectSetupOperationErrors[keyof AdminReadProjectSetupOperationErrors];

export type AdminReadProjectSetupOperationResponses = {
  200: ProjectSetupOperationResponse;
};

export type AdminReadProjectSetupOperationResponse =
  AdminReadProjectSetupOperationResponses[keyof AdminReadProjectSetupOperationResponses];

export type AdminReplaceProjectWebhookData = {
  body: ReplaceProjectWebhookRequest;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/setup/webhook';
};

export type AdminReplaceProjectWebhookErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReplaceProjectWebhookError =
  AdminReplaceProjectWebhookErrors[keyof AdminReplaceProjectWebhookErrors];

export type AdminReplaceProjectWebhookResponses = {
  200: WebhookSetupResponse;
};

export type AdminReplaceProjectWebhookResponse =
  AdminReplaceProjectWebhookResponses[keyof AdminReplaceProjectWebhookResponses];

export type AdminChangeProjectStateData = {
  body: ChangeProjectStateRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/projects/{project_id}/state';
};

export type AdminChangeProjectStateErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminChangeProjectStateError =
  AdminChangeProjectStateErrors[keyof AdminChangeProjectStateErrors];

export type AdminChangeProjectStateResponses = {
  200: ProjectSummaryResponse;
};

export type AdminChangeProjectStateResponse =
  AdminChangeProjectStateResponses[keyof AdminChangeProjectStateResponses];

export type ReactivateOrganizationData = {
  body: TransitionRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/reactivate';
};

export type ReactivateOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReactivateOrganizationError =
  ReactivateOrganizationErrors[keyof ReactivateOrganizationErrors];

export type ReactivateOrganizationResponses = {
  200: OrganizationResponse;
};

export type ReactivateOrganizationResponse =
  ReactivateOrganizationResponses[keyof ReactivateOrganizationResponses];

export type AdminListOrganizationSecretsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/secrets';
};

export type AdminListOrganizationSecretsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListOrganizationSecretsError =
  AdminListOrganizationSecretsErrors[keyof AdminListOrganizationSecretsErrors];

export type AdminListOrganizationSecretsResponses = {
  200: SecretPageOrganizationSecretResponse;
};

export type AdminListOrganizationSecretsResponse =
  AdminListOrganizationSecretsResponses[keyof AdminListOrganizationSecretsResponses];

export type AdminCreateOrganizationSecretData = {
  body: CreateSecretRequestWritable;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/secrets';
};

export type AdminCreateOrganizationSecretErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminCreateOrganizationSecretError =
  AdminCreateOrganizationSecretErrors[keyof AdminCreateOrganizationSecretErrors];

export type AdminCreateOrganizationSecretResponses = {
  201: OrganizationSecretResponse;
};

export type AdminCreateOrganizationSecretResponse =
  AdminCreateOrganizationSecretResponses[keyof AdminCreateOrganizationSecretResponses];

export type AdminRemoveOrganizationSecretData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}';
};

export type AdminRemoveOrganizationSecretErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRemoveOrganizationSecretError =
  AdminRemoveOrganizationSecretErrors[keyof AdminRemoveOrganizationSecretErrors];

export type AdminRemoveOrganizationSecretResponses = {
  200: OrganizationSecretResponse;
};

export type AdminRemoveOrganizationSecretResponse =
  AdminRemoveOrganizationSecretResponses[keyof AdminRemoveOrganizationSecretResponses];

export type AdminReplaceOrganizationSecretValueData = {
  body: SecretValueInputWritable;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}';
};

export type AdminReplaceOrganizationSecretValueErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminReplaceOrganizationSecretValueError =
  AdminReplaceOrganizationSecretValueErrors[keyof AdminReplaceOrganizationSecretValueErrors];

export type AdminReplaceOrganizationSecretValueResponses = {
  200: OrganizationSecretResponse;
};

export type AdminReplaceOrganizationSecretValueResponse =
  AdminReplaceOrganizationSecretValueResponses[keyof AdminReplaceOrganizationSecretValueResponses];

export type AdminListOrganizationSecretVersionsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions';
};

export type AdminListOrganizationSecretVersionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminListOrganizationSecretVersionsError =
  AdminListOrganizationSecretVersionsErrors[keyof AdminListOrganizationSecretVersionsErrors];

export type AdminListOrganizationSecretVersionsResponses = {
  200: SecretPageSecretVersionResponse;
};

export type AdminListOrganizationSecretVersionsResponse =
  AdminListOrganizationSecretVersionsResponses[keyof AdminListOrganizationSecretVersionsResponses];

export type AdminRevokeOrganizationSecretVersionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
    version_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}';
};

export type AdminRevokeOrganizationSecretVersionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminRevokeOrganizationSecretVersionError =
  AdminRevokeOrganizationSecretVersionErrors[keyof AdminRevokeOrganizationSecretVersionErrors];

export type AdminRevokeOrganizationSecretVersionResponses = {
  200: OrganizationSecretResponse;
};

export type AdminRevokeOrganizationSecretVersionResponse =
  AdminRevokeOrganizationSecretVersionResponses[keyof AdminRevokeOrganizationSecretVersionResponses];

export type AdminTestRegistryCredentialData = {
  body: RegistryCredentialTestRequest;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
    version_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test';
};

export type AdminTestRegistryCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AdminTestRegistryCredentialError =
  AdminTestRegistryCredentialErrors[keyof AdminTestRegistryCredentialErrors];

export type AdminTestRegistryCredentialResponses = {
  200: RegistryCredentialTestResponse;
};

export type AdminTestRegistryCredentialResponse =
  AdminTestRegistryCredentialResponses[keyof AdminTestRegistryCredentialResponses];

export type SuspendOrganizationData = {
  body: TransitionRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/suspend';
};

export type SuspendOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type SuspendOrganizationError = SuspendOrganizationErrors[keyof SuspendOrganizationErrors];

export type SuspendOrganizationResponses = {
  200: OrganizationResponse;
};

export type SuspendOrganizationResponse =
  SuspendOrganizationResponses[keyof SuspendOrganizationResponses];

export type ListAdminTasksData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
  };
  query?: {
    project_id?: string;
    lifecycle_state?: string;
    author?: string;
    search?: string;
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/tasks';
};

export type ListAdminTasksErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ListAdminTasksError = ListAdminTasksErrors[keyof ListAdminTasksErrors];

export type ListAdminTasksResponses = {
  200: TaskPageResponse;
};

export type ListAdminTasksResponse = ListAdminTasksResponses[keyof ListAdminTasksResponses];

export type GetAdminTaskData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}';
};

export type GetAdminTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type GetAdminTaskError = GetAdminTaskErrors[keyof GetAdminTaskErrors];

export type GetAdminTaskResponses = {
  200: DeveloperTaskResponse;
};

export type GetAdminTaskResponse = GetAdminTaskResponses[keyof GetAdminTaskResponses];

export type AdminCancelTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/cancel';
};

export type AdminCancelTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminCancelTaskError = AdminCancelTaskErrors[keyof AdminCancelTaskErrors];

export type AdminCancelTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminCancelTaskResponse = AdminCancelTaskResponses[keyof AdminCancelTaskResponses];

export type AdminContinueTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/continue';
};

export type AdminContinueTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminContinueTaskError = AdminContinueTaskErrors[keyof AdminContinueTaskErrors];

export type AdminContinueTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminContinueTaskResponse =
  AdminContinueTaskResponses[keyof AdminContinueTaskResponses];

export type AdminRequestTaskMergeData = {
  body: MergeTaskRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/merge';
};

export type AdminRequestTaskMergeErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminRequestTaskMergeError =
  AdminRequestTaskMergeErrors[keyof AdminRequestTaskMergeErrors];

export type AdminRequestTaskMergeResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminRequestTaskMergeResponse =
  AdminRequestTaskMergeResponses[keyof AdminRequestTaskMergeResponses];

export type AdminRestartTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/restart';
};

export type AdminRestartTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminRestartTaskError = AdminRestartTaskErrors[keyof AdminRestartTaskErrors];

export type AdminRestartTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminRestartTaskResponse = AdminRestartTaskResponses[keyof AdminRestartTaskResponses];

export type AdminRetryTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/retry';
};

export type AdminRetryTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminRetryTaskError = AdminRetryTaskErrors[keyof AdminRetryTaskErrors];

export type AdminRetryTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminRetryTaskResponse = AdminRetryTaskResponses[keyof AdminRetryTaskResponses];

export type AdminStartTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/start';
};

export type AdminStartTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminStartTaskError = AdminStartTaskErrors[keyof AdminStartTaskErrors];

export type AdminStartTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminStartTaskResponse = AdminStartTaskResponses[keyof AdminStartTaskResponses];

export type AdminSteerTaskData = {
  body: SteerTaskRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/commands/steer';
};

export type AdminSteerTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminSteerTaskError = AdminSteerTaskErrors[keyof AdminSteerTaskErrors];

export type AdminSteerTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type AdminSteerTaskResponse = AdminSteerTaskResponses[keyof AdminSteerTaskResponses];

export type ListAdminTaskEventsData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/events';
};

export type ListAdminTaskEventsErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ListAdminTaskEventsError = ListAdminTaskEventsErrors[keyof ListAdminTaskEventsErrors];

export type ListAdminTaskEventsResponses = {
  200: DeveloperTaskTimelineResponse;
};

export type ListAdminTaskEventsResponse =
  ListAdminTaskEventsResponses[keyof ListAdminTaskEventsResponses];

export type AdminGetTaskOperationData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}';
};

export type AdminGetTaskOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type AdminGetTaskOperationError =
  AdminGetTaskOperationErrors[keyof AdminGetTaskOperationErrors];

export type AdminGetTaskOperationResponses = {
  200: TaskOperationResponse;
};

export type AdminGetTaskOperationResponse =
  AdminGetTaskOperationResponses[keyof AdminGetTaskOperationResponses];

export type StreamAdminTaskEventsData = {
  body?: never;
  headers: {
    'Last-Event-ID'?: string | null;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/admin/organizations/{organization_id}/tasks/{task_id}/stream';
};

export type StreamAdminTaskEventsErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type StreamAdminTaskEventsError =
  StreamAdminTaskEventsErrors[keyof StreamAdminTaskEventsErrors];

export type StreamAdminTaskEventsResponses = {
  200: DeveloperTaskStreamData;
};

export type StreamAdminTaskEventsResponse =
  StreamAdminTaskEventsResponses[keyof StreamAdminTaskEventsResponses];

export type GetAdminUserData = {
  body?: never;
  headers: {
    'X-Linex-Admin-Reason': string;
  };
  path: {
    user_id: string;
  };
  query?: never;
  url: '/api/v1/admin/users/{user_id}';
};

export type GetAdminUserErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type GetAdminUserError = GetAdminUserErrors[keyof GetAdminUserErrors];

export type GetAdminUserResponses = {
  200: UserResponse;
};

export type GetAdminUserResponse = GetAdminUserResponses[keyof GetAdminUserResponses];

export type ReactivateUserData = {
  body: TransitionRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    user_id: string;
  };
  query?: never;
  url: '/api/v1/admin/users/{user_id}/reactivate';
};

export type ReactivateUserErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReactivateUserError = ReactivateUserErrors[keyof ReactivateUserErrors];

export type ReactivateUserResponses = {
  200: UserResponse;
};

export type ReactivateUserResponse = ReactivateUserResponses[keyof ReactivateUserResponses];

export type SuspendUserData = {
  body: TransitionRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'X-Linex-Admin-Reason': string;
  };
  path: {
    user_id: string;
  };
  query?: never;
  url: '/api/v1/admin/users/{user_id}/suspend';
};

export type SuspendUserErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type SuspendUserError = SuspendUserErrors[keyof SuspendUserErrors];

export type SuspendUserResponses = {
  200: UserResponse;
};

export type SuspendUserResponse = SuspendUserResponses[keyof SuspendUserResponses];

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

export type GitInstallationCallbackData = {
  body?: never;
  path?: never;
  query?: never;
  url: '/api/v1/connections/github/callback';
};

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

export type ListCurrentOrganizationsData = {
  body?: never;
  path?: never;
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/me/organizations';
};

export type ListCurrentOrganizationsErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListCurrentOrganizationsError =
  ListCurrentOrganizationsErrors[keyof ListCurrentOrganizationsErrors];

export type ListCurrentOrganizationsResponses = {
  200: CurrentOrganizationPageResponse;
};

export type ListCurrentOrganizationsResponse =
  ListCurrentOrganizationsResponses[keyof ListCurrentOrganizationsResponses];

export type GetOrganizationData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}';
};

export type GetOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type GetOrganizationError = GetOrganizationErrors[keyof GetOrganizationErrors];

export type GetOrganizationResponses = {
  200: OrganizationResponse;
};

export type GetOrganizationResponse = GetOrganizationResponses[keyof GetOrganizationResponses];

export type RenameOrganizationData = {
  body: RenameOrganizationRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}';
};

export type RenameOrganizationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RenameOrganizationError = RenameOrganizationErrors[keyof RenameOrganizationErrors];

export type RenameOrganizationResponses = {
  200: OrganizationResponse;
};

export type RenameOrganizationResponse =
  RenameOrganizationResponses[keyof RenameOrganizationResponses];

export type ListGitConnectionsData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/connections/github';
};

export type ListGitConnectionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListGitConnectionsError = ListGitConnectionsErrors[keyof ListGitConnectionsErrors];

export type ListGitConnectionsResponses = {
  200: GitConnectionPageResponse;
};

export type ListGitConnectionsResponse =
  ListGitConnectionsResponses[keyof ListGitConnectionsResponses];

export type ConnectGitInstallationData = {
  body: ConnectGitInstallationRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github';
};

export type ConnectGitInstallationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ConnectGitInstallationError =
  ConnectGitInstallationErrors[keyof ConnectGitInstallationErrors];

export type ConnectGitInstallationResponses = {
  202: GitAuthorizationResponse;
};

export type ConnectGitInstallationResponse =
  ConnectGitInstallationResponses[keyof ConnectGitInstallationResponses];

export type StartGitInstallationDiscoveryData = {
  body: StartGitDiscoveryRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/discoveries';
};

export type StartGitInstallationDiscoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type StartGitInstallationDiscoveryError =
  StartGitInstallationDiscoveryErrors[keyof StartGitInstallationDiscoveryErrors];

export type StartGitInstallationDiscoveryResponses = {
  202: StartGitDiscoveryResponse;
};

export type StartGitInstallationDiscoveryResponse =
  StartGitInstallationDiscoveryResponses[keyof StartGitInstallationDiscoveryResponses];

export type ReadGitInstallationDiscoveryData = {
  body?: never;
  path: {
    organization_id: string;
    discovery_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/connections/github/discoveries/{discovery_id}';
};

export type ReadGitInstallationDiscoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadGitInstallationDiscoveryError =
  ReadGitInstallationDiscoveryErrors[keyof ReadGitInstallationDiscoveryErrors];

export type ReadGitInstallationDiscoveryResponses = {
  200: GitDiscoveryResponse;
};

export type ReadGitInstallationDiscoveryResponse =
  ReadGitInstallationDiscoveryResponses[keyof ReadGitInstallationDiscoveryResponses];

export type RemoveGitConnectionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}';
};

export type RemoveGitConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveGitConnectionError = RemoveGitConnectionErrors[keyof RemoveGitConnectionErrors];

export type RemoveGitConnectionResponses = {
  204: void;
};

export type RemoveGitConnectionResponse =
  RemoveGitConnectionResponses[keyof RemoveGitConnectionResponses];

export type ReadGitConnectionData = {
  body?: never;
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}';
};

export type ReadGitConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadGitConnectionError = ReadGitConnectionErrors[keyof ReadGitConnectionErrors];

export type ReadGitConnectionResponses = {
  200: GitConnectionResponse;
};

export type ReadGitConnectionResponse =
  ReadGitConnectionResponses[keyof ReadGitConnectionResponses];

export type RefreshGitInstallationData = {
  body: RefreshGitInstallationRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/authorizations';
};

export type RefreshGitInstallationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RefreshGitInstallationError =
  RefreshGitInstallationErrors[keyof RefreshGitInstallationErrors];

export type RefreshGitInstallationResponses = {
  202: GitAuthorizationResponse;
};

export type RefreshGitInstallationResponse =
  RefreshGitInstallationResponses[keyof RefreshGitInstallationResponses];

export type RequestGitCheckData = {
  body: GitCheckRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/checks';
};

export type RequestGitCheckErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RequestGitCheckError = RequestGitCheckErrors[keyof RequestGitCheckErrors];

export type RequestGitCheckResponses = {
  202: GitOperationResponse;
};

export type RequestGitCheckResponse = RequestGitCheckResponses[keyof RequestGitCheckResponses];

export type ReadGitOperationData = {
  body?: never;
  path: {
    organization_id: string;
    connection_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/operations/{operation_id}';
};

export type ReadGitOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadGitOperationError = ReadGitOperationErrors[keyof ReadGitOperationErrors];

export type ReadGitOperationResponses = {
  200: GitOperationResponse;
};

export type ReadGitOperationResponse = ReadGitOperationResponses[keyof ReadGitOperationResponses];

export type ListGitRepositoriesData = {
  body?: never;
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/connections/github/{connection_id}/repositories';
};

export type ListGitRepositoriesErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListGitRepositoriesError = ListGitRepositoriesErrors[keyof ListGitRepositoriesErrors];

export type ListGitRepositoriesResponses = {
  200: GitRepositoryPageResponse;
};

export type ListGitRepositoriesResponse =
  ListGitRepositoriesResponses[keyof ListGitRepositoriesResponses];

export type ListPlaneConnectionsData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/connections/plane';
};

export type ListPlaneConnectionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListPlaneConnectionsError =
  ListPlaneConnectionsErrors[keyof ListPlaneConnectionsErrors];

export type ListPlaneConnectionsResponses = {
  200: PlaneConnectionPageResponse;
};

export type ListPlaneConnectionsResponse =
  ListPlaneConnectionsResponses[keyof ListPlaneConnectionsResponses];

export type CreatePlaneConnectionData = {
  body: CreatePlaneConnectionRequestWritable;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/plane';
};

export type CreatePlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreatePlaneConnectionError =
  CreatePlaneConnectionErrors[keyof CreatePlaneConnectionErrors];

export type CreatePlaneConnectionResponses = {
  201: PlaneConnectionResponse;
};

export type CreatePlaneConnectionResponse =
  CreatePlaneConnectionResponses[keyof CreatePlaneConnectionResponses];

export type RemovePlaneConnectionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}';
};

export type RemovePlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemovePlaneConnectionError =
  RemovePlaneConnectionErrors[keyof RemovePlaneConnectionErrors];

export type RemovePlaneConnectionResponses = {
  204: void;
};

export type RemovePlaneConnectionResponse =
  RemovePlaneConnectionResponses[keyof RemovePlaneConnectionResponses];

export type ReadPlaneConnectionData = {
  body?: never;
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}';
};

export type ReadPlaneConnectionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadPlaneConnectionError = ReadPlaneConnectionErrors[keyof ReadPlaneConnectionErrors];

export type ReadPlaneConnectionResponses = {
  200: PlaneConnectionResponse;
};

export type ReadPlaneConnectionResponse =
  ReadPlaneConnectionResponses[keyof ReadPlaneConnectionResponses];

export type RequestPlaneOperationData = {
  body: RequestPlaneOperationRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    connection_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations';
};

export type RequestPlaneOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RequestPlaneOperationError =
  RequestPlaneOperationErrors[keyof RequestPlaneOperationErrors];

export type RequestPlaneOperationResponses = {
  202: PlaneOperationResponse;
};

export type RequestPlaneOperationResponse =
  RequestPlaneOperationResponses[keyof RequestPlaneOperationResponses];

export type ReadPlaneOperationData = {
  body?: never;
  path: {
    organization_id: string;
    connection_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/connections/plane/{connection_id}/operations/{operation_id}';
};

export type ReadPlaneOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadPlaneOperationError = ReadPlaneOperationErrors[keyof ReadPlaneOperationErrors];

export type ReadPlaneOperationResponses = {
  200: PlaneOperationResponse;
};

export type ReadPlaneOperationResponse =
  ReadPlaneOperationResponses[keyof ReadPlaneOperationResponses];

export type RemoveCodexCredentialData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex';
};

export type RemoveCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveCodexCredentialError =
  RemoveCodexCredentialErrors[keyof RemoveCodexCredentialErrors];

export type RemoveCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type RemoveCodexCredentialResponse =
  RemoveCodexCredentialResponses[keyof RemoveCodexCredentialResponses];

export type ReadCodexCredentialData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex';
};

export type ReadCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadCodexCredentialError = ReadCodexCredentialErrors[keyof ReadCodexCredentialErrors];

export type ReadCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type ReadCodexCredentialResponse =
  ReadCodexCredentialResponses[keyof ReadCodexCredentialResponses];

export type ConnectCodexApiKeyData = {
  body: CodexApiKeyRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex';
};

export type ConnectCodexApiKeyErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ConnectCodexApiKeyError = ConnectCodexApiKeyErrors[keyof ConnectCodexApiKeyErrors];

export type ConnectCodexApiKeyResponses = {
  200: CodexCredentialResponse;
};

export type ConnectCodexApiKeyResponse =
  ConnectCodexApiKeyResponses[keyof ConnectCodexApiKeyResponses];

export type LatestCodexDeviceAttemptData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts';
};

export type LatestCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type LatestCodexDeviceAttemptError =
  LatestCodexDeviceAttemptErrors[keyof LatestCodexDeviceAttemptErrors];

export type LatestCodexDeviceAttemptResponses = {
  200: null | CodexDeviceAttemptResponse;
};

export type LatestCodexDeviceAttemptResponse =
  LatestCodexDeviceAttemptResponses[keyof LatestCodexDeviceAttemptResponses];

export type StartCodexDeviceAttemptData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
    'Idempotency-Key': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts';
};

export type StartCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type StartCodexDeviceAttemptError =
  StartCodexDeviceAttemptErrors[keyof StartCodexDeviceAttemptErrors];

export type StartCodexDeviceAttemptResponses = {
  202: CodexDeviceAttemptResponse;
};

export type StartCodexDeviceAttemptResponse =
  StartCodexDeviceAttemptResponses[keyof StartCodexDeviceAttemptResponses];

export type ReadCodexDeviceAttemptData = {
  body?: never;
  path: {
    organization_id: string;
    attempt_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex/device-attempts/{attempt_id}';
};

export type ReadCodexDeviceAttemptErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadCodexDeviceAttemptError =
  ReadCodexDeviceAttemptErrors[keyof ReadCodexDeviceAttemptErrors];

export type ReadCodexDeviceAttemptResponses = {
  200: CodexDeviceAttemptResponse;
};

export type ReadCodexDeviceAttemptResponse =
  ReadCodexDeviceAttemptResponses[keyof ReadCodexDeviceAttemptResponses];

export type TestCodexCredentialData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/credentials/codex/test';
};

export type TestCodexCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type TestCodexCredentialError = TestCodexCredentialErrors[keyof TestCodexCredentialErrors];

export type TestCodexCredentialResponses = {
  200: CodexCredentialResponse;
};

export type TestCodexCredentialResponse =
  TestCodexCredentialResponses[keyof TestCodexCredentialResponses];

export type ListMembersData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/members';
};

export type ListMembersErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListMembersError = ListMembersErrors[keyof ListMembersErrors];

export type ListMembersResponses = {
  200: MembershipPageResponse;
};

export type ListMembersResponse = ListMembersResponses[keyof ListMembersResponses];

export type AddMemberData = {
  body: AddMembershipRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/members';
};

export type AddMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AddMemberError = AddMemberErrors[keyof AddMemberErrors];

export type AddMemberResponses = {
  201: MembershipResponse;
};

export type AddMemberResponse = AddMemberResponses[keyof AddMemberResponses];

export type RemoveMemberData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    membership_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/members/{membership_id}';
};

export type RemoveMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveMemberError = RemoveMemberErrors[keyof RemoveMemberErrors];

export type RemoveMemberResponses = {
  204: void;
};

export type RemoveMemberResponse = RemoveMemberResponses[keyof RemoveMemberResponses];

export type ChangeMemberData = {
  body: ChangeMembershipRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    membership_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/members/{membership_id}';
};

export type ChangeMemberErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ChangeMemberError = ChangeMemberErrors[keyof ChangeMemberErrors];

export type ChangeMemberResponses = {
  200: MembershipResponse;
};

export type ChangeMemberResponse = ChangeMemberResponses[keyof ChangeMemberResponses];

export type ListProjectsData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/projects';
};

export type ListProjectsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListProjectsError = ListProjectsErrors[keyof ListProjectsErrors];

export type ListProjectsResponses = {
  200: ProjectPageResponse;
};

export type ListProjectsResponse = ListProjectsResponses[keyof ListProjectsResponses];

export type CreateProjectData = {
  body: CreateProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects';
};

export type CreateProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreateProjectError = CreateProjectErrors[keyof CreateProjectErrors];

export type CreateProjectResponses = {
  201: ProjectSummaryResponse;
};

export type CreateProjectResponse = CreateProjectResponses[keyof CreateProjectResponses];

export type DeleteProjectData = {
  body: DeleteProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}';
};

export type DeleteProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type DeleteProjectError = DeleteProjectErrors[keyof DeleteProjectErrors];

export type DeleteProjectResponses = {
  200: RecoverableProjectResponse;
};

export type DeleteProjectResponse = DeleteProjectResponses[keyof DeleteProjectResponses];

export type ReadProjectConfigurationData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}';
};

export type ReadProjectConfigurationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectConfigurationError =
  ReadProjectConfigurationErrors[keyof ReadProjectConfigurationErrors];

export type ReadProjectConfigurationResponses = {
  200: ProjectConfigurationResponse;
};

export type ReadProjectConfigurationResponse =
  ReadProjectConfigurationResponses[keyof ReadProjectConfigurationResponses];

export type EditProjectConfigurationData = {
  body: EditProjectRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}';
};

export type EditProjectConfigurationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type EditProjectConfigurationError =
  EditProjectConfigurationErrors[keyof EditProjectConfigurationErrors];

export type EditProjectConfigurationResponses = {
  200: ProjectConfigurationResponse;
};

export type EditProjectConfigurationResponse =
  EditProjectConfigurationResponses[keyof EditProjectConfigurationResponses];

export type ReadProjectCodexHealthData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/codex-health';
};

export type ReadProjectCodexHealthErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectCodexHealthError =
  ReadProjectCodexHealthErrors[keyof ReadProjectCodexHealthErrors];

export type ReadProjectCodexHealthResponses = {
  200: null | CodexHealthResponse;
};

export type ReadProjectCodexHealthResponse =
  ReadProjectCodexHealthResponses[keyof ReadProjectCodexHealthResponses];

export type ListProjectProviderChoicesData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query: {
    provider: ProjectChoiceProvider;
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/provider-choices';
};

export type ListProjectProviderChoicesErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListProjectProviderChoicesError =
  ListProjectProviderChoicesErrors[keyof ListProjectProviderChoicesErrors];

export type ListProjectProviderChoicesResponses = {
  200: ProjectProviderChoicePageResponse;
};

export type ListProjectProviderChoicesResponse =
  ListProjectProviderChoicesResponses[keyof ListProjectProviderChoicesResponses];

export type ReadProjectRecoveryData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/recovery';
};

export type ReadProjectRecoveryErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectRecoveryError = ReadProjectRecoveryErrors[keyof ReadProjectRecoveryErrors];

export type ReadProjectRecoveryResponses = {
  200: RecoverableProjectResponse;
};

export type ReadProjectRecoveryResponse =
  ReadProjectRecoveryResponses[keyof ReadProjectRecoveryResponses];

export type RestoreProjectData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/restore';
};

export type RestoreProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RestoreProjectError = RestoreProjectErrors[keyof RestoreProjectErrors];

export type RestoreProjectResponses = {
  200: ProjectSummaryResponse;
};

export type RestoreProjectResponse = RestoreProjectResponses[keyof RestoreProjectResponses];

export type ListProjectSecretGrantsData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants';
};

export type ListProjectSecretGrantsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListProjectSecretGrantsError =
  ListProjectSecretGrantsErrors[keyof ListProjectSecretGrantsErrors];

export type ListProjectSecretGrantsResponses = {
  200: SecretPageProjectSecretGrantResponse;
};

export type ListProjectSecretGrantsResponse =
  ListProjectSecretGrantsResponses[keyof ListProjectSecretGrantsResponses];

export type CreateProjectSecretGrantData = {
  body: CreateSecretGrantRequest;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants';
};

export type CreateProjectSecretGrantErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreateProjectSecretGrantError =
  CreateProjectSecretGrantErrors[keyof CreateProjectSecretGrantErrors];

export type CreateProjectSecretGrantResponses = {
  201: ProjectSecretGrantResponse;
};

export type CreateProjectSecretGrantResponse =
  CreateProjectSecretGrantResponses[keyof CreateProjectSecretGrantResponses];

export type RevokeProjectSecretGrantData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    project_id: string;
    grant_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/secret-grants/{grant_id}';
};

export type RevokeProjectSecretGrantErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RevokeProjectSecretGrantError =
  RevokeProjectSecretGrantErrors[keyof RevokeProjectSecretGrantErrors];

export type RevokeProjectSecretGrantResponses = {
  204: void;
};

export type RevokeProjectSecretGrantResponse =
  RevokeProjectSecretGrantResponses[keyof RevokeProjectSecretGrantResponses];

export type ReadProjectSettingsData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings';
};

export type ReadProjectSettingsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectSettingsError = ReadProjectSettingsErrors[keyof ReadProjectSettingsErrors];

export type ReadProjectSettingsResponses = {
  200: CurrentSettingsResponse;
};

export type ReadProjectSettingsResponse =
  ReadProjectSettingsResponses[keyof ReadProjectSettingsResponses];

export type ReplaceProjectSettingsData = {
  body: ReplaceSettingsRequest;
  headers: {
    /**
     * Required strong project aggregate ETag
     */
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings';
};

export type ReplaceProjectSettingsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReplaceProjectSettingsError =
  ReplaceProjectSettingsErrors[keyof ReplaceProjectSettingsErrors];

export type ReplaceProjectSettingsResponses = {
  200: SettingsRevisionResponse;
};

export type ReplaceProjectSettingsResponse =
  ReplaceProjectSettingsResponses[keyof ReplaceProjectSettingsResponses];

export type ProjectSettingsHistoryData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/settings/history';
};

export type ProjectSettingsHistoryErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ProjectSettingsHistoryError =
  ProjectSettingsHistoryErrors[keyof ProjectSettingsHistoryErrors];

export type ProjectSettingsHistoryResponses = {
  200: SettingsHistoryResponse;
};

export type ProjectSettingsHistoryResponse =
  ProjectSettingsHistoryResponses[keyof ProjectSettingsHistoryResponses];

export type ReadProjectSetupData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup';
};

export type ReadProjectSetupErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectSetupError = ReadProjectSetupErrors[keyof ReadProjectSetupErrors];

export type ReadProjectSetupResponses = {
  200: ProjectSetupResponse;
};

export type ReadProjectSetupResponse = ReadProjectSetupResponses[keyof ReadProjectSetupResponses];

export type StartProjectSetupData = {
  body: StartProjectSetupRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations';
};

export type StartProjectSetupErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type StartProjectSetupError = StartProjectSetupErrors[keyof StartProjectSetupErrors];

export type StartProjectSetupResponses = {
  202: ProjectSetupOperationResponse;
};

export type StartProjectSetupResponse =
  StartProjectSetupResponses[keyof StartProjectSetupResponses];

export type ReadProjectSetupOperationData = {
  body?: never;
  path: {
    organization_id: string;
    project_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/operations/{operation_id}';
};

export type ReadProjectSetupOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReadProjectSetupOperationError =
  ReadProjectSetupOperationErrors[keyof ReadProjectSetupOperationErrors];

export type ReadProjectSetupOperationResponses = {
  200: ProjectSetupOperationResponse;
};

export type ReadProjectSetupOperationResponse =
  ReadProjectSetupOperationResponses[keyof ReadProjectSetupOperationResponses];

export type ReplaceProjectWebhookData = {
  body: ReplaceProjectWebhookRequest;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/setup/webhook';
};

export type ReplaceProjectWebhookErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReplaceProjectWebhookError =
  ReplaceProjectWebhookErrors[keyof ReplaceProjectWebhookErrors];

export type ReplaceProjectWebhookResponses = {
  200: WebhookSetupResponse;
};

export type ReplaceProjectWebhookResponse =
  ReplaceProjectWebhookResponses[keyof ReplaceProjectWebhookResponses];

export type ChangeProjectStateData = {
  body: ChangeProjectStateRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    organization_id: string;
    project_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/projects/{project_id}/state';
};

export type ChangeProjectStateErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  /**
   * The supplied revision is stale
   */
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ChangeProjectStateError = ChangeProjectStateErrors[keyof ChangeProjectStateErrors];

export type ChangeProjectStateResponses = {
  200: ProjectSummaryResponse;
};

export type ChangeProjectStateResponse =
  ChangeProjectStateResponses[keyof ChangeProjectStateResponses];

export type ListOrganizationSecretsData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/secrets';
};

export type ListOrganizationSecretsErrors = {
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListOrganizationSecretsError =
  ListOrganizationSecretsErrors[keyof ListOrganizationSecretsErrors];

export type ListOrganizationSecretsResponses = {
  200: SecretPageOrganizationSecretResponse;
};

export type ListOrganizationSecretsResponse =
  ListOrganizationSecretsResponses[keyof ListOrganizationSecretsResponses];

export type CreateOrganizationSecretData = {
  body: CreateSecretRequestWritable;
  headers: {
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/secrets';
};

export type CreateOrganizationSecretErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type CreateOrganizationSecretError =
  CreateOrganizationSecretErrors[keyof CreateOrganizationSecretErrors];

export type CreateOrganizationSecretResponses = {
  201: OrganizationSecretResponse;
};

export type CreateOrganizationSecretResponse =
  CreateOrganizationSecretResponses[keyof CreateOrganizationSecretResponses];

export type RemoveOrganizationSecretData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}';
};

export type RemoveOrganizationSecretErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveOrganizationSecretError =
  RemoveOrganizationSecretErrors[keyof RemoveOrganizationSecretErrors];

export type RemoveOrganizationSecretResponses = {
  200: OrganizationSecretResponse;
};

export type RemoveOrganizationSecretResponse =
  RemoveOrganizationSecretResponses[keyof RemoveOrganizationSecretResponses];

export type ReplaceOrganizationSecretValueData = {
  body: SecretValueInputWritable;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}';
};

export type ReplaceOrganizationSecretValueErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ReplaceOrganizationSecretValueError =
  ReplaceOrganizationSecretValueErrors[keyof ReplaceOrganizationSecretValueErrors];

export type ReplaceOrganizationSecretValueResponses = {
  200: OrganizationSecretResponse;
};

export type ReplaceOrganizationSecretValueResponse =
  ReplaceOrganizationSecretValueResponses[keyof ReplaceOrganizationSecretValueResponses];

export type ListOrganizationSecretVersionsData = {
  body?: never;
  path: {
    organization_id: string;
    secret_id: string;
  };
  query?: {
    cursor?: string;
    limit?: number;
  };
  url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions';
};

export type ListOrganizationSecretVersionsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListOrganizationSecretVersionsError =
  ListOrganizationSecretVersionsErrors[keyof ListOrganizationSecretVersionsErrors];

export type ListOrganizationSecretVersionsResponses = {
  200: SecretPageSecretVersionResponse;
};

export type ListOrganizationSecretVersionsResponse =
  ListOrganizationSecretVersionsResponses[keyof ListOrganizationSecretVersionsResponses];

export type RevokeOrganizationSecretVersionData = {
  body?: never;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
    version_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}';
};

export type RevokeOrganizationSecretVersionErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * A current revision is required
   */
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RevokeOrganizationSecretVersionError =
  RevokeOrganizationSecretVersionErrors[keyof RevokeOrganizationSecretVersionErrors];

export type RevokeOrganizationSecretVersionResponses = {
  200: OrganizationSecretResponse;
};

export type RevokeOrganizationSecretVersionResponse =
  RevokeOrganizationSecretVersionResponses[keyof RevokeOrganizationSecretVersionResponses];

export type TestRegistryCredentialData = {
  body: RegistryCredentialTestRequest;
  headers: {
    'If-Match': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    secret_id: string;
    version_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/secrets/{secret_id}/versions/{version_id}/test';
};

export type TestRegistryCredentialErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type TestRegistryCredentialError =
  TestRegistryCredentialErrors[keyof TestRegistryCredentialErrors];

export type TestRegistryCredentialResponses = {
  200: RegistryCredentialTestResponse;
};

export type TestRegistryCredentialResponse =
  TestRegistryCredentialResponses[keyof TestRegistryCredentialResponses];

export type ListTasksData = {
  body?: never;
  path: {
    organization_id: string;
  };
  query?: {
    project_id?: string;
    lifecycle_state?: string;
    author?: string;
    search?: string;
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/tasks';
};

export type ListTasksErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ListTasksError = ListTasksErrors[keyof ListTasksErrors];

export type ListTasksResponses = {
  200: TaskPageResponse;
};

export type ListTasksResponse = ListTasksResponses[keyof ListTasksResponses];

export type GetTaskData = {
  body?: never;
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}';
};

export type GetTaskErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type GetTaskError = GetTaskErrors[keyof GetTaskErrors];

export type GetTaskResponses = {
  200: TaskResponse;
};

export type GetTaskResponse = GetTaskResponses[keyof GetTaskResponses];

export type CancelTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/cancel';
};

export type CancelTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type CancelTaskError = CancelTaskErrors[keyof CancelTaskErrors];

export type CancelTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type CancelTaskResponse = CancelTaskResponses[keyof CancelTaskResponses];

export type ContinueTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/continue';
};

export type ContinueTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ContinueTaskError = ContinueTaskErrors[keyof ContinueTaskErrors];

export type ContinueTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type ContinueTaskResponse = ContinueTaskResponses[keyof ContinueTaskResponses];

export type RequestTaskMergeData = {
  body: MergeTaskRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/merge';
};

export type RequestTaskMergeErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type RequestTaskMergeError = RequestTaskMergeErrors[keyof RequestTaskMergeErrors];

export type RequestTaskMergeResponses = {
  202: TaskAcceptanceResponse;
};

export type RequestTaskMergeResponse = RequestTaskMergeResponses[keyof RequestTaskMergeResponses];

export type RestartTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/restart';
};

export type RestartTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type RestartTaskError = RestartTaskErrors[keyof RestartTaskErrors];

export type RestartTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type RestartTaskResponse = RestartTaskResponses[keyof RestartTaskResponses];

export type RetryTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/retry';
};

export type RetryTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type RetryTaskError = RetryTaskErrors[keyof RetryTaskErrors];

export type RetryTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type RetryTaskResponse = RetryTaskResponses[keyof RetryTaskResponses];

export type StartTaskData = {
  body: TaskStateCommandRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/start';
};

export type StartTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type StartTaskError = StartTaskErrors[keyof StartTaskErrors];

export type StartTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type StartTaskResponse = StartTaskResponses[keyof StartTaskResponses];

export type SteerTaskData = {
  body: SteerTaskRequest;
  headers: {
    'If-Match': string;
    'Idempotency-Key': string;
    'X-CSRF-Token': string;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/commands/steer';
};

export type SteerTaskErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type SteerTaskError = SteerTaskErrors[keyof SteerTaskErrors];

export type SteerTaskResponses = {
  202: TaskAcceptanceResponse;
};

export type SteerTaskResponse = SteerTaskResponses[keyof SteerTaskResponses];

export type GetDeveloperTaskData = {
  body?: never;
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details';
};

export type GetDeveloperTaskErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type GetDeveloperTaskError = GetDeveloperTaskErrors[keyof GetDeveloperTaskErrors];

export type GetDeveloperTaskResponses = {
  200: DeveloperTaskResponse;
};

export type GetDeveloperTaskResponse = GetDeveloperTaskResponses[keyof GetDeveloperTaskResponses];

export type ListDeveloperTaskEventsData = {
  body?: never;
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details/events';
};

export type ListDeveloperTaskEventsErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ListDeveloperTaskEventsError =
  ListDeveloperTaskEventsErrors[keyof ListDeveloperTaskEventsErrors];

export type ListDeveloperTaskEventsResponses = {
  200: DeveloperTaskTimelineResponse;
};

export type ListDeveloperTaskEventsResponse =
  ListDeveloperTaskEventsResponses[keyof ListDeveloperTaskEventsResponses];

export type StreamDeveloperTaskEventsData = {
  body?: never;
  headers?: {
    'Last-Event-ID'?: string | null;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/details/stream';
};

export type StreamDeveloperTaskEventsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type StreamDeveloperTaskEventsError =
  StreamDeveloperTaskEventsErrors[keyof StreamDeveloperTaskEventsErrors];

export type StreamDeveloperTaskEventsResponses = {
  200: DeveloperTaskStreamData;
};

export type StreamDeveloperTaskEventsResponse =
  StreamDeveloperTaskEventsResponses[keyof StreamDeveloperTaskEventsResponses];

export type ListTaskEventsData = {
  body?: never;
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/events';
};

export type ListTaskEventsErrors = {
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type ListTaskEventsError = ListTaskEventsErrors[keyof ListTaskEventsErrors];

export type ListTaskEventsResponses = {
  200: TaskTimelineResponse;
};

export type ListTaskEventsResponse = ListTaskEventsResponses[keyof ListTaskEventsResponses];

export type GetTaskOperationData = {
  body?: never;
  path: {
    organization_id: string;
    task_id: string;
    operation_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/operations/{operation_id}';
};

export type GetTaskOperationErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type GetTaskOperationError = GetTaskOperationErrors[keyof GetTaskOperationErrors];

export type GetTaskOperationResponses = {
  200: TaskOperationResponse;
};

export type GetTaskOperationResponse = GetTaskOperationResponses[keyof GetTaskOperationResponses];

export type StreamTaskEventsData = {
  body?: never;
  headers?: {
    'Last-Event-ID'?: string | null;
  };
  path: {
    organization_id: string;
    task_id: string;
  };
  query?: never;
  url: '/api/v1/organizations/{organization_id}/tasks/{task_id}/stream';
};

export type StreamTaskEventsErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type StreamTaskEventsError = StreamTaskEventsErrors[keyof StreamTaskEventsErrors];

export type StreamTaskEventsResponses = {
  200: TaskStreamData;
};

export type StreamTaskEventsResponse = StreamTaskEventsResponses[keyof StreamTaskEventsResponses];

export type GetProjectData = {
  body?: never;
  path: {
    project_id: string;
  };
  query?: never;
  url: '/api/v1/projects/{project_id}';
};

export type GetProjectErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type GetProjectError = GetProjectErrors[keyof GetProjectErrors];

export type GetProjectResponses = {
  200: ViewerProjectResponse;
};

export type GetProjectResponse = GetProjectResponses[keyof GetProjectResponses];

export type ListProjectRolesData = {
  body?: never;
  path: {
    project_id: string;
  };
  query?: {
    limit?: number;
    cursor?: string;
  };
  url: '/api/v1/projects/{project_id}/roles';
};

export type ListProjectRolesErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  403: ApiErrorEnvelope;
  404: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ListProjectRolesError = ListProjectRolesErrors[keyof ListProjectRolesErrors];

export type ListProjectRolesResponses = {
  200: ProjectRoleAssignmentPageResponse;
};

export type ListProjectRolesResponse = ListProjectRolesResponses[keyof ListProjectRolesResponses];

export type AddProjectRoleData = {
  body: AddProjectRoleRequest;
  headers: {
    'X-CSRF-Token': string;
    'Idempotency-Key': string;
  };
  path: {
    project_id: string;
  };
  query?: never;
  url: '/api/v1/projects/{project_id}/roles';
};

export type AddProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  409: ApiErrorEnvelope;
  422: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type AddProjectRoleError = AddProjectRoleErrors[keyof AddProjectRoleErrors];

export type AddProjectRoleResponses = {
  201: ProjectRoleAssignmentResponse;
};

export type AddProjectRoleResponse = AddProjectRoleResponses[keyof AddProjectRoleResponses];

export type RemoveProjectRoleData = {
  body?: never;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    project_id: string;
    assignment_id: string;
  };
  query?: never;
  url: '/api/v1/projects/{project_id}/roles/{assignment_id}';
};

export type RemoveProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type RemoveProjectRoleError = RemoveProjectRoleErrors[keyof RemoveProjectRoleErrors];

export type RemoveProjectRoleResponses = {
  204: void;
};

export type RemoveProjectRoleResponse =
  RemoveProjectRoleResponses[keyof RemoveProjectRoleResponses];

export type ChangeProjectRoleData = {
  body: ChangeProjectRoleRequest;
  headers: {
    'X-CSRF-Token': string;
    'If-Match': string;
  };
  path: {
    project_id: string;
    assignment_id: string;
  };
  query?: never;
  url: '/api/v1/projects/{project_id}/roles/{assignment_id}';
};

export type ChangeProjectRoleErrors = {
  /**
   * The bounded request is invalid
   */
  400: ApiErrorEnvelope;
  /**
   * Authentication is required
   */
  401: ApiErrorEnvelope;
  /**
   * Current authority does not permit this operation
   */
  403: ApiErrorEnvelope;
  /**
   * The resource is unavailable or not found
   */
  404: ApiErrorEnvelope;
  /**
   * The requested transition conflicts with current state
   */
  409: ApiErrorEnvelope;
  412: ApiErrorEnvelope;
  /**
   * The bounded domain value is invalid
   */
  422: ApiErrorEnvelope;
  428: ApiErrorEnvelope;
  /**
   * Authoritative persistence is unavailable
   */
  503: ApiErrorEnvelope;
};

export type ChangeProjectRoleError = ChangeProjectRoleErrors[keyof ChangeProjectRoleErrors];

export type ChangeProjectRoleResponses = {
  200: ProjectRoleAssignmentResponse;
};

export type ChangeProjectRoleResponse =
  ChangeProjectRoleResponses[keyof ChangeProjectRoleResponses];

export type GithubLifecycleDeliveryData = {
  /**
   * Original signed webhook bytes; at most 1 MiB. Raw payloads are never persisted.
   */
  body: unknown;
  headers: {
    /**
     * One canonical delivery UUID
     */
    'X-GitHub-Delivery': string;
    /**
     * One registered event name
     */
    'X-GitHub-Event': string;
    /**
     * HMAC-SHA256 of the exact raw request body
     */
    'X-Hub-Signature-256': string;
  };
  path?: never;
  query?: never;
  url: '/api/v1/webhooks/github';
};

export type GithubLifecycleDeliveryErrors = {
  400: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  503: ApiErrorEnvelope;
};

export type GithubLifecycleDeliveryError =
  GithubLifecycleDeliveryErrors[keyof GithubLifecycleDeliveryErrors];

export type GithubLifecycleDeliveryResponses = {
  /**
   * Verified lifecycle invalidation durably recorded
   */
  204: void;
};

export type GithubLifecycleDeliveryResponse =
  GithubLifecycleDeliveryResponses[keyof GithubLifecycleDeliveryResponses];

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

export type PlaneSetupDeliveryData = {
  /**
   * Exact signed bytes, at most 1 MiB
   */
  body: unknown;
  headers: {
    'X-Plane-Delivery': string;
    'X-Plane-Event': string;
    'X-Plane-Signature': string;
  };
  path: {
    /**
     * Opaque project routing locator; never authentication
     */
    locator: string;
  };
  query?: never;
  url: '/webhooks/plane/{locator}';
};

export type PlaneSetupDeliveryErrors = {
  400: ApiErrorEnvelope;
  429: ApiErrorEnvelope;
  /**
   * Durable ingestion unavailable
   */
  503: ApiErrorEnvelope;
};

export type PlaneSetupDeliveryError = PlaneSetupDeliveryErrors[keyof PlaneSetupDeliveryErrors];

export type PlaneSetupDeliveryResponses = {
  /**
   * Delivery durably accepted
   */
  200: unknown;
};
