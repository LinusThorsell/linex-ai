<script lang="ts">
  import { onDestroy } from 'svelte';
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import {
    loadCurrentOrganizations,
    loadOrganization,
    loadAdminOrganization,
    type UiApiResult,
  } from '$lib/api/organizations';
  import { loadProject, type ProjectAccess } from '$lib/api/projects';
  import {
    loadProjectSettings,
    loadProjectSettingsHistory,
    replaceProjectSettings,
  } from '$lib/api/project-settings';
  import { loadSecretGrants } from '$lib/api/secrets';
  import ProjectSecretApprovals from './ProjectSecretApprovals.svelte';
  import type {
    ProjectSecretGrantResponse,
    CurrentUserResponse,
    CurrentOrganizationResponse,
    OrganizationResponse,
    ProjectConfigurationResponse,
    CurrentSettingsResponse,
    ProjectSettingsDto,
    SettingsRevisionResponse,
    SettingsDefaultsDto,
    MachineSelectionDto,
    SecretReferenceDto,
    EnvironmentStageDto,
  } from '$lib/api/generated/types.gen';
  import ApiFeedback from './ApiFeedback.svelte';
  import LoadingCard from './LoadingCard.svelte';
  import OrganizationSwitcher from './OrganizationSwitcher.svelte';
  import AdminContextBanner from './AdminContextBanner.svelte';
  import SettingInput from './SettingInput.svelte';
  import { getBreadcrumbLabelState } from './breadcrumb-context';
  import { Button } from './ui/button';
  import { Input } from './ui/input';
  import { Textarea } from './ui/textarea';
  import { Badge } from './ui/badge';
  import { Spinner } from './ui/spinner';
  import * as Card from './ui/card';
  import * as Field from './ui/field';
  import * as NativeSelect from './ui/native-select';
  import * as Alert from './ui/alert';
  import * as AlertDialog from './ui/alert-dialog';
  import * as Empty from './ui/empty';
  import * as Item from './ui/item';

  let { administrative = false }: { administrative?: boolean } = $props();
  const labels = getBreadcrumbLabelState();
  const organizationId = $derived(page.params.organization_id ?? '');
  const projectId = $derived(page.params.project_id ?? '');
  let user = $state.raw<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let organization = $state.raw<OrganizationResponse>();
  let configuration = $state.raw<ProjectConfigurationResponse>();
  let saved = $state.raw<CurrentSettingsResponse>();
  let draft = $state<ProjectSettingsDto>();
  let history = $state.raw<SettingsRevisionResponse[]>([]);
  let nextCursor = $state<string>();
  let selectedRevision = $state.raw<SettingsRevisionResponse>();
  let reason = $state('');
  let authorizedReason = $state('');
  let loading = $state(true);
  let pending = $state<string>();
  let failure = $state<SafeApiFailure>();
  let serverField = $state<string>();
  let success = $state<string>();
  let discardOpen = $state(false);
  let secretRows = $state<{ key: number; value: SecretReferenceDto }[]>([]);
  let grants = $state.raw<ProjectSecretGrantResponse[]>([]);
  let grantCursor = $state<string>();
  const managesGrants = $derived(
    administrative ||
      organizations.some((item) => item.id === organizationId && item.role === 'owner'),
  );
  let secretKey = 0;
  let generation = 0;
  const busy = $derived(loading || pending !== undefined);
  const projectAccess: ProjectAccess = $derived(
    administrative ? { administrative: true, reason: authorizedReason } : { administrative: false },
  );
  type Scope = {
    organizationId: string;
    projectId: string;
    generation: number;
    pathname: string;
    access: ProjectAccess;
  };
  function capture(): Scope {
    return {
      organizationId,
      projectId,
      generation,
      pathname: page.url.pathname,
      access: projectAccess,
    };
  }
  function current(scope: Scope) {
    return (
      scope.generation === generation &&
      scope.organizationId === organizationId &&
      scope.projectId === projectId &&
      scope.pathname === page.url.pathname &&
      (!scope.access.administrative || scope.access.reason === authorizedReason)
    );
  }
  function reset() {
    saved = undefined;
    draft = undefined;
    configuration = undefined;
    history = [];
    nextCursor = undefined;
    selectedRevision = undefined;
    secretRows = [];
    grants = [];
    grantCursor = undefined;
    pending = undefined;
    failure = undefined;
    serverField = undefined;
    success = undefined;
    discardOpen = false;
  }
  function rejected<T>(response: UiApiResult<T>, scope: Scope) {
    if (!current(scope) || response.ok) return;
    if (response.status === 401) {
      void goto(resolve('/login'), { replaceState: true });
      return;
    }
    if (response.status === 403 || response.status === 404) reset();
    failure = response.failure;
  }
  function apply(value: CurrentSettingsResponse) {
    serverField = undefined;
    saved = value;
    draft = structuredClone(value.head?.requested ?? value.initial);
    secretRows = draft.secrets.map((value) => ({ key: ++secretKey, value }));
  }
  async function loadContent(scope: Scope) {
    const project = await loadProject(scope.organizationId, scope.projectId, scope.access);
    if (!current(scope)) return;
    if (!project.ok) {
      rejected(project, scope);
      return;
    }
    const response = await loadProjectSettings(scope.organizationId, scope.projectId, scope.access);
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      return;
    }
    if (project.value.project.revision !== response.value.revision) {
      failure = safeApiFailure({ error: { code: 'revision_conflict' } });
      return;
    }
    configuration = project.value;
    apply(response.value);
    const revisions = await loadProjectSettingsHistory(
      scope.organizationId,
      scope.projectId,
      scope.access,
    );
    if (!current(scope)) return;
    if (!revisions.ok) {
      rejected(revisions, scope);
      return;
    }
    history = revisions.value.items;
    nextCursor = revisions.value.next_cursor ?? undefined;
    await loadGrants(scope);
  }
  async function initialize() {
    generation += 1;
    reset();
    organizations = [];
    organization = undefined;
    user = undefined;
    reason = '';
    authorizedReason = '';
    loading = true;
    const scope = capture();
    const identity = await loadCurrentUser().catch(() => undefined);
    if (!current(scope)) return;
    if (!identity?.data) {
      failure = safeApiFailure(identity?.error);
      loading = false;
      return;
    }
    user = identity.data;
    if (administrative) {
      loading = false;
      return;
    }
    let cursor: string | undefined;
    do {
      const response = await loadCurrentOrganizations(cursor);
      if (!current(scope)) return;
      if (!response.ok) {
        rejected(response, scope);
        loading = false;
        return;
      }
      organizations = [
        ...organizations,
        ...response.value.items.filter(
          (incoming) => !organizations.some((item) => item.id === incoming.id),
        ),
      ];
      cursor = response.value.next_cursor ?? undefined;
    } while (!organizations.some((item) => item.id === scope.organizationId) && cursor);
    const response = await loadOrganization(scope.organizationId);
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      loading = false;
      return;
    }
    organization = response.value;
    labels.set(page.url.pathname, response.value.display_name);
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function authorizeAdmin(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !user?.platform_administrator || !reason.trim()) return;
    generation += 1;
    reset();
    authorizedReason = reason.trim();
    loading = true;
    const scope = capture();
    const response = await loadAdminOrganization(scope.organizationId, authorizedReason);
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      loading = false;
      return;
    }
    organization = response.value;
    labels.set(page.url.pathname, response.value.display_name);
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function reload() {
    if (busy) return;
    discardOpen = false;
    generation += 1;
    loading = true;
    failure = undefined;
    success = undefined;
    const scope = capture();
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function moreHistory() {
    if (busy || !nextCursor) return;
    const scope = capture();
    pending = 'history';
    const response = await loadProjectSettingsHistory(
      scope.organizationId,
      scope.projectId,
      scope.access,
      nextCursor,
    );
    if (!current(scope)) return;
    if (response.ok) {
      history = [
        ...history,
        ...response.value.items.filter(
          (incoming) => !history.some((item) => item.id === incoming.id),
        ),
      ];
      nextCursor = response.value.next_cursor ?? undefined;
    } else rejected(response, scope);
    pending = undefined;
  }
  const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  const byteLength = (value: string) =>
    new TextEncoder().encode(value.replaceAll('\r\n', '\n')).length;
  const scripts = [
    { key: 'bootstrap', label: 'Bootstrap', index: 0 },
    { key: 'app_start', label: 'App start', index: 1 },
    { key: 'validation', label: 'Validation', index: 2 },
    { key: 'app_stop', label: 'App stop', index: 3 },
  ] as const;
  const stages: { key: EnvironmentStageDto; label: string }[] = [
    { key: 'bootstrap', label: 'Bootstrap' },
    { key: 'codex', label: 'Codex' },
    { key: 'app_start', label: 'App start' },
    { key: 'validation', label: 'Validation' },
    { key: 'app_stop', label: 'App stop' },
  ];
  const primitiveFields = [
    { key: 'trigger_label', label: 'Trigger label', kind: 'text' },
    { key: 'target_branch', label: 'Target branch', kind: 'text' },
    {
      key: 'workflow_files',
      label: 'Workflow file changes',
      kind: 'select',
      options: ['reject', 'allow'],
    },
    {
      key: 'merge_method',
      label: 'Merge method',
      kind: 'select',
      options: ['squash', 'merge', 'rebase'],
    },
    { key: 'delete_merged_branch', label: 'Delete merged branch', kind: 'boolean' },
    { key: 'public_recursive_submodules', label: 'Public recursive submodules', kind: 'boolean' },
    {
      key: 'evidence_policy',
      label: 'Evidence policy',
      kind: 'select',
      options: ['auto', 'required', 'disabled'],
    },
    { key: 'retention_days', label: 'Artifact retention days', kind: 'number', min: 1, max: 90 },
    { key: 'concurrency', label: 'Project concurrency', kind: 'number', min: 1, max: 5 },
  ] as const;
  type PrimitiveKey = (typeof primitiveFields)[number]['key'];
  type PrimitiveSetting =
    { mode: 'inherit' } | { mode: 'override'; value: string | number | boolean | null };
  function setPrimitive(key: PrimitiveKey, value: PrimitiveSetting) {
    if (key === 'target_branch' && value.mode === 'override' && value.value === '')
      value = { mode: 'override', value: null };
    if (draft) draft = { ...draft, [key]: value } as ProjectSettingsDto;
  }
  function inherited(key: PrimitiveKey, defaults: SettingsDefaultsDto) {
    return defaults[key] ?? null;
  }
  const errors = $derived.by(() => {
    const result: Record<string, string> = {};
    if (!draft || !saved) return result;
    if (serverField === 'plane_automation_identity') {
      result[serverField] = 'Enter a valid Plane user UUID.';
    } else if (serverField)
      result[serverField] = scripts.some((script) => script.key === serverField)
        ? 'Check this script and its timeout. Bash syntax validation does not run submitted code.'
        : 'The Manager rejected this field. Check its value and limits.';
    for (const key of ['codex_model', 'reasoning_effort'] as const) {
      const value = draft[key];
      if (value != null && !/^[A-Za-z0-9_.:/-]+$/.test(value))
        result[key] =
          'Use a requested identifier with letters, numbers, dots, underscores, colons, slashes or hyphens.';
    }
    for (const field of primitiveFields) {
      const requested = draft[field.key];
      if (requested.mode !== 'override') continue;
      if (
        field.key === 'retention_days' &&
        (!Number.isInteger(requested.value) ||
          Number(requested.value) < 1 ||
          Number(requested.value) > 90)
      )
        result[field.key] = 'Use a whole number from 1 to 90.';
      if (
        field.key === 'concurrency' &&
        (!Number.isInteger(requested.value) ||
          Number(requested.value) < 1 ||
          Number(requested.value) > 5)
      )
        result[field.key] = 'Use a whole number from 1 to 5.';
      if (
        field.key === 'trigger_label' &&
        (String(requested.value).trim() === '' || byteLength(String(requested.value).trim()) > 255)
      )
        result[field.key] = 'Enter a trigger label of at most 255 UTF-8 bytes.';
    }
    if (
      draft.agent_instructions.mode === 'override' &&
      byteLength(draft.agent_instructions.value) > 32768
    )
      result.agent_instructions = 'Agent instructions must be at most 32 KiB in UTF-8.';
    for (const script of scripts) {
      if (byteLength(draft[script.key].body) > 65536)
        result[script.key] = 'A script must be at most 64 KiB in UTF-8.';
      const timeout = draft[script.key].timeout_seconds;
      if (
        timeout.mode === 'override' &&
        (!Number.isInteger(timeout.value) ||
          timeout.value < saved.defaults.timeout_min_seconds ||
          timeout.value > saved.defaults.timeout_max_seconds)
      )
        result[`${script.key}_timeout`] =
          `Use a whole number from ${saved.defaults.timeout_min_seconds} to ${saved.defaults.timeout_max_seconds} seconds.`;
    }
    if (
      draft.machine.mode === 'override' &&
      draft.machine.value &&
      Object.values(draft.machine.value).some(
        (value) => !value.trim() || byteLength(value.trim()) > 255,
      )
    )
      result.machine = 'Complete all four bounded machine identifiers.';
    if (
      secretRows.some(
        (row) =>
          !uuid.test(row.value.grant_id) ||
          !uuid.test(row.value.version_id) ||
          (grants.find((item) => item.id === row.value.grant_id)?.scope.kind ===
            'agent_environment' &&
            !row.value.environment_name) ||
          (row.value.environment_name != null &&
            !/^[A-Za-z_][A-Za-z0-9_]{0,127}$/.test(row.value.environment_name)) ||
          (!row.value.environment_name && row.value.stages.length > 0),
      )
    )
      result.secrets =
        'Use UUIDv7 grant/version references and a POSIX environment name for every selected stage.';
    if (
      secretRows.some((row, index) =>
        secretRows.slice(0, index).some((other) => {
          const reference = row.value;
          const previous = other.value;
          const sameBinding =
            reference.grant_id === previous.grant_id &&
            reference.version_id === previous.version_id;
          const sameEnvironment = reference.environment_name === previous.environment_name;
          const stages = [...new Set(reference.stages)].sort().join(',');
          const previousStages = [...new Set(previous.stages)].sort().join(',');
          const exactDuplicate = sameBinding && sameEnvironment && stages === previousStages;
          const conflictingRegistryVersion =
            reference.environment_name === null &&
            previous.environment_name === null &&
            reference.grant_id === previous.grant_id;
          const conflictingStage =
            reference.environment_name !== null &&
            sameEnvironment &&
            reference.stages.some((stage) => previous.stages.includes(stage));
          return exactDuplicate || conflictingRegistryVersion || conflictingStage;
        }),
      )
    )
      result.secrets =
        'Duplicate references or conflicting environment bindings in the same stage are not allowed.';
    return result;
  });
  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (
      busy ||
      !draft ||
      !saved ||
      failure?.code === 'revision_conflict' ||
      Object.keys(errors).length
    )
      return;
    const scope = capture();
    const requested = {
      ...$state.snapshot(draft),
      secrets: $state.snapshot(secretRows).map((row) => row.value),
    };
    pending = 'save';
    failure = undefined;
    success = undefined;
    const response = await replaceProjectSettings(
      scope.organizationId,
      scope.projectId,
      scope.access,
      saved.revision,
      { expected_settings_number: saved.head?.number ?? null, requested },
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      if (draft) serverField = response.validationField;
      pending = undefined;
      return;
    }
    const value = response.value;
    apply({ ...saved, revision: value.revision, defaults: value.defaults, head: value });
    selectedRevision = undefined;
    const revisions = await loadProjectSettingsHistory(
      scope.organizationId,
      scope.projectId,
      scope.access,
    );
    if (!current(scope)) return;
    if (revisions.ok) {
      history = revisions.value.items;
      nextCursor = revisions.value.next_cursor ?? undefined;
      success = `Settings revision ${value.number} saved. Previous revisions remain unchanged.`;
    } else rejected(revisions, scope);
    pending = undefined;
  }
  function optionalText(event: Event): string | null {
    return (event.currentTarget as HTMLInputElement).value || null;
  }
  function machineMode(event: Event) {
    if (!draft) return;
    const value = (event.currentTarget as HTMLSelectElement).value;
    draft.machine =
      value === 'inherit'
        ? { mode: 'inherit' }
        : {
            mode: 'override',
            value:
              value === 'none'
                ? null
                : structuredClone(
                    saved?.defaults.machine ?? {
                      server_type: '',
                      location: '',
                      image: '',
                      architecture: '',
                    },
                  ),
          };
  }
  function machineField(key: keyof MachineSelectionDto, event: Event) {
    if (draft?.machine.mode === 'override' && draft.machine.value)
      draft.machine.value[key] = (event.currentTarget as HTMLInputElement).value;
  }
  async function loadGrants(scope: Scope, after?: string) {
    const response = await loadSecretGrants(scope, scope.projectId, after);
    if (!current(scope)) return;
    if (response.ok) {
      grants = after
        ? [
            ...grants,
            ...response.value.items.filter((item) => !grants.some((row) => row.id === item.id)),
          ]
        : response.value.items;
      grantCursor = response.value.next_cursor ?? undefined;
    } else {
      rejected(response, scope);
    }
  }
  async function grantChanged(revoked: boolean) {
    const scope = capture();
    if (revoked) {
      const response = await loadProjectSettings(
        scope.organizationId,
        scope.projectId,
        scope.access,
      );
      if (!current(scope)) return;
      if (!response.ok) {
        rejected(response, scope);
        return;
      }
      if (response.value.head?.id === saved?.head?.id) saved = response.value;
      else failure = safeApiFailure({ error: { code: 'revision_conflict' } });
    }
    await loadGrants(scope);
  }
  async function moreGrants() {
    if (busy || !grantCursor) return;
    const scope = capture();
    pending = 'more-grants';
    await loadGrants(scope, grantCursor);
    if (current(scope)) pending = undefined;
  }
  function changeGrant(row: (typeof secretRows)[number], event: Event) {
    const grantId = (event.currentTarget as HTMLSelectElement).value;
    const grant = grants.find((item) => item.id === grantId);
    row.value = {
      grant_id: grantId,
      version_id: grant?.secret.current_version_id ?? '',
      environment_name: grant?.scope.kind === 'agent_environment' ? '' : null,
      stages: [],
    };
  }
  function grantLabel(grant: ProjectSecretGrantResponse) {
    return `${grant.secret.display_name} (${grant.id})`;
  }
  function addSecret() {
    if (secretRows.length < 100)
      secretRows.push({
        key: ++secretKey,
        value: { grant_id: '', version_id: '', environment_name: null, stages: [] },
      });
  }
  function stageChanged(
    row: (typeof secretRows)[number],
    stage: EnvironmentStageDto,
    event: Event,
  ) {
    row.value.stages =
      (event.currentTarget as HTMLSelectElement).value === 'selected'
        ? [...row.value.stages.filter((value) => value !== stage), stage]
        : row.value.stages.filter((value) => value !== stage);
  }
  const projectHref = $derived(
    administrative
      ? resolve('/admin/organizations/[organization_id]/projects/[project_id]', {
          organization_id: organizationId,
          project_id: projectId,
        })
      : resolve('/organizations/[organization_id]/projects/[project_id]', {
          organization_id: organizationId,
          project_id: projectId,
        }),
  );
  beforeNavigate(() => {
    generation += 1;
    reset();
    loading = true;
  });
  afterNavigate(() => {
    void initialize();
  });
  onDestroy(() => {
    generation += 1;
  });
