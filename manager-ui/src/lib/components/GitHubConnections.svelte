<script lang="ts">
  import { tick } from 'svelte';
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentUserResponse,
    CurrentOrganizationResponse,
    OrganizationResponse,
    GitConnectionResponse,
    GitRepositoryResponse,
    GitOperationResponse,
    GitAuthorizationResponse,
  } from '$lib/api/generated/types.gen';
  import {
    loadCurrentOrganizations,
    loadAdminOrganization,
    newIdempotencyKey,
  } from '$lib/api/organizations';
  import {
    beginGitInstallation,
    refreshGitInstallationSelection,
    loadGitConnections,
    loadGitConnection,
    loadGitRepositories,
    checkGitRepository,
    deleteGitConnection,
    loadGitOperation,
    gitHealthLabels,
    gitHealthGuidance,
    validGitHubAuthorizationUrl,
    type GitAccess,
  } from '$lib/api/github-connections';
  import type { UiApiResult } from '$lib/api/organizations';
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
  import { getBreadcrumbLabelState } from '$lib/components/breadcrumb-context';
  import { Button } from '$lib/components/ui/button';
  import { Badge } from '$lib/components/ui/badge';
  import { Input } from '$lib/components/ui/input';
  import { Textarea } from '$lib/components/ui/textarea';
  import { Spinner } from '$lib/components/ui/spinner';
  import * as Alert from '$lib/components/ui/alert';
  import * as Card from '$lib/components/ui/card';
  import * as Empty from '$lib/components/ui/empty';
  import * as Field from '$lib/components/ui/field';
  import * as NativeSelect from '$lib/components/ui/native-select';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';

  let { administrative = false }: { administrative?: boolean } = $props();
  const breadcrumbs = getBreadcrumbLabelState();
  const organizationId = $derived(page.params.organization_id ?? '');
  type Scope = {
    organizationId: string;
    generation: number;
    pathname: string;
    administrative: boolean;
    reason: string;
    connectionId?: string;
  };
  let generation = 0;
  let user = $state<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let access = $state<CurrentOrganizationResponse>();
  let organization = $state<OrganizationResponse>();
  let reason = $state('');
  let authorizedReason = $state('');
  let connections = $state.raw<GitConnectionResponse[]>([]);
  let nextCursor = $state<string>();
  let authorizationAvailable = $state<boolean>();
  let authorityRevoked = $state(false);
  let selectedId = $state('');
  let detail = $state<GitConnectionResponse>();
  let repositories = $state.raw<GitRepositoryResponse[]>([]);
  let repositoryCursor = $state<string>();
  let repositoryId = $state('');
  let operation = $state<GitOperationResponse>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let loading = $state(true);
  let pending = $state<string>();
  let displayName = $state('');
  let installationId = $state('');
  let removeOpen = $state(false);
  let connectionSelect = $state<HTMLSelectElement | null>(null);
  let nameInput = $state<HTMLInputElement | null>(null);
  const busy = $derived(pending !== undefined);
  const canManage = $derived(
    !authorityRevoked &&
      (administrative
        ? user?.platform_administrator === true &&
          organization?.state === 'active' &&
          authorizedReason !== ''
        : access?.role === 'owner' && access.state === 'active'),
  );
  const selected = $derived(detail?.id === selectedId ? detail : undefined);
  const selectedRepository = $derived(repositories.find((item) => item.id === repositoryId));
  const gitAccess: GitAccess = $derived(
    administrative ? { administrative: true, reason: authorizedReason } : { administrative: false },
  );

  function capture(connectionId?: string): Scope {
    return {
      organizationId,
      generation,
      pathname: page.url.pathname,
      administrative,
      reason: authorizedReason,
      connectionId,
    };
  }
  function current(scope: Scope): boolean {
    return (
      scope.generation === generation &&
      scope.organizationId === organizationId &&
      scope.pathname === page.url.pathname &&
      scope.administrative === administrative &&
      scope.reason === authorizedReason &&
      (scope.connectionId === undefined || selectedId === scope.connectionId)
    );
  }
  function reset() {
    user = undefined;
    access = undefined;
    organization = undefined;
    organizations = [];
    reason = '';
    authorizedReason = '';
    connections = [];
    nextCursor = undefined;
    selectedId = '';
    detail = undefined;
    repositories = [];
    repositoryCursor = undefined;
    repositoryId = '';
    operation = undefined;
    failure = undefined;
    success = undefined;
    pending = undefined;
    displayName = '';
    installationId = '';
    removeOpen = false;
    authorizationAvailable = undefined;
    authorityRevoked = false;
  }
  function merge<T extends { id: string }>(rows: T[], incoming: T[]): T[] {
    const merged = [...rows];
    for (const item of incoming) {
      const index = merged.findIndex((row) => row.id === item.id);
      if (index === -1) merged.push(item);
      else merged[index] = item;
    }
    return merged;
  }

  async function rejected(result: { failure: SafeApiFailure; status?: number }, scope: Scope) {
    if (!current(scope)) return;
    if (result.status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      if (!current(scope)) return;
      return;
    }
    if (result.status === 403 && result.failure.code !== 'csrf_validation_failed') {
      authorityRevoked = true;
      connections = [];
      nextCursor = undefined;
      authorizationAvailable = undefined;
      selectedId = '';
      detail = undefined;
      repositories = [];
      repositoryId = '';
      repositoryCursor = undefined;
      operation = undefined;
      pending = undefined;
      success = undefined;
      removeOpen = false;
      if (administrative) organization = undefined;
    } else if (result.status === 404 && scope.connectionId) {
      selectedId = '';
      detail = undefined;
      repositories = [];
      repositoryId = '';
      operation = undefined;
      pending = undefined;
      success = undefined;
    }
    failure = result.failure;
  }
  async function loadWorkspace() {
    generation += 1;
    reset();
    const scope = capture();
    loading = true;
    const identity = await loadCurrentUser().catch(() => undefined);
    if (!current(scope)) return;
    if (!identity?.data) {
      await rejected(
        { failure: safeApiFailure(identity?.error), status: identity?.response?.status },
        scope,
      );
      if (!current(scope)) return;
      loading = false;
      return;
    }
    user = identity.data;
    if (administrative) {
      loading = false;
      return;
    }
    let cursor: string | undefined;
    let loaded: CurrentOrganizationResponse[] = [];
    do {
      const result = await loadCurrentOrganizations(cursor);
      if (!current(scope)) return;
      if (!result.ok) {
        await rejected(result, scope);
        if (!current(scope)) return;
        loading = false;
        return;
      }
      loaded = merge(loaded, result.value.items);
      cursor = result.value.next_cursor ?? undefined;
    } while (!loaded.some((item) => item.id === scope.organizationId) && cursor);
    organizations = loaded;
    access = loaded.find((item) => item.id === scope.organizationId);
    if (access) breadcrumbs.set(page.url.pathname, access.display_name);
    if (!access) failure = { code: 'not_found', message: 'The requested resource is unavailable.' };
    if (canManage) {
      await reloadConnections(scope);
      if (!current(scope)) return;
    }
    loading = false;
  }
  async function openAdministration(event: SubmitEvent) {
    event.preventDefault();
    if (!user?.platform_administrator || busy || !reason.trim()) return;
    generation += 1;
    authorizedReason = reason.trim();
    const scope = capture();
    pending = 'open';
    failure = undefined;
    const result = await loadAdminOrganization(scope.organizationId, scope.reason);
    if (!current(scope)) return;
    if (!result.ok) {
      await rejected(result, scope);
      if (!current(scope)) return;
      pending = undefined;
      return;
    }
    organization = result.value;
    authorityRevoked = false;
    breadcrumbs.set(page.url.pathname, organization.display_name);
    if (canManage) {
      await reloadConnections(scope);
      if (!current(scope)) return;
    }
    pending = undefined;
  }
  async function reloadConnections(scope: Scope) {
    const result = await loadGitConnections(scope.organizationId, gitAccess);
    if (!current(scope)) return;
    if (!result.ok) {
      await rejected(result, scope);
      if (!current(scope)) return;
      return;
    }
    connections = result.value.items;
    nextCursor = result.value.next_cursor ?? undefined;
    authorizationAvailable = result.value.authorization_available;
    if (selectedId && !connections.some((item) => item.id === selectedId)) {
      selectedId = '';
      detail = undefined;
      repositories = [];
      repositoryId = '';
      repositoryCursor = undefined;
      operation = undefined;
    }
  }
  async function loadMore() {
    if (!nextCursor || busy) return;
    const scope = capture();
    const cursor = nextCursor;
    pending = 'more';
    failure = undefined;
    const result = await loadGitConnections(scope.organizationId, gitAccess, cursor);
    if (!current(scope)) return;
    if (result.ok) {
      connections = merge(connections, result.value.items);
      nextCursor = result.value.next_cursor ?? undefined;
      authorizationAvailable = result.value.authorization_available;
    } else {
      await rejected(result, scope);
      if (!current(scope)) return;
    }
    pending = undefined;
  }
  async function authorizationResult(result: UiApiResult<GitAuthorizationResponse>, scope: Scope) {
    if (!current(scope)) return;
    if (!result.ok) {
      await rejected(result, scope);
      if (!current(scope)) return;
      pending = undefined;
      return;
    }
    // New rows are never appended to an incomplete keyset page.
    if (result.value.authorization_url) {
      const destination = validGitHubAuthorizationUrl(result.value.authorization_url);
      if (destination) {
        if (!current(scope)) return;
        window.location.assign(destination);
        return;
      }
      failure = {
        code: 'invalid_response',
        message:
          'Linex could not verify the GitHub authorization address. Please try again or contact support.',
      };
    } else
      success =
        'This authorization has already been processed. Refresh the connection to see its status.';
    await reloadConnections(scope);
    if (!current(scope)) return;
    pending = undefined;
  }
  async function connect(event: SubmitEvent) {
    event.preventDefault();
    if (!canManage || !authorizationAvailable || busy) return;
    const scope = capture();
    pending = 'connect';
    failure = undefined;
    success = undefined;
    const result = await beginGitInstallation(
      scope.organizationId,
      { installation_id: installationId, display_name: displayName },
      newIdempotencyKey(),
      gitAccess,
      () => current(scope),
    );
    if (!current(scope)) return;
    await authorizationResult(result, scope);
    if (!current(scope)) return;
  }
  async function refreshSelection() {
    if (!selected || !canManage || !authorizationAvailable || busy) return;
    const scope = capture(selected.id);
    const connection = selected;
    pending = 'authorize';
    failure = undefined;
    success = undefined;
    const result = await refreshGitInstallationSelection(
      scope.organizationId,
      connection.id,
      connection.revision,
      newIdempotencyKey(),
      gitAccess,
      () => current(scope),
    );
    if (!current(scope)) return;
    await authorizationResult(result, scope);
    if (!current(scope)) return;
  }
  async function loadDetail(scope: Scope, connection: string) {
    const response = await loadGitConnection(scope.organizationId, connection, gitAccess);
    if (!current(scope)) return;
    if (!response.ok) {
      await rejected(response, scope);
      if (!current(scope)) return;
      return;
    }
    detail = response.value;
    const result = await loadGitRepositories(scope.organizationId, connection, gitAccess);
    if (!current(scope)) return;
    if (!result.ok) {
      await rejected(result, scope);
      if (!current(scope)) return;
      return;
    }
    repositories = result.value.items;
    repositoryCursor = result.value.next_cursor ?? undefined;
    if (!repositories.some((item) => item.id === repositoryId)) repositoryId = '';
  }
  async function inspect(event: Event) {
    if (busy) return;
    selectedId = (event.currentTarget as HTMLSelectElement).value;
    detail = undefined;
    repositories = [];
    repositoryId = '';
    repositoryCursor = undefined;
    operation = undefined;
    failure = undefined;
    success = undefined;
    if (!selectedId) return;
    const scope = capture(selectedId);
    pending = 'inspect';
    await loadDetail(scope, selectedId);
    if (!current(scope)) return;
    pending = undefined;
  }
  async function moreRepositories() {
    if (!selected || !repositoryCursor || busy) return;
    const scope = capture(selected.id);
    const cursor = repositoryCursor;
    pending = 'repositories';
    failure = undefined;
    const result = await loadGitRepositories(scope.organizationId, selected.id, gitAccess, cursor);
    if (!current(scope)) return;
    if (result.ok) {
      repositories = merge(repositories, result.value.items);
      repositoryCursor = result.value.next_cursor ?? undefined;
    } else {
      await rejected(result, scope);
      if (!current(scope)) return;
    }
    pending = undefined;
  }
  async function poll(scope: Scope, connection: string, operationId: string) {
    for (let attempt = 0; attempt < 20; attempt += 1) {
      const result = await loadGitOperation(
        scope.organizationId,
        connection,
        operationId,
        gitAccess,
      );
      if (!current(scope)) return;
      if (!result.ok) {
        await rejected(result, scope);
        if (!current(scope)) return;
        return;
      }
      operation = result.value;
      if (['succeeded', 'failed', 'canceled'].includes(operation.state)) {
        success =
          operation.state === 'succeeded' ? 'Repository access check completed.' : undefined;
        await loadDetail(scope, connection);
        if (!current(scope)) return;
        return;
      }
      await new Promise<void>((done) => setTimeout(done, 500));
      if (!current(scope)) return;
    }
  }
  async function checkAccess() {
    if (
      !selected ||
      !selectedRepository ||
      selectedRepository.invalidated_at ||
      !canManage ||
      !authorizationAvailable ||
      busy
    )
      return;
    const scope = capture(selected.id);
    const connection = selected;
    const repository = selectedRepository.id;
    pending = 'check';
    failure = undefined;
    success = undefined;
    const result = await checkGitRepository(
      scope.organizationId,
      connection.id,
      repository,
      connection.revision,
      newIdempotencyKey(),
      gitAccess,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (result.ok) {
      operation = result.value;
      await poll(scope, connection.id, result.value.id);
      if (!current(scope)) return;
    } else {
      await rejected(result, scope);
      if (!current(scope)) return;
    }
    pending = undefined;
  }
  async function refreshOperation() {
    if (!selected || !operation || busy) return;
    const scope = capture(selected.id);
    const operationId = operation.id;
    pending = 'poll';
    failure = undefined;
    await poll(scope, selected.id, operationId);
    if (!current(scope)) return;
    pending = undefined;
  }
  async function removeConnection() {
    if (!selected || !canManage || busy) return;
    const scope = capture(selected.id);
    const connection = selected;
    removeOpen = false;
    pending = 'remove';
    failure = undefined;
    success = undefined;
    const result = await deleteGitConnection(
      scope.organizationId,
      connection.id,
      connection.revision,
      gitAccess,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!result.ok) {
      await rejected(result, scope);
      if (!current(scope)) return;
      pending = undefined;
      return;
    }
    selectedId = '';
    detail = undefined;
    repositories = [];
    repositoryId = '';
    operation = undefined;
    pending = undefined;
    success = 'GitHub connection removed. New use has stopped.';
    const tenantScope = capture();
    await reloadConnections(tenantScope);
    if (!current(tenantScope)) return;
    await tick();
    if (!current(tenantScope)) return;
    if (connectionSelect) connectionSelect.focus();
    else nameInput?.focus();
  }
  async function refreshWorkspace() {
    if (administrative && organization) {
      const scope = capture();
      pending = 'refresh';
      await reloadConnections(scope);
      if (!current(scope)) return;
      if (selectedId) {
        const selectionScope = capture(selectedId);
        await loadDetail(selectionScope, selectedId);
        if (!current(selectionScope)) return;
      }
      pending = undefined;
    } else {
      await loadWorkspace();
    }
  }
  beforeNavigate(() => {
    generation += 1;
  });
  afterNavigate(() => {
    void loadWorkspace();
  });
</script>

<svelte:head><title>GitHub connections · Linex</title></svelte:head>
<section class="grid w-full gap-6" aria-labelledby="github-heading">
  {#if administrative}<AdminContextBanner
      description="Scoped cross-tenant connection management. Every protected read and change is durably audited."
      returnHref={resolve('/admin/organizations/[organization_id]', {
        organization_id: organizationId,
      })}
      returnLabel="Organization administration"
    />{:else if organizations.length}<OrganizationSwitcher
      {organizations}
      currentId={organizationId}
      destination="github"
    />{/if}
  <header class="grid gap-2">
    <h1 id="github-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
      GitHub connections
    </h1>
    <p class="text-muted-foreground">
      Verify an App installation and inspect its selected repositories.
    </p>
  </header>
  <ApiFeedback {failure} {success} onRefresh={refreshWorkspace} />
  {#if loading}<LoadingCard label="Loading GitHub connections" />
  {:else if administrative && user?.platform_administrator && !organization}
    <form onsubmit={openAdministration}>
      <Card.Root class="max-w-2xl"
        ><Card.Header
          ><Card.Title><h2>Open audited connection management</h2></Card.Title><Card.Description
            >Enter a reason for access to organization {organizationId}. Do not include secrets.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="github-admin-reason">Administrative reason</Field.Label><Textarea
                id="github-admin-reason"
                required
                maxlength={500}
                bind:value={reason}
                disabled={busy}
              /></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer
          ><Button type="submit" disabled={busy || !reason.trim()}
            >{#if busy}<Spinner data-icon="inline-start" aria-hidden="true" />{/if}Open audited
            connections</Button
          ></Card.Footer
        ></Card.Root
      >
    </form>
  {:else if !canManage}
    <Card.Root
      ><Card.Header
        ><Card.Title
          ><h2>
            {(access?.state ?? organization?.state) === 'suspended'
              ? 'Organization unavailable'
              : administrative
                ? 'Platform Administrator access required'
                : 'Owner access required'}
          </h2></Card.Title
        ><Card.Description
          >Only an active Organization Owner or an authorized Platform Administrator can manage
          shared GitHub connections.</Card.Description
        ></Card.Header
      ><Card.Footer
        ><Button href={resolve('/organizations')} variant="outline">Your organizations</Button
        ></Card.Footer
      ></Card.Root
    >
  {:else}
    {#if administrative}<Alert.Root role="status"
        ><Alert.Title>Audited organization access</Alert.Title><Alert.Description
          >{organization?.display_name} · {organizationId}. Reason: {authorizedReason}</Alert.Description
        ><Alert.Action
          ><Button
            variant="outline"
            onclick={() => {
              void loadWorkspace();
            }}>Close audited view</Button
          ></Alert.Action
        ></Alert.Root
      >{/if}
    {#if authorizationAvailable === false}<Alert.Root role="status"
        ><Alert.Title>GitHub App authorization unavailable</Alert.Title><Alert.Description
          >A platform administrator must configure the GitHub App before connecting, refreshing
          discovery or checking access. Existing metadata and removal remain available.</Alert.Description
        ></Alert.Root
      >{/if}
    <form onsubmit={connect}>
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Connect a GitHub installation</h2></Card.Title><Card.Description
            >Install the Linex GitHub App with selected repositories, then enter its installation
            ID. GitHub will confirm your identity and repository administration access. Human
            sign-in permissions remain separate.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="github-name">Connection name</Field.Label><Input
                id="github-name"
                bind:ref={nameInput}
                required
                maxlength={128}
                bind:value={displayName}
                disabled={busy || !authorizationAvailable}
              /></Field.Field
            ><Field.Field
              ><Field.Label for="github-installation">Installation ID</Field.Label><Input
                id="github-installation"
                required
                inputmode="numeric"
                pattern={'[1-9][0-9]{0,18}'}
                maxlength={19}
                autocomplete="off"
                spellcheck="false"
                bind:value={installationId}
                disabled={busy || !authorizationAvailable}
                aria-describedby="github-installation-help"
              /><Field.Description id="github-installation-help"
                >The number in the GitHub installation settings URL. This number alone does not
                grant access.</Field.Description
              ></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer
          ><Button type="submit" disabled={busy || !authorizationAvailable}
            >{#if pending === 'connect'}<Spinner
                data-icon="inline-start"
                aria-hidden="true"
              />{/if}Continue with GitHub</Button
          ></Card.Footer
        ></Card.Root
      >
    </form>
    <Card.Root
      ><Card.Header
        ><Card.Action><Badge variant="outline">{connections.length} loaded</Badge></Card.Action
        ><Card.Title><h2>Organization connections</h2></Card.Title><Card.Description
          >Use installation and connection identifiers to distinguish repeated names.</Card.Description
        ></Card.Header
      ><Card.Content
        >{#if authorizationAvailable === undefined}<Empty.Root
            ><Empty.Header
              ><Empty.Title><h3>Connection list unavailable</h3></Empty.Title><Empty.Description
                >Refresh to load the current connection metadata.</Empty.Description
              ></Empty.Header
            ></Empty.Root
          >
        {:else if connections.length === 0}<Empty.Root
            ><Empty.Header
              ><Empty.Title><h3>No GitHub connections</h3></Empty.Title><Empty.Description
                >Connect a selected-repository installation to inspect access.</Empty.Description
              ></Empty.Header
            ></Empty.Root
          >{:else}<Field.Group
            ><Field.Field
              ><Field.Label for="github-selection">Inspect connection</Field.Label
              ><NativeSelect.Root
                id="github-selection"
                bind:ref={connectionSelect}
                value={selectedId}
                onchange={inspect}
                disabled={busy}
                ><NativeSelect.Option value="">Choose a connection</NativeSelect.Option
                >{#each connections as connection (connection.id)}<NativeSelect.Option
                    value={connection.id}
                    >{connection.display_name} · installation {connection.installation_id} · {connection.id}</NativeSelect.Option
                  >{/each}</NativeSelect.Root
              ></Field.Field
            ></Field.Group
          >{/if}</Card.Content
      >{#if nextCursor}<Card.Footer
          ><Button variant="outline" onclick={loadMore} disabled={busy}
            >Load more connections</Button
          ></Card.Footer
        >{/if}</Card.Root
    >
    {#if pending === 'inspect'}<LoadingCard label="Loading connection details" />{/if}
    {#if selected}
      <Card.Root
        ><Card.Header
          ><Card.Action
            ><Badge variant={selected.state === 'active' ? 'default' : 'secondary'}
              >{selected.state === 'active'
                ? 'Installation verified'
                : selected.state === 'pending'
                  ? 'Authorization pending'
                  : 'Verification required'}</Badge
            ></Card.Action
          ><Card.Title><h2>{selected.display_name} · {selected.id.slice(-8)}</h2></Card.Title
          ><Card.Description
            >Installation {selected.installation_id}{#if selected.account_name}
              · {selected.account_name} · account {selected.account_id}{/if}</Card.Description
          ></Card.Header
        ><Card.Content class="flex flex-col gap-4"
          ><p class="text-muted-foreground text-sm break-all">Connection {selected.id}</p>
          <p class="text-muted-foreground text-sm">
            {selected.state === 'active'
              ? 'Discovery contains repositories you were permitted to administer when this installation was verified.'
              : 'Complete a fresh GitHub authorization before using this installation for new work.'}
          </p>
          <Field.Group
            ><Field.Field
              ><Field.Label for="github-repository">Selected repository</Field.Label
              ><NativeSelect.Root
                id="github-repository"
                bind:value={repositoryId}
                disabled={busy || repositories.length === 0}
                ><NativeSelect.Option value="">Choose a repository</NativeSelect.Option
                >{#each repositories as repository (repository.id)}<NativeSelect.Option
                    value={repository.id}
                    >{repository.display_name} · {repository.id}</NativeSelect.Option
                  >{/each}</NativeSelect.Root
              ><Field.Description
                >{repositories.length} repositories loaded. Removed mappings remain visible for review.</Field.Description
              ></Field.Field
            ></Field.Group
          >{#if selectedRepository}<section
              class="flex flex-col gap-3"
              aria-label={`Repository ${selectedRepository.id}`}
            >
              <Badge
                class="self-start"
                variant={selectedRepository.health === 'ready' ? 'default' : 'secondary'}
                >{gitHealthLabels[selectedRepository.health] ?? 'Unknown status'}</Badge
              >
              <p>
                {gitHealthGuidance[selectedRepository.health] ??
                  'Refresh this connection before using the repository.'}
              </p>
              <p class="text-muted-foreground text-sm">
                Default branch: {selectedRepository.default_branch ?? 'No default branch'}
              </p>
              {#if selectedRepository.missing_permissions.length}<p class="text-sm">
                  Missing permissions: {selectedRepository.missing_permissions
                    .map((p) => `${p.permission}: ${p.level}`)
                    .join(', ')}
                </p>{/if}<Button
                class="self-start"
                variant="outline"
                onclick={checkAccess}
                disabled={busy ||
                  !authorizationAvailable ||
                  selected.state !== 'active' ||
                  !!selectedRepository.invalidated_at}>Check repository access</Button
              >
            </section>{/if}</Card.Content
        ><Card.Footer class="flex-wrap gap-3"
          >{#if repositoryCursor}<Button
              variant="outline"
              onclick={moreRepositories}
              disabled={busy}>Load more repositories</Button
            >{/if}<Button
            variant="outline"
            onclick={refreshSelection}
            disabled={busy || !authorizationAvailable}>Verify and refresh repositories</Button
          ><Button
            variant="destructive"
            onclick={() => {
              removeOpen = true;
            }}
            disabled={busy}>Remove connection</Button
          ></Card.Footer
        ></Card.Root
      >
    {/if}
    {#if operation}<Card.Root aria-live="polite"
        ><Card.Header
          ><Card.Title><h2>Connection operation</h2></Card.Title><Card.Description
            >{operation.kind === 'authorization'
              ? 'Installation authorization'
              : 'Repository access check'} · {operation.id}</Card.Description
          ></Card.Header
        ><Card.Content class="flex flex-col gap-3"
          ><p>
            Status: {operation.state}. {gitHealthLabels[operation.health] ?? 'Unknown status'}.
          </p>
          <p>
            {gitHealthGuidance[operation.health] ?? 'Refresh the operation to inspect its result.'}
          </p>
          {#if operation.retry_at}<p>
              Retry after {new Date(operation.retry_at).toLocaleString()}.
            </p>{/if}</Card.Content
        ><Card.Footer
          ><Button variant="outline" onclick={refreshOperation} disabled={busy}
            >Refresh operation</Button
          ></Card.Footer
        ></Card.Root
      >{/if}
    <AlertDialog.Root bind:open={removeOpen}
      ><AlertDialog.Content
        ><AlertDialog.Header
          ><AlertDialog.Title>Remove GitHub connection?</AlertDialog.Title><AlertDialog.Description
            >Remove {selected?.display_name} · {selected?.id}. New use stops immediately. Existing
            connection and repository history is retained.</AlertDialog.Description
          ></AlertDialog.Header
        ><AlertDialog.Footer
          ><AlertDialog.Cancel>Cancel</AlertDialog.Cancel><AlertDialog.Action
            onclick={removeConnection}>Remove GitHub connection</AlertDialog.Action
          ></AlertDialog.Footer
        ></AlertDialog.Content
      ></AlertDialog.Root
    >
  {/if}
</section>
