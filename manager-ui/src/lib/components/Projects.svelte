<script lang="ts">
  import ProjectCodexHealth from '$lib/components/ProjectCodexHealth.svelte';
  import { onDestroy } from 'svelte';
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import type { ResolvedPathname } from '$app/types';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import {
    loadCurrentOrganizations,
    loadOrganization,
    loadAdminOrganization,
    newIdempotencyKey,
    type UiApiResult,
  } from '$lib/api/organizations';
  import {
    loadProjects,
    loadProject,
    loadProjectStatus,
    loadProjectChoices,
    createOwnedProject,
    saveProject,
    changeProjectStatus,
    deleteOwnedProject,
    loadProjectRecovery,
    restoreOwnedProject,
    type ProjectAccess,
  } from '$lib/api/projects';
  import type {
    CurrentUserResponse,
    CurrentOrganizationResponse,
    OrganizationResponse,
    ProjectSummaryResponse,
    ProjectConfigurationResponse,
    ProjectProviderChoiceResponse,
    ProjectMappingsDto,
    RecoverableProjectResponse,
    ProjectChoiceProvider,
    ViewerProjectResponse,
  } from '$lib/api/generated/types.gen';
  import ApiFeedback from './ApiFeedback.svelte';
  import LoadingCard from './LoadingCard.svelte';
  import AdminContextBanner from './AdminContextBanner.svelte';
  import OrganizationSwitcher from './OrganizationSwitcher.svelte';
  import { getBreadcrumbLabelState } from './breadcrumb-context';
  import { Button } from './ui/button';
  import { Badge } from './ui/badge';
  import { Input } from './ui/input';
  import { Spinner } from './ui/spinner';
  import * as Card from './ui/card';
  import * as Field from './ui/field';
  import * as NativeSelect from './ui/native-select';
  import * as Table from './ui/table';
  import * as Empty from './ui/empty';
  import * as Alert from './ui/alert';
  import * as AlertDialog from './ui/alert-dialog';

  let { administrative = false }: { administrative?: boolean } = $props();
  const labels = getBreadcrumbLabelState();
  const organizationId = $derived(page.params.organization_id ?? '');
  const projectId = $derived(page.params.project_id);
  const recoveryView = $derived(page.url.searchParams.get('recover') === '1');
  let user = $state.raw<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let access = $state.raw<CurrentOrganizationResponse>();
  let organization = $state.raw<OrganizationResponse>();
  let projects = $state.raw<ProjectSummaryResponse[]>([]);
  let nextCursor = $state<string>();
  let createdProject = $state.raw<ProjectSummaryResponse>();
  let configuration = $state.raw<ProjectConfigurationResponse>();
  let operational = $state.raw<ViewerProjectResponse>();
  let recoverable = $state.raw<RecoverableProjectResponse>();
  let planeChoices = $state.raw<ProjectProviderChoiceResponse[]>([]);
  let githubChoices = $state.raw<ProjectProviderChoiceResponse[]>([]);
  let planeCursor = $state<string>();
  let githubCursor = $state<string>();
  let planeSelection = $state('');
  let githubSelection = $state('');
  let createName = $state('');
  let createKey = $state<string>();
  let editName = $state('');
  let recoveryId = $state('');
  let reason = $state('');
  let authorizedReason = $state('');
  let typedName = $state('');
  let dialogOpen = $state(false);
  let dialogAction = $state<'delete' | 'disable'>('delete');
  let pending = $state<string>();
  let loading = $state(true);
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let generation = 0;
  const busy = $derived(loading || pending !== undefined);
  const canOwn = $derived(
    administrative
      ? user?.platform_administrator === true && authorizedReason !== ''
      : access?.role === 'owner' && access.state === 'active',
  );
  const canConfigure = $derived(configuration !== undefined);
  const project = $derived(configuration?.project ?? operational);
  const projectAccess: ProjectAccess = $derived(
    administrative ? { administrative: true, reason: authorizedReason } : { administrative: false },
  );
  type Scope = {
    organizationId: string;
    generation: number;
    pathname: string;
    search: string;
    access: ProjectAccess;
  };
  function capture(): Scope {
    return {
      organizationId,
      generation,
      pathname: page.url.pathname,
      search: page.url.search,
      access: projectAccess,
    };
  }
  function current(scope: Scope): boolean {
    return (
      scope.generation === generation &&
      scope.organizationId === organizationId &&
      scope.pathname === page.url.pathname &&
      scope.search === page.url.search &&
      (!scope.access.administrative || scope.access.reason === authorizedReason)
    );
  }
  function resetContent() {
    projects = [];
    nextCursor = undefined;
    configuration = undefined;
    operational = undefined;
    recoverable = undefined;
    createdProject = undefined;
    planeChoices = [];
    githubChoices = [];
    planeCursor = undefined;
    githubCursor = undefined;
    planeSelection = '';
    githubSelection = '';
    createName = '';
    createKey = undefined;
    editName = '';
    recoveryId = '';
    pending = undefined;
    dialogOpen = false;
    typedName = '';
    failure = undefined;
    success = undefined;
  }
  function rejected<T>(result: UiApiResult<T>, scope: Scope) {
    if (!current(scope) || result.ok) return;
    if (result.status === 401) {
      void goto(resolve('/login'), { replaceState: true });
      return;
    }
    if (result.status === 403 || result.status === 404) resetContent();
    failure = result.failure;
  }
  function projectHref(id?: string, recovery = false): ResolvedPathname {
    return administrative
      ? id
        ? resolve(
            recovery
              ? '/admin/organizations/[organization_id]/projects/[project_id]?recover=1'
              : '/admin/organizations/[organization_id]/projects/[project_id]',
            {
              organization_id: organizationId,
              project_id: id,
            },
          )
        : resolve('/admin/organizations/[organization_id]/projects', {
            organization_id: organizationId,
          })
      : id
        ? resolve(
            recovery
              ? '/organizations/[organization_id]/projects/[project_id]?recover=1'
              : '/organizations/[organization_id]/projects/[project_id]',
            {
              organization_id: organizationId,
              project_id: id,
            },
          )
        : resolve('/organizations/[organization_id]/projects', { organization_id: organizationId });
  }
  function navigateProject(id: string, recovery = false) {
    return goto(
      administrative
        ? resolve(
            recovery
              ? '/admin/organizations/[organization_id]/projects/[project_id]?recover=1'
              : '/admin/organizations/[organization_id]/projects/[project_id]',
            { organization_id: organizationId, project_id: id },
          )
        : resolve(
            recovery
              ? '/organizations/[organization_id]/projects/[project_id]?recover=1'
              : '/organizations/[organization_id]/projects/[project_id]',
            { organization_id: organizationId, project_id: id },
          ),
    );
  }
  const key = (choice: { connection_id: string; external_id: string }) =>
    `${choice.connection_id}/${choice.external_id}`;
  const planeKey = (mapping: ProjectMappingsDto) =>
    `${mapping.plane_connection_id}/${mapping.plane_project_id}`;
  const githubKey = (mapping: ProjectMappingsDto) =>
    `${mapping.github_connection_id}/${mapping.github_repository_id}`;
  function applyConfiguration(value: ProjectConfigurationResponse) {
    configuration = value;
    operational = undefined;
    editName = value.project.display_name;
    planeSelection = value.mappings ? planeKey(value.mappings) : '';
    githubSelection = value.mappings ? githubKey(value.mappings) : '';
  }
  function merge<T>(before: T[], incoming: T[], identity: (value: T) => string): T[] {
    const merged = [...before];
    for (const item of incoming) {
      const index = merged.findIndex((existing) => identity(existing) === identity(item));
      if (index < 0) merged.push(item);
      else merged[index] = item;
    }
    return merged;
  }
  async function loadContent(scope: Scope) {
    const id = projectId;
    if (!id) {
      const response = await loadProjects(scope.organizationId, scope.access);
      if (!current(scope)) return;
      if (!response.ok) {
        rejected(response, scope);
        return;
      }
      projects = response.value.items;
      nextCursor = response.value.next_cursor ?? undefined;
      return;
    }
    if (recoveryView) {
      const response = await loadProjectRecovery(scope.organizationId, id, scope.access);
      if (!current(scope)) return;
      if (!response.ok) {
        rejected(response, scope);
        return;
      }
      recoverable = response.value;
      return;
    }
    const response = await loadProject(scope.organizationId, id, scope.access);
    if (!current(scope)) return;
    if (!response.ok) {
      if (!administrative && response.status === 403) {
        const status = await loadProjectStatus(id);
        if (!current(scope)) return;
        if (!status.ok) {
          rejected(status, scope);
          return;
        }
        operational = status.value;
        return;
      }
      rejected(response, scope);
      return;
    }
    applyConfiguration(response.value);
    const [plane, github] = await Promise.all([
      loadProjectChoices(scope.organizationId, id, scope.access, 'plane'),
      loadProjectChoices(scope.organizationId, id, scope.access, 'github'),
    ]);
    if (!current(scope)) return;
    if (!plane.ok) {
      rejected(plane, scope);
      return;
    }
    if (!github.ok) {
      rejected(github, scope);
      return;
    }
    planeChoices = plane.value.items;
    planeCursor = plane.value.next_cursor ?? undefined;
    githubChoices = github.value.items;
    githubCursor = github.value.next_cursor ?? undefined;
  }
  async function initialize() {
    generation += 1;
    resetContent();
    organization = undefined;
    access = undefined;
    user = undefined;
    organizations = [];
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
      organizations = merge(organizations, response.value.items, (item) => item.id);
      access = organizations.find((item) => item.id === scope.organizationId);
      cursor = response.value.next_cursor ?? undefined;
    } while (!access && cursor);
    const response = await loadOrganization(scope.organizationId);
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      loading = false;
      return;
    }
    organization = response.value;
    labels.set(page.url.pathname, organization.display_name);
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function authorizeAdmin(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !user?.platform_administrator || !reason.trim()) return;
    generation += 1;
    resetContent();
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
    labels.set(page.url.pathname, organization.display_name);
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function refresh() {
    if (busy) return;
    generation += 1;
    resetContent();
    loading = true;
    const scope = capture();
    await loadContent(scope);
    if (!current(scope)) return;
    loading = false;
  }
  async function moreProjects() {
    if (busy || !nextCursor) return;
    const scope = capture();
    pending = 'more';
    const response = await loadProjects(scope.organizationId, scope.access, nextCursor);
    if (!current(scope)) return;
    if (response.ok) {
      projects = merge(projects, response.value.items, (item) => item.id);
      nextCursor = response.value.next_cursor ?? undefined;
    } else rejected(response, scope);
    pending = undefined;
  }
  async function create(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !canOwn) return;
    const scope = capture();
    pending = 'create';
    failure = undefined;
    success = undefined;
    createKey ??= newIdempotencyKey();
    const response = await createOwnedProject(
      scope.organizationId,
      scope.access,
      createName,
      createKey,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      pending = undefined;
      return;
    }
    createdProject = response.value;
    createName = '';
    createKey = undefined;
    const refreshed = await loadProjects(scope.organizationId, scope.access);
    if (!current(scope)) return;
    if (refreshed.ok) {
      projects = refreshed.value.items;
      nextCursor = refreshed.value.next_cursor ?? undefined;
      success = 'Project created as a draft.';
    } else rejected(refreshed, scope);
    pending = undefined;
  }
  async function moreChoices(provider: ProjectChoiceProvider) {
    const cursor = provider === 'plane' ? planeCursor : githubCursor;
    if (busy || !projectId || !cursor) return;
    const scope = capture();
    const id = projectId;
    pending = provider;
    const response = await loadProjectChoices(
      scope.organizationId,
      id,
      scope.access,
      provider,
      cursor,
    );
    if (!current(scope)) return;
    if (response.ok) {
      if (provider === 'plane') {
        planeChoices = merge(planeChoices, response.value.items, key);
        planeCursor = response.value.next_cursor ?? undefined;
      } else {
        githubChoices = merge(githubChoices, response.value.items, key);
        githubCursor = response.value.next_cursor ?? undefined;
      }
    } else rejected(response, scope);
    pending = undefined;
  }
  function selectedMappings(): ProjectMappingsDto | null | undefined {
    if (!planeSelection && !githubSelection) return null;
    const existing = configuration?.mappings;
    const plane = planeChoices.find((item) => key(item) === planeSelection);
    const github = githubChoices.find((item) => key(item) === githubSelection);
    const planeValues =
      existing && planeKey(existing) === planeSelection
        ? {
            plane_connection_id: existing.plane_connection_id,
            plane_discovery_id: existing.plane_discovery_id,
            plane_workspace: existing.plane_workspace,
            plane_project_id: existing.plane_project_id,
          }
        : plane?.plane_discovery_id && plane.plane_workspace
          ? {
              plane_connection_id: plane.connection_id,
              plane_discovery_id: plane.plane_discovery_id,
              plane_workspace: plane.plane_workspace,
              plane_project_id: plane.external_id,
            }
          : undefined;
    const githubValues = github
      ? { github_connection_id: github.connection_id, github_repository_id: github.external_id }
      : existing && githubKey(existing) === githubSelection
        ? {
            github_connection_id: existing.github_connection_id,
            github_repository_id: existing.github_repository_id,
          }
        : undefined;
    return planeValues && githubValues ? { ...planeValues, ...githubValues } : undefined;
  }
  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !configuration || !projectId) return;
    const mappings = selectedMappings();
    if (mappings === undefined) {
      failure = {
        code: 'validation_failed',
        message: 'Choose both a Plane project and a GitHub repository.',
      };
      return;
    }
    const scope = capture();
    const id = projectId;
    pending = 'save';
    failure = undefined;
    success = undefined;
    const response = await saveProject(
      scope.organizationId,
      id,
      scope.access,
      configuration.project.revision,
      { display_name: editName, mappings },
      () => current(scope),
    );
    if (!current(scope)) return;
    if (response.ok) {
      applyConfiguration(response.value);
      success = 'Project configuration saved.';
    } else rejected(response, scope);
    pending = undefined;
  }
  async function changeState(action: 'enable' | 'disable') {
    if (busy || !configuration || !projectId) return;
    const scope = capture();
    const id = projectId;
    pending = action;
    failure = undefined;
    success = undefined;
    const response = await changeProjectStatus(
      scope.organizationId,
      id,
      scope.access,
      configuration.project.revision,
      action,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (response.ok) {
      configuration = { ...configuration, project: response.value };
      success =
        action === 'disable'
          ? 'Project disabled. Queued work is canceled; active work may finish.'
          : 'Project enabled.';
      dialogOpen = false;
    } else rejected(response, scope);
    pending = undefined;
  }
  async function remove() {
    if (
      busy ||
      !canOwn ||
      !configuration ||
      !projectId ||
      typedName !== configuration.project.display_name
    )
      return;
    const scope = capture();
    const id = projectId;
    pending = 'delete';
    failure = undefined;
    const response = await deleteOwnedProject(
      scope.organizationId,
      id,
      scope.access,
      configuration.project.revision,
      typedName,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      pending = undefined;
      return;
    }
    configuration = undefined;
    operational = undefined;
    planeChoices = [];
    githubChoices = [];
    typedName = '';
    dialogOpen = false;
    await navigateProject(id, true);
    if (!current(scope)) return;
  }
  async function restore() {
    if (busy || !canOwn || !recoverable || !projectId) return;
    const scope = capture();
    const id = projectId;
    pending = 'restore';
    failure = undefined;
    const response = await restoreOwnedProject(
      scope.organizationId,
      id,
      scope.access,
      recoverable.revision,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!response.ok) {
      rejected(response, scope);
      pending = undefined;
      return;
    }
    await navigateProject(id);
    if (!current(scope)) return;
  }
  function recover(event: SubmitEvent) {
    event.preventDefault();
    if (!busy && canOwn && recoveryId) void navigateProject(recoveryId, true);
  }
  function openDialog(action: 'delete' | 'disable') {
    typedName = '';
    dialogAction = action;
    dialogOpen = true;
  }
  const blockerLabels: Record<string, string> = {
    provider_mappings_missing: 'Select a Plane project and GitHub repository.',
    plane_selection_unavailable: 'Refresh the selected Plane connection and project discovery.',
    github_selection_unavailable: 'Verify the selected GitHub repository and permissions.',
    settings_validation_pending: 'Validate project settings and scripts.',
    plane_setup_pending: 'Run project setup to verify Plane labels and state mappings.',
    plane_labels_missing: 'Resolve missing or duplicate labels in project setup.',
    plane_states_invalid: 'Choose Started and Completed states from the selected Plane project.',
    plane_webhook_secret_missing: 'Save the one-time Plane webhook signing secret.',
    plane_webhook_unverified: 'Send a signed delivery from Plane, then refresh setup status.',
    plane_ingestion_pending: 'Durable Plane event ingestion is unavailable.',
    codex_credential_pending: 'Connect and verify a healthy Codex credential.',
    machine_selection_pending: 'Select and verify a machine.',
    secret_validation_pending: 'Validate project secret grants.',
  };
  beforeNavigate(() => {
    generation += 1;
    resetContent();
    loading = true;
  });
  afterNavigate(() => {
    void initialize();
  });
  onDestroy(() => {
    generation += 1;
  });
</script>

<svelte:head
  ><title
    >{recoveryView ? 'Recover project' : projectId ? 'Project configuration' : 'Projects'} — Linex AI</title
  ></svelte:head
>

<div class="grid gap-6">
  {#if administrative}<AdminContextBanner
      description="Project administration is scoped to this organization. Every protected read and change is audited with your reason."
      returnHref={resolve('/admin/organizations')}
      returnLabel="Organization administration"
    />
  {:else if organizations.length}<OrganizationSwitcher
      {organizations}
      currentId={organizationId}
      destination="projects"
    />{/if}
  <header class="grid gap-2">
    <h1 class="text-2xl font-semibold tracking-tight break-words">
      {recoveryView
        ? 'Recover project'
        : projectId
          ? (project?.display_name ?? 'Project')
          : 'Projects'}
    </h1>
    <p class="text-muted-foreground">
      {organization?.display_name ?? 'Organization'} · {organizationId}
    </p>
  </header>
  <nav aria-label="Project navigation" class="flex flex-wrap gap-2">
    {#if projectId && canConfigure && !recoveryView}
      <Button
        href={administrative
          ? resolve('/admin/organizations/[organization_id]/projects/[project_id]/setup', {
              organization_id: organizationId,
              project_id: projectId,
            })
          : resolve('/organizations/[organization_id]/projects/[project_id]/setup', {
              organization_id: organizationId,
              project_id: projectId,
            })}
        variant="outline">Setup and readiness</Button
      >
      <Button
        href={administrative
          ? resolve('/admin/organizations/[organization_id]/projects/[project_id]/settings', {
              organization_id: organizationId,
              project_id: projectId,
            })
          : resolve('/organizations/[organization_id]/projects/[project_id]/settings', {
              organization_id: organizationId,
              project_id: projectId,
            })}
        variant="outline">Settings and history</Button
      >
    {/if}
    <Button href={projectHref()} variant="outline">All projects</Button><Button
      href={administrative
        ? resolve('/admin/organizations/[organization_id]', { organization_id: organizationId })
        : resolve('/organizations/[organization_id]', { organization_id: organizationId })}
      variant="outline">Organization</Button
    >
  </nav>
  <ApiFeedback {failure} {success} onRefresh={refresh} />
  {#if loading}<LoadingCard label="Loading projects" />
  {:else if administrative && user?.platform_administrator && !organization}
    <form onsubmit={authorizeAdmin}>
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Enter an administrative reason</h2></Card.Title><Card.Description
            >Use a concrete, non-secret reason for accessing this organization.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="project-admin-reason">Administrative reason</Field.Label><Input
                id="project-admin-reason"
                required
                maxlength={500}
                bind:value={reason}
              /></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer><Button type="submit" disabled={busy}>Open projects</Button></Card.Footer
        ></Card.Root
      >
    </form>
  {:else if organization}
    {#if !projectId}
      {#if canOwn}<form onsubmit={create}>
          <Card.Root
            ><Card.Header
              ><Card.Title><h2>Create a project</h2></Card.Title><Card.Description
                >A new project starts as a draft and cannot schedule work.</Card.Description
              ></Card.Header
            ><Card.Content
              ><Field.Group
                ><Field.Field
                  ><Field.Label for="project-create-name">Project name</Field.Label><Input
                    id="project-create-name"
                    required
                    maxlength={120}
                    bind:value={createName}
                    disabled={busy}
                    oninput={() => {
                      createKey = undefined;
                    }}
                  /></Field.Field
                ></Field.Group
              ></Card.Content
            ><Card.Footer
              ><Button type="submit" disabled={busy}
                >{#if pending === 'create'}<Spinner
                    data-icon="inline-start"
                    aria-hidden="true"
                  />{/if}Create project</Button
              ></Card.Footer
            ></Card.Root
          >
        </form>{/if}
      {#if createdProject}<Button href={projectHref(createdProject.id)} variant="outline"
          >Open {createdProject.display_name} · {createdProject.id}</Button
        >{/if}
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Projects you can access</h2></Card.Title><Card.Description
            >Names may repeat. Project IDs identify each automation configuration.</Card.Description
          ></Card.Header
        ><Card.Content>
          {#if projects.length}<Table.Root
              ><Table.Header
                ><Table.Row
                  ><Table.Head>Project</Table.Head><Table.Head>State</Table.Head><Table.Head
                    >Action</Table.Head
                  ></Table.Row
                ></Table.Header
              ><Table.Body
                >{#each projects as item (item.id)}<Table.Row
                    ><Table.Cell
                      ><p>{item.display_name}</p>
                      <p class="text-muted-foreground font-mono text-xs break-all">
                        {item.id}
                      </p></Table.Cell
                    ><Table.Cell><Badge variant="outline">{item.state}</Badge></Table.Cell
                    ><Table.Cell
                      ><Button
                        href={projectHref(item.id)}
                        variant="outline"
                        size="sm"
                        aria-label={`Open ${item.display_name} · ${item.id}`}>Open project</Button
                      ></Table.Cell
                    ></Table.Row
                  >{/each}</Table.Body
              ></Table.Root
            >
          {:else if !failure}<Empty.Root
              ><Empty.Header
                ><Empty.Title>No accessible projects</Empty.Title><Empty.Description
                  >Owners can create projects. Members see only projects assigned to them.</Empty.Description
                ></Empty.Header
              ></Empty.Root
            >{/if}
        </Card.Content><Card.Footer
          >{#if nextCursor}<Button variant="outline" disabled={busy} onclick={moreProjects}
              >Load more projects</Button
            >{/if}<Button variant="ghost" disabled={busy} onclick={refresh}>Refresh projects</Button
          ></Card.Footer
        ></Card.Root
      >
      {#if canOwn}<form onsubmit={recover}>
          <Card.Root
            ><Card.Header
              ><Card.Title><h2>Recover a deleted project</h2></Card.Title><Card.Description
                >Use the project ID from its deletion confirmation or saved recovery URL. Recovery
                is available for seven days.</Card.Description
              ></Card.Header
            ><Card.Content
              ><Field.Group
                ><Field.Field
                  ><Field.Label for="project-recovery-id">Deleted project ID</Field.Label><Input
                    id="project-recovery-id"
                    required
                    maxlength={36}
                    bind:value={recoveryId}
                    disabled={busy}
                  /></Field.Field
                ></Field.Group
              ></Card.Content
            ><Card.Footer
              ><Button type="submit" variant="outline" disabled={busy}>Inspect recovery</Button
              ></Card.Footer
            ></Card.Root
          >
        </form>{/if}
    {:else if recoverable}
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>{recoverable.display_name}</h2></Card.Title><Card.Description
            >{recoverable.id}</Card.Description
          ></Card.Header
        ><Card.Content
          ><p>
            Ordinary access and scheduling are denied. Work is canceled and project grants are
            revoked.
          </p>
          <p class="mt-3">
            Recovery deadline: <time datetime={recoverable.recovery_deadline}
              >{recoverable.recovery_deadline}</time
            >
          </p>
          <p class="text-muted-foreground mt-3">
            Restore returns this project to disabled. Canceled work and revoked grants stay revoked.
          </p></Card.Content
        ><Card.Footer
          ><Button disabled={busy || !canOwn} onclick={restore}
            >{#if pending === 'restore'}<Spinner
                data-icon="inline-start"
                aria-hidden="true"
              />{/if}Restore disabled project</Button
          ></Card.Footer
        ></Card.Root
      >
    {:else if project}
      <div class="flex flex-wrap items-center gap-3">
        <Badge variant="outline">{project.state}</Badge><span
          class="text-muted-foreground font-mono text-xs break-all">{project.id}</span
        >
      </div>
      {#if configuration && canConfigure}
        {#if !administrative}
          <ProjectCodexHealth {organizationId} projectId={project.id} />
        {/if}
        <form onsubmit={save}>
          <Card.Root
            ><Card.Header
              ><Card.Title><h2>Project configuration</h2></Card.Title><Card.Description
                >Select one Plane project and one GitHub repository. Disable an enabled project
                before remapping. Remapping is blocked while tasks are nonterminal.</Card.Description
              ></Card.Header
            ><Card.Content
              ><Field.Group>
                <Field.Field
                  ><Field.Label for="project-edit-name">Project name</Field.Label><Input
                    id="project-edit-name"
                    required
                    maxlength={120}
                    bind:value={editName}
                    disabled={busy}
                  /></Field.Field
                >
                <Field.Field
                  ><Field.Label for="project-plane">Plane project</Field.Label><NativeSelect.Root
                    id="project-plane"
                    class="w-full min-w-0"
                    bind:value={planeSelection}
                    disabled={busy || project.state === 'enabled'}
                    required={githubSelection !== ''}
                    ><NativeSelect.Option value="">Not selected</NativeSelect.Option
                    >{#if configuration.mappings && !planeChoices.some((item) => key(item) === planeKey(configuration!.mappings!))}<NativeSelect.Option
                        value={planeKey(configuration.mappings)}
                        >Current selection · {configuration.mappings.plane_workspace} · {configuration
                          .mappings.plane_project_id} · {configuration.mappings
                          .plane_connection_id}</NativeSelect.Option
                      >{/if}{#each planeChoices as item (key(item))}<NativeSelect.Option
                        value={key(item)}
                        >{item.display_name} · {item.external_id} · {item.connection_name} · {item.connection_id}</NativeSelect.Option
                      >{/each}</NativeSelect.Root
                  ><Field.Description
                    >Only current complete discovery snapshots are offered.</Field.Description
                  >{#if planeCursor}<Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onclick={() => moreChoices('plane')}>Load more Plane projects</Button
                    >{/if}</Field.Field
                >
                <Field.Field
                  ><Field.Label for="project-github">GitHub repository</Field.Label
                  ><NativeSelect.Root
                    id="project-github"
                    class="w-full min-w-0"
                    bind:value={githubSelection}
                    disabled={busy || project.state === 'enabled'}
                    required={planeSelection !== ''}
                    ><NativeSelect.Option value="">Not selected</NativeSelect.Option
                    >{#if configuration.mappings && !githubChoices.some((item) => key(item) === githubKey(configuration!.mappings!))}<NativeSelect.Option
                        value={githubKey(configuration.mappings)}
                        >Current selection · {configuration.mappings.github_repository_id} · {configuration
                          .mappings.github_connection_id}</NativeSelect.Option
                      >{/if}{#each githubChoices as item (key(item))}<NativeSelect.Option
                        value={key(item)}
                        >{item.display_name} · {item.external_id} · {item.connection_name} · {item.connection_id}</NativeSelect.Option
                      >{/each}</NativeSelect.Root
                  ><Field.Description
                    >Multiple projects can select the same repository. Task, branch and pull-request
                    identity determine routing.</Field.Description
                  >{#if githubCursor}<Button
                      type="button"
                      variant="outline"
                      size="sm"
                      disabled={busy}
                      onclick={() => moreChoices('github')}>Load more GitHub repositories</Button
                    >{/if}</Field.Field
                >
              </Field.Group></Card.Content
            ><Card.Footer
              ><Button type="submit" disabled={busy}
                >{#if pending === 'save'}<Spinner
                    data-icon="inline-start"
                    aria-hidden="true"
                  />{/if}Save project</Button
              ></Card.Footer
            ></Card.Root
          >
        </form>
        <Card.Root
          ><Card.Header
            ><Card.Title><h2>Readiness and lifecycle</h2></Card.Title><Card.Description
              >Enabling requires every prerequisite to be independently verified.</Card.Description
            ></Card.Header
          ><Card.Content
            >{#if configuration.readiness_blockers.length}<Alert.Root
                ><Alert.Title>Project cannot be enabled</Alert.Title><Alert.Description
                  ><ul class="list-disc pl-5">
                    {#each configuration.readiness_blockers as blocker (blocker)}<li>
                        {blockerLabels[blocker] ?? 'Complete the outstanding project requirement.'}
                      </li>{/each}
                  </ul></Alert.Description
                ></Alert.Root
              >{:else}<p>All readiness requirements have been verified.</p>{/if}</Card.Content
          ><Card.Footer class="flex flex-wrap gap-2"
            ><Button
              disabled={busy ||
                project.state === 'enabled' ||
                configuration.readiness_blockers.length > 0}
              onclick={() => changeState('enable')}>Enable project</Button
            >{#if project.state !== 'disabled'}<Button
                variant="outline"
                disabled={busy}
                onclick={() => openDialog('disable')}>Disable project</Button
              >{/if}{#if canOwn}<Button
                variant="destructive"
                disabled={busy}
                onclick={() => openDialog('delete')}>Delete project</Button
              >{/if}</Card.Footer
          ></Card.Root
        >
      {:else}<Card.Root
          ><Card.Header
            ><Card.Title><h2>Project status</h2></Card.Title><Card.Description
              >Your current role permits operational metadata. Configuration requires Operator or
              Owner authority.</Card.Description
            ></Card.Header
          ><Card.Content
            ><p>
              Created <time datetime={project.created_at}>{project.created_at}</time>
            </p></Card.Content
          ></Card.Root
        >{/if}
    {/if}
  {/if}
</div>

<AlertDialog.Root bind:open={dialogOpen}
  ><AlertDialog.Content
    ><AlertDialog.Header
      ><AlertDialog.Title
        >{dialogAction === 'delete' ? 'Delete project?' : 'Disable project?'}</AlertDialog.Title
      ><AlertDialog.Description
        >{#if dialogAction === 'delete'}Immediately deny project access and scheduling, cancel
          queued and active work, and revoke project grants. Metadata is recoverable for seven days.
          Organization connections remain available.{:else}Stop new work and cancel queued work.
          Active work may finish.{/if}</AlertDialog.Description
      ></AlertDialog.Header
    >{#if dialogAction === 'delete'}<Field.Group
        ><Field.Field
          ><Field.Label for="project-typed-name"
            >Type {project?.display_name} to confirm</Field.Label
          ><Input
            id="project-typed-name"
            autocomplete="off"
            bind:value={typedName}
            disabled={busy}
          /><Field.Description>Project ID: {project?.id}</Field.Description></Field.Field
        ></Field.Group
      >{/if}<AlertDialog.Footer
      ><AlertDialog.Cancel disabled={busy}>Cancel</AlertDialog.Cancel><Button
        variant={dialogAction === 'delete' ? 'destructive' : 'default'}
        disabled={busy || (dialogAction === 'delete' && typedName !== project?.display_name)}
        onclick={() => (dialogAction === 'delete' ? remove() : changeState('disable'))}
        >{#if pending === 'delete' || pending === 'disable'}<Spinner
            data-icon="inline-start"
            aria-hidden="true"
          />{/if}{dialogAction === 'delete'
          ? 'Confirm project deletion'
          : 'Confirm disable'}</Button
      ></AlertDialog.Footer
    ></AlertDialog.Content
  ></AlertDialog.Root
>