</script>

<svelte:head><title>Project settings — Linex AI</title></svelte:head>
<div class="grid gap-6">
  {#if administrative}<AdminContextBanner
      description="Settings administration is scoped to this organization. Every protected read and change is audited with your reason."
      returnHref={resolve('/admin/organizations')}
      returnLabel="Organization administration"
    />
  {:else if organizations.length}<OrganizationSwitcher
      {organizations}
      currentId={organizationId}
      destination="projects"
    />{/if}
  <header class="grid gap-2">
    <h1 class="text-2xl font-semibold tracking-tight">Project settings</h1>
    <p class="text-muted-foreground break-words">
      {configuration?.project.display_name ?? 'Project'} · {projectId}
    </p>
    <p class="text-muted-foreground break-words">
      {organization?.display_name ?? 'Organization'} · {organizationId}
    </p>
  </header>
  <nav aria-label="Project navigation">
    <Button href={projectHref} variant="outline">Project configuration and mappings</Button>
  </nav>
  <ApiFeedback {failure} {success} />
  {#if failure?.code === 'revision_conflict'}<Alert.Root
      ><Alert.Title
        >{draft ? 'Your changes have been kept' : 'Project configuration changed'}</Alert.Title
      ><Alert.Description
        >Another configuration change was saved. Review the latest revision before editing again.
        Reloading replaces your unsaved form.</Alert.Description
      ><Alert.Action
        ><Button
          variant="outline"
          onclick={() => {
            discardOpen = true;
          }}
          disabled={busy}>Reload latest settings</Button
        ></Alert.Action
      ></Alert.Root
    >{/if}
  {#if loading}<LoadingCard label="Loading project settings" />
  {:else if administrative && user?.platform_administrator && !organization}
    <form onsubmit={authorizeAdmin}>
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Enter an administrative reason</h2></Card.Title><Card.Description
            >Use a concrete, non-secret reason for accessing these settings.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="settings-admin-reason">Administrative reason</Field.Label><Input
                id="settings-admin-reason"
                required
                maxlength={500}
                bind:value={reason}
              /></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer><Button type="submit">Open settings</Button></Card.Footer></Card.Root
      >
    </form>
  {:else if draft && saved}
    <Alert.Root
      ><Alert.Title>Immutable configuration</Alert.Title><Alert.Description
        >Saving appends a numbered revision. Tasks retain their pinned revision on ordinary retries;
        restart selects the latest enabled configuration. Script syntax is checked without running
        it. Setup, model discovery, machine availability and secret validation remain separate
        checks.</Alert.Description
      ></Alert.Root
    >
    <p class="text-muted-foreground">
      Current settings: {saved.head ? `revision ${saved.head.number}` : 'not yet saved'} · project revision
      {saved.revision}
    </p>
    <form
      onsubmit={save}
      oninput={() => {
        serverField = undefined;
      }}
      onchange={() => {
        serverField = undefined;
      }}
      class="grid gap-6"
    >
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Mappings and policies</h2></Card.Title><Card.Description
            >Provider selections are managed in project configuration and captured with each
            settings revision.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group>
            {#if configuration?.mappings}<p class="text-sm break-all">
                Plane {configuration.mappings.plane_workspace}/{configuration.mappings
                  .plane_project_id} · connection {configuration.mappings.plane_connection_id}
              </p>
              <p class="text-sm break-all">
                GitHub repository {configuration.mappings.github_repository_id} · installation connection
                {configuration.mappings.github_connection_id}
              </p>{:else}<p>
                No provider mappings selected. Configure them before enabling work.
              </p>{/if}
            {#each primitiveFields as field (field.key)}<SettingInput
                id={`settings-${field.key}`}
                label={field.label}
                value={draft[field.key]}
                inherited={inherited(field.key, saved.defaults)}
                kind={field.kind}
                options={'options' in field ? [...field.options] : []}
                min={'min' in field ? field.min : undefined}
                max={'max' in field ? field.max : undefined}
                error={errors[field.key]}
                disabled={busy}
                onchange={(value) => setPrimitive(field.key, value)}
              />{/each}
            <Field.Field data-invalid={!!errors.plane_automation_identity} data-disabled={busy}>
              <Field.Label for="settings-plane-automation"
                >Plane automation account ID (optional)</Field.Label
              >
              <Input
                id="settings-plane-automation"
                value={draft.plane_automation_identity ?? ''}
                oninput={(event) => {
                  if (draft) draft.plane_automation_identity = optionalText(event);
                }}
                disabled={busy}
                maxlength={255}
                aria-invalid={!!errors.plane_automation_identity}
                aria-describedby={errors.plane_automation_identity
                  ? 'settings-plane-automation-hint settings-plane-automation-error'
                  : 'settings-plane-automation-hint'}
              />
              <Field.Description id="settings-plane-automation-hint">
                Enter the Plane user UUID for a dedicated automation account. Work items assigned
                exclusively to this account can qualify alongside unassigned work items.
              </Field.Description>
              {#if errors.plane_automation_identity}
                <Field.Error id="settings-plane-automation-error">
                  {errors.plane_automation_identity}
                </Field.Error>
              {/if}
            </Field.Field>
            <Field.Field data-invalid={!!errors.in_progress_state}
              ><Field.Label for="settings-in-progress">Plane In Progress state ID</Field.Label
              ><Input
                id="settings-in-progress"
                value={draft.in_progress_state ?? ''}
                oninput={(event) => {
                  if (draft) draft.in_progress_state = optionalText(event);
                }}
                disabled={busy}
                maxlength={255}
                aria-invalid={!!errors.in_progress_state}
              /><Field.Description>Empty leaves this mapping unconfigured.</Field.Description
              >{#if errors.in_progress_state}<Field.Error>{errors.in_progress_state}</Field.Error
                >{/if}</Field.Field
            >
            <Field.Field data-invalid={!!errors.done_state}
              ><Field.Label for="settings-done">Plane Done state ID</Field.Label><Input
                id="settings-done"
                value={draft.done_state ?? ''}
                oninput={(event) => {
                  if (draft) draft.done_state = optionalText(event);
                }}
                disabled={busy}
                maxlength={255}
                aria-invalid={!!errors.done_state}
              />{#if errors.done_state}<Field.Error>{errors.done_state}</Field.Error
                >{/if}</Field.Field
            >
          </Field.Group></Card.Content
        ><Card.Footer
          ><p class="text-muted-foreground text-sm">
            Inherited values use the displayed defaults when this revision is saved.
          </p></Card.Footer
        ></Card.Root
      >
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Machine and agent</h2></Card.Title><Card.Description
            >Requested identifiers are stored without claiming provider capability or availability
            checks succeeded.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group>
            <Field.Field data-invalid={!!errors.machine}
              ><Field.Label for="settings-machine-mode">Machine source</Field.Label
              ><NativeSelect.Root
                id="settings-machine-mode"
                value={draft.machine.mode === 'inherit'
                  ? 'inherit'
                  : draft.machine.value
                    ? 'override'
                    : 'none'}
                onchange={machineMode}
                disabled={busy}
                aria-invalid={!!errors.machine}
                ><NativeSelect.Option value="inherit"
                  >Inherit organization machine</NativeSelect.Option
                ><NativeSelect.Option value="override">Override machine</NativeSelect.Option
                ><NativeSelect.Option value="none"
                  >Override: no machine selected</NativeSelect.Option
                ></NativeSelect.Root
              ><Field.Description
                >Inherited: {saved.defaults.machine
                  ? `${saved.defaults.machine.server_type} / ${saved.defaults.machine.location} / ${saved.defaults.machine.image} / ${saved.defaults.machine.architecture}`
                  : 'Not configured'}. Availability has not been checked.</Field.Description
              >{#if errors.machine}<Field.Error>{errors.machine}</Field.Error>{/if}</Field.Field
            >
            {#if draft.machine.mode === 'override' && draft.machine.value}{#each ['server_type', 'location', 'image', 'architecture'] as key (key)}<Field.Field
                  ><Field.Label for={`machine-${key}`}
                    >Machine {key.replaceAll('_', ' ')}</Field.Label
                  ><Input
                    id={`machine-${key}`}
                    value={draft.machine.value[key as keyof MachineSelectionDto]}
                    oninput={(event) => machineField(key as keyof MachineSelectionDto, event)}
                    disabled={busy}
                    required
                    maxlength={255}
                    aria-invalid={!!errors.machine}
                  /></Field.Field
                >{/each}{/if}
            <Field.Field data-invalid={!!errors.codex_model}
              ><Field.Label for="settings-model">Codex model (optional)</Field.Label><Input
                id="settings-model"
                value={draft.codex_model ?? ''}
                oninput={(event) => {
                  if (draft) draft.codex_model = optionalText(event);
                }}
                disabled={busy}
                maxlength={128}
                aria-invalid={!!errors.codex_model}
              /><Field.Description
                >Empty requests the CLI default. Discovery and execution-time fallback are not
                available here.</Field.Description
              >{#if errors.codex_model}<Field.Error>{errors.codex_model}</Field.Error
                >{/if}</Field.Field
            >
            <Field.Field data-invalid={!!errors.reasoning_effort}
              ><Field.Label for="settings-effort">Reasoning effort (optional)</Field.Label><Input
                id="settings-effort"
                value={draft.reasoning_effort ?? ''}
                oninput={(event) => {
                  if (draft) draft.reasoning_effort = optionalText(event);
                }}
                disabled={busy}
                maxlength={64}
                aria-invalid={!!errors.reasoning_effort}
              />{#if errors.reasoning_effort}<Field.Error>{errors.reasoning_effort}</Field.Error
                >{/if}</Field.Field
            >
            <SettingInput
              id="settings-agent-instructions"
              label="Agent instructions"
              value={draft.agent_instructions}
              inherited={saved.defaults.agent_instructions}
              kind="textarea"
              error={errors.agent_instructions}
              disabled={busy}
              onchange={(value) => {
                if (draft)
                  draft.agent_instructions =
                    value.mode === 'inherit'
                      ? value
                      : { mode: 'override', value: String(value.value ?? '') };
              }}
            />
          </Field.Group></Card.Content
        ><Card.Footer
          ><p class="text-muted-foreground text-sm">
            Agent instructions are limited to 32 KiB measured as UTF-8 bytes.
          </p></Card.Footer
        ></Card.Root
      >
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Scripts and timeouts</h2></Card.Title><Card.Description
            >Optional multiline Bash scripts run from the repository root in later execution stages.
            A blank validation script means validation is not configured.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group>
            {#each scripts as script (script.key)}<Field.Set
                ><Field.Legend>{script.label}</Field.Legend><Field.Group
                  ><Field.Field data-invalid={!!errors[script.key]}
                    ><Field.Label for={`script-${script.key}`}>{script.label} script</Field.Label
                    ><Textarea
                      id={`script-${script.key}`}
                      rows={4}
                      bind:value={draft[script.key].body}
                      disabled={busy}
                      aria-invalid={!!errors[script.key]}
                    />{#if errors[script.key]}<Field.Error>{errors[script.key]}</Field.Error
                      >{/if}</Field.Field
                  ><SettingInput
                    id={`timeout-${script.key}`}
                    label={`${script.label} timeout seconds`}
                    value={draft[script.key].timeout_seconds}
                    inherited={saved.defaults.script_timeouts[script.index]}
                    kind="number"
                    min={saved.defaults.timeout_min_seconds}
                    max={saved.defaults.timeout_max_seconds}
                    error={errors[`${script.key}_timeout`]}
                    disabled={busy}
                    onchange={(value) => {
                      if (draft)
                        draft[script.key].timeout_seconds =
                          value.mode === 'inherit'
                            ? value
                            : { mode: 'override', value: Number(value.value) };
                    }}
                  /></Field.Group
                ></Field.Set
              >{/each}
          </Field.Group></Card.Content
        ><Card.Footer
          ><p class="text-muted-foreground text-sm">
            Platform timeout bounds: {saved.defaults.timeout_min_seconds}–{saved.defaults
              .timeout_max_seconds} seconds. Syntax validation never executes submitted code.
          </p></Card.Footer
        ></Card.Root
      >
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Secret references and stages</h2></Card.Title><Card.Description
            >Attach an approved project grant and select its exact value version.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group>
            <Alert.Root
              ><Alert.Title>Agent-accessible values can be exfiltrated</Alert.Title
              ><Alert.Description
                >For every selected stage, malicious repository code or Codex can read and
                exfiltrate the environment value. Stages start unselected.</Alert.Description
              ></Alert.Root
            >
            {#if errors.secrets}<Field.Error>{errors.secrets}</Field.Error>{/if}
            {#each secretRows as row (row.key)}
              {@const grant = grants.find((item) => item.id === row.value.grant_id)}
              <Field.Set
                ><Field.Legend>Secret reference {row.key}</Field.Legend><Field.Group>
                  <Field.Field>
                    <Field.Label for={`secret-grant-${row.key}`}
                      >Approved grant for reference {row.key}</Field.Label
                    >
                    <NativeSelect.Root
                      id={`secret-grant-${row.key}`}
                      value={row.value.grant_id}
                      onchange={(event) => changeGrant(row, event)}
                      disabled={busy}
                      required
                    >
                      <NativeSelect.Option value="">Choose a project grant</NativeSelect.Option>
                      {#if row.value.grant_id && !grant}
                        <NativeSelect.Option value={row.value.grant_id}
                          >Previous grant ({row.value.grant_id})</NativeSelect.Option
                        >
                      {/if}
                      {#each grants as available (available.id)}
                        <NativeSelect.Option
                          value={available.id}
                          disabled={!available.secret.current_version_id}
                          >{grantLabel(available)}</NativeSelect.Option
                        >
                      {/each}
                    </NativeSelect.Root>
                  </Field.Field>
                  {#if row.value.version_id}
                    <Field.Field>
                      <Field.Label for={`secret-version-${row.key}`}
                        >Pinned version for reference {row.key}</Field.Label
                      >
                      <NativeSelect.Root
                        id={`secret-version-${row.key}`}
                        bind:value={row.value.version_id}
                        disabled={busy}
                        required
                      >
                        {#if row.value.version_id !== grant?.secret.current_version_id}
                          <NativeSelect.Option value={row.value.version_id}
                            >Retained version ({row.value.version_id})</NativeSelect.Option
                          >
                        {/if}
                        {#if grant?.secret.current_version_id}
                          <NativeSelect.Option value={grant.secret.current_version_id}
                            >Current version ({grant.secret
                              .current_version_id})</NativeSelect.Option
                          >
                        {/if}
                      </NativeSelect.Root>
                    </Field.Field>
                  {/if}
                  {#if grant?.scope.kind === 'agent_environment' || row.value.environment_name !== null}
                    <Field.Field
                      ><Field.Label for={`secret-env-${row.key}`}
                        >Environment name {row.key}</Field.Label
                      ><Input
                        id={`secret-env-${row.key}`}
                        value={row.value.environment_name ?? ''}
                        oninput={(event) => {
                          row.value.environment_name = optionalText(event);
                        }}
                        disabled={busy}
                        maxlength={128}
                        pattern="[A-Za-z_][A-Za-z0-9_]*"
                        aria-invalid={!!errors.secrets}
                      /><Field.Description
                        >Use letters, digits and underscores, beginning with a letter or underscore.</Field.Description
                      ></Field.Field
                    >
                    <Field.Set
                      ><Field.Legend>Agent-accessible stages for reference {row.key}</Field.Legend
                      ><Field.Group
                        >{#each stages as stage (stage.key)}<Field.Field
                            ><Field.Label for={`secret-stage-${row.key}-${stage.key}`}
                              >{stage.label} access for reference {row.key}</Field.Label
                            ><NativeSelect.Root
                              id={`secret-stage-${row.key}-${stage.key}`}
                              value={row.value.stages.includes(stage.key) ? 'selected' : 'none'}
                              onchange={(event) => stageChanged(row, stage.key, event)}
                              disabled={busy}
                              ><NativeSelect.Option value="none">Not selected</NativeSelect.Option
                              ><NativeSelect.Option
                                value="selected"
                                disabled={grant?.scope.kind === 'agent_environment' &&
                                  !(grant.scope.stages ?? []).includes(stage.key)}
                                >Grant to stage</NativeSelect.Option
                              ></NativeSelect.Root
                            >{#if row.value.stages.includes(stage.key)}<Field.Description
                                >Warning: repository code or Codex in {stage.label} can read and exfiltrate
                                this value.</Field.Description
                              >{/if}</Field.Field
                          >{/each}</Field.Group
                      ></Field.Set
                    >
                  {/if}
                  <Button
                    type="button"
                    variant="outline"
                    disabled={busy}
                    onclick={() => {
                      secretRows = secretRows.filter((item) => item.key !== row.key);
                    }}>Remove reference {row.key}</Button
                  >
                </Field.Group></Field.Set
              >{/each}
          </Field.Group></Card.Content
        ><Card.Footer
          ><Button
            type="button"
            variant="outline"
            onclick={addSecret}
            disabled={busy || !grants.length || secretRows.length >= 100}
            >Add secret reference</Button
          >{#if grantCursor}<Button
              type="button"
              variant="outline"
              disabled={busy}
              onclick={moreGrants}>Load more approved grants</Button
            >{/if}</Card.Footer
        ></Card.Root
      >
      {#if Object.keys(errors).length}<p role="alert" class="text-destructive">
          Correct the highlighted fields before saving.
        </p>{/if}
      <div class="flex flex-wrap gap-3">
        <Button
          type="submit"
          disabled={busy || failure?.code === 'revision_conflict' || Object.keys(errors).length > 0}
          >{#if pending === 'save'}<Spinner data-icon="inline-start" aria-hidden="true" />{/if}Save
          settings revision</Button
        ><Button
          type="button"
          variant="outline"
          disabled={busy}
          onclick={() => {
            discardOpen = true;
          }}>Reload settings</Button
        >
      </div>
    </form>
    {#if managesGrants}
      <ProjectSecretApprovals
        {organizationId}
        {projectId}
        access={projectAccess}
        revision={saved.revision}
        {grants}
        {stages}
        disabled={busy}
        captureCurrent={() => {
          const scope = capture();
          return () => current(scope);
        }}
        onchanged={grantChanged}
      />
    {/if}
    <Card.Root
      ><Card.Header
        ><Card.Title><h2>Revision history</h2></Card.Title><Card.Description
          >Saved settings, mappings and effective defaults remain unchanged in each historical
          revision.</Card.Description
        ></Card.Header
      ><Card.Content>
        {#if history.length}<Item.Group
            >{#each history as revision (revision.id)}<Item.Root variant="outline" role="listitem"
                ><Item.Content
                  ><Item.Title
                    >Revision {revision.number}
                    <Badge variant="outline">project revision {revision.revision}</Badge
                    ></Item.Title
                  ><Item.Description
                    ><time datetime={revision.created_at}>{revision.created_at}</time> · author {revision.author_user_id}</Item.Description
                  ></Item.Content
                ><Item.Actions
                  ><Button
                    type="button"
                    variant="outline"
                    onclick={() => {
                      selectedRevision = revision;
                    }}>View revision {revision.number}</Button
                  ></Item.Actions
                ></Item.Root
              >{/each}</Item.Group
          >{:else}<Empty.Root
            ><Empty.Header
              ><Empty.Title>No saved revisions</Empty.Title><Empty.Description
                >Save this configuration to create the first immutable revision.</Empty.Description
              ></Empty.Header
            ></Empty.Root
          >{/if}
        {#if selectedRevision}<section
            aria-label={`Settings revision ${selectedRevision.number}`}
            class="mt-4 grid gap-3"
          >
            <h3 class="font-semibold">Revision {selectedRevision.number} snapshot</h3>
            <p class="text-muted-foreground">
              This view is read-only. Its effective values use the defaults captured when it was
              saved.
            </p>
            <details open>
              <summary>Effective settings</summary>
              <Textarea
                readonly
                rows={12}
                aria-label="Effective settings JSON"
                class="mt-2 max-h-96 font-mono text-xs"
                value={JSON.stringify(selectedRevision.effective, null, 2)}
              />
            </details>
            <details>
              <summary>Requested overrides and immutable default inputs</summary>
              <Textarea
                readonly
                rows={12}
                aria-label="Requested settings and defaults JSON"
                class="mt-2 max-h-96 font-mono text-xs"
                value={JSON.stringify(
                  {
                    requested: selectedRevision.requested,
                    defaults: selectedRevision.defaults,
                    mappings: selectedRevision.mappings,
                  },
                  null,
                  2,
                )}
              />
            </details>
          </section>{/if}
      </Card.Content><Card.Footer
        >{#if nextCursor}<Button
            type="button"
            variant="outline"
            disabled={busy}
            onclick={moreHistory}>Load older revisions</Button
          >{/if}</Card.Footer
      ></Card.Root
    >
  {/if}
</div>
<AlertDialog.Root bind:open={discardOpen}
  ><AlertDialog.Content
    ><AlertDialog.Header
      ><AlertDialog.Title>Replace unsaved settings?</AlertDialog.Title><AlertDialog.Description
        >Reloading discards this form and loads the current immutable revision. Saved historical
        revisions remain available.</AlertDialog.Description
      ></AlertDialog.Header
    ><AlertDialog.Footer
      ><AlertDialog.Cancel>Keep editing</AlertDialog.Cancel><AlertDialog.Action onclick={reload}
        >Discard edits and reload</AlertDialog.Action
      ></AlertDialog.Footer
    ></AlertDialog.Content
  ></AlertDialog.Root
>
