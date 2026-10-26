<script lang="ts">
  import PlugIcon from '@lucide/svelte/icons/plug';
  import PlusIcon from '@lucide/svelte/icons/plus';
  import { tick } from 'svelte';
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentOrganizationResponse,
    CurrentUserResponse,
    PlaneConnectionResponse,
    PlaneOperationResponse,
  } from '$lib/api/generated/types.gen';
  import { loadCurrentOrganizations, newIdempotencyKey } from '$lib/api/organizations';
  import {
    addPlaneConnection,
    beginPlaneOperation,
    deletePlaneConnection,
    loadPlaneConnection,
    loadPlaneConnections,
    loadPlaneOperation,
  } from '$lib/api/plane-connections';
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import { getBreadcrumbLabelState } from '$lib/components/breadcrumb-context';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Empty from '$lib/components/ui/empty';
  import * as Field from '$lib/components/ui/field';
  import { Input } from '$lib/components/ui/input';
  import * as NativeSelect from '$lib/components/ui/native-select';
  import { Spinner } from '$lib/components/ui/spinner';

  const breadcrumbLabels = getBreadcrumbLabelState();
  type Scope = { organizationId: string; generation: number; pathname: string };

  let generation = 0;
  let user = $state<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let access = $state<CurrentOrganizationResponse>();
  let connections = $state.raw<PlaneConnectionResponse[]>([]);
  let nextCursor = $state<string>();
  let selectedId = $state('');
  let detail = $state<PlaneConnectionResponse>();
  let operation = $state<PlaneOperationResponse>();
  let selectedProjectId = $state('');
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let loading = $state(true);
  let pending = $state<string>();
  let displayName = $state('');
  let workspaceSlug = $state('');
  let discoveryWorkspace = $state('');
  let apiKey = $state('');
  let removeDialogOpen = $state(false);
  let connectionSelect = $state<HTMLSelectElement | null>(null);
  let connectionNameInput = $state<HTMLInputElement | null>(null);

  const isOwner = $derived(access?.role === 'owner' && access.state === 'active');
  const selected = $derived(detail?.id === selectedId ? detail : undefined);
  const busy = $derived(pending !== undefined);

  const healthLabels: Record<string, string> = {
    unchecked: 'Not checked',
    healthy: 'Access confirmed',
    denied: 'Access denied',
    missing: 'Workspace unavailable',
    rate_limited: 'Rate limited',
    unavailable: 'Temporarily unavailable',
    invalid_response: 'Unexpected provider response',
  };
  const healthGuidance: Record<string, string> = {
    unchecked: 'Test this connection to check access to the selected workspace.',
    healthy: 'The last check confirmed access. Project automation requires separate setup.',
    denied: 'Check the API key and its access to the selected workspace.',
    missing: 'Check the workspace slug and whether the API key can access it.',
    rate_limited: 'Plane has paused requests. The API key has not been marked invalid.',
    unavailable: 'Plane could not be reached. Try again after the retry time, if shown.',
    invalid_response: 'Plane returned an unsupported response. Retry the check or contact support.',
  };

  function capture(organizationId: string): Scope {
    return { organizationId, generation, pathname: page.url.pathname };
  }

  function current(scope: Scope): boolean {
    return (
      scope.generation === generation &&
      scope.organizationId === page.params.organization_id &&
      scope.pathname === page.url.pathname
    );
  }

  function reset() {
    access = undefined;
    connections = [];
    nextCursor = undefined;
    selectedId = '';
    detail = undefined;
    operation = undefined;
    selectedProjectId = '';
    displayName = '';
    workspaceSlug = '';
    discoveryWorkspace = '';
    apiKey = '';
    failure = undefined;
    success = undefined;
    pending = undefined;
    removeDialogOpen = false;
  }

  async function unauthorized(status: number | undefined, scope: Scope): Promise<boolean> {
    if (!current(scope)) return true;
    if (status !== 401) return false;
    await goto(resolve('/login'), { replaceState: true });
    return true;
  }

  async function loadWorkspace(organizationId: string) {
    generation += 1;
    reset();
    const scope = capture(organizationId);
    loading = true;
    const [identity, first] = await Promise.all([
      loadCurrentUser().catch(() => undefined),
      loadCurrentOrganizations(),
    ]);
    if (!current(scope)) return;
    if (!identity?.data) {
      if (await unauthorized(identity?.response?.status, scope)) return;
      if (!current(scope)) return;
      failure = safeApiFailure(identity?.error);
      loading = false;
      return;
    }
    user = identity.data;
    if (!first.ok) {
      if (await unauthorized(first.status, scope)) return;
      if (!current(scope)) return;
      failure = first.failure;
      loading = false;
      return;
    }
    let loaded = first.value.items;
    let cursor = first.value.next_cursor;
    while (!loaded.some((item) => item.id === organizationId) && cursor) {
      const next = await loadCurrentOrganizations(cursor);
      if (!current(scope)) return;
      if (!next.ok) {
        if (await unauthorized(next.status, scope)) return;
        if (!current(scope)) return;
        failure = next.failure;
        loading = false;
        return;
      }
      loaded = merge(loaded, next.value.items);
      cursor = next.value.next_cursor;
    }
    organizations = loaded;
    access = loaded.find((item) => item.id === organizationId);
    if (!access) {
      failure = { code: 'not_found', message: 'The requested resource is unavailable.' };
      loading = false;
      return;
    }
    breadcrumbLabels.set(page.url.pathname, access.display_name);
    if (isOwner) {
      await reloadConnections(scope);
      if (!current(scope)) return;
    }
    loading = false;
  }

  function merge<T extends { id: string }>(rows: T[], incoming: T[]): T[] {
    const merged = [...rows];
    for (const row of incoming) {
      const index = merged.findIndex((item) => item.id === row.id);
      if (index === -1) merged.push(row);
      else merged[index] = row;
    }
    return merged;
  }

  async function reloadConnections(scope: Scope) {
    const result = await loadPlaneConnections(scope.organizationId);
    if (!current(scope)) return;
    if (!result.ok) {
      if (await unauthorized(result.status, scope)) return;
      if (!current(scope)) return;
      failure = result.failure;
      return;
    }
    connections = result.value.items;
    nextCursor = result.value.next_cursor ?? undefined;
    if (selectedId && !connections.some((item) => item.id === selectedId)) {
      selectedId = '';
      detail = undefined;
      operation = undefined;
      selectedProjectId = '';
    }
  }

  async function refresh() {
    const organizationId = page.params.organization_id;
    if (organizationId) await loadWorkspace(organizationId);
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    if (!access || !isOwner || busy) return;
    const scope = capture(access.id);
    const request = { display_name: displayName, workspace_slug: workspaceSlug, api_key: apiKey };
    apiKey = '';
    pending = 'add';
    failure = undefined;
    success = undefined;
    const result = await addPlaneConnection(
      scope.organizationId,
      request,
      newIdempotencyKey(),
      () => current(scope),
    );
    // Drop the submitted key from the request object as soon as dispatch ends.
    request.api_key = '';
    if (!current(scope)) return;
    if (result.ok) {
      displayName = '';
      workspaceSlug = '';
      success = 'Plane connection added. Test it to confirm workspace access.';
      // Always reload the first keyset page; never append beyond a cursor boundary.
      await reloadConnections(scope);
      if (!current(scope)) return;
    } else {
      if (await unauthorized(result.status, scope)) return;
      if (!current(scope)) return;
      failure = result.failure;
    }
    pending = undefined;
  }

  async function inspect(event: Event) {
    if (!access || !isOwner || busy) return;
    const connectionId = (event.currentTarget as HTMLSelectElement).value;
    selectedId = connectionId;
    detail = undefined;
    operation = undefined;
    selectedProjectId = '';
    discoveryWorkspace = '';
    if (!connectionId) return;
    const scope = capture(access.id);
    pending = 'inspect';
    failure = undefined;
    success = undefined;
    const result = await loadPlaneConnection(scope.organizationId, connectionId);
    if (!current(scope)) return;
    if (result.ok) {
      detail = result.value;
      discoveryWorkspace = result.value.workspace_slug;
    } else {
      if (await unauthorized(result.status, scope)) return;
      if (!current(scope)) return;
      failure = result.failure;
    }
    pending = undefined;
  }

  async function runOperation(kind: 'test' | 'discover') {
    if (!access || !isOwner || !selected || busy) return;
    const scope = capture(access.id);
    const connection = selected;
    pending = kind;
    failure = undefined;
    success = undefined;
    operation = undefined;
    selectedProjectId = '';
    const accepted = await beginPlaneOperation(
      scope.organizationId,
      connection.id,
      connection.revision,
      { kind, workspace_slug: discoveryWorkspace },
      newIdempotencyKey(),
      () => current(scope),
    );
    if (!current(scope)) return;
    if (!accepted.ok) {
      if (await unauthorized(accepted.status, scope)) return;
      if (!current(scope)) return;
      failure = accepted.failure;
      pending = undefined;
      return;
    }
    operation = accepted.value;
    await pollOperation(scope, connection.id, accepted.value);
    if (!current(scope)) return;
    pending = undefined;
  }

  async function pollOperation(
    scope: Scope,
    connectionId: string,
    initial: PlaneOperationResponse,
  ) {
    let observed = initial;
    for (let attempt = 0; attempt < 120; attempt += 1) {
      if (observed.state !== 'pending' && observed.state !== 'running') break;
      await new Promise<void>((done) => setTimeout(done, 1000));
      if (!current(scope)) return;
      const result = await loadPlaneOperation(scope.organizationId, connectionId, observed.id);
      if (!current(scope)) return;
      if (!result.ok) {
        if (await unauthorized(result.status, scope)) return;
        if (!current(scope)) return;
        failure = result.failure;
        return;
      }
      observed = result.value;
      operation = observed;
    }
    if (observed.state === 'pending' || observed.state === 'running') {
      success = 'The check is still pending. Use Check progress to continue.';
      return;
    }
    const refreshed = await loadPlaneConnection(scope.organizationId, connectionId);
    if (!current(scope)) return;
    if (refreshed.ok) {
      detail = refreshed.value;
      connections = connections.map((item) => (item.id === connectionId ? refreshed.value : item));
    } else {
      if (await unauthorized(refreshed.status, scope)) return;
      if (!current(scope)) return;
      failure = refreshed.failure;
    }
    if (observed.state === 'canceled') {
      success = 'The check stopped because its connection or authorization changed.';
    } else if (observed.state === 'succeeded') {
      success =
        observed.kind === 'discover'
          ? `Workspace discovery completed: ${observed.projects.length} accessible projects.`
          : 'Connection test completed.';
    }
  }

  async function checkProgress() {
    if (!access || !selected || !operation || busy) return;
    const scope = capture(access.id);
    pending = operation.kind;
    await pollOperation(scope, selected.id, operation);
    if (!current(scope)) return;
    pending = undefined;
  }

  async function loadMore() {
    if (!access || !nextCursor || busy) return;
    const scope = capture(access.id);
    pending = 'more';
    const result = await loadPlaneConnections(scope.organizationId, nextCursor);
    if (!current(scope)) return;
    if (result.ok) {
      connections = merge(connections, result.value.items);
      nextCursor = result.value.next_cursor ?? undefined;
    } else {
      if (await unauthorized(result.status, scope)) return;
      if (!current(scope)) return;
      failure = result.failure;
    }
    pending = undefined;
  }

  async function remove() {
    if (!access || !isOwner || !selected || busy) return;
    const scope = capture(access.id);
    const connection = selected;
    removeDialogOpen = false;
    pending = 'remove';
    failure = undefined;
    success = undefined;
    const result = await deletePlaneConnection(
      scope.organizationId,
      connection.id,
      connection.revision,
      () => current(scope),
    );
    if (!current(scope)) return;
    if (result.ok) {
      selectedId = '';
      detail = undefined;
      operation = undefined;
      selectedProjectId = '';
      success = 'Plane connection removed. New use has stopped.';
      await reloadConnections(scope);
      if (!current(scope)) return;
    } else {
      if (await unauthorized(result.status, scope)) return;
      if (!current(scope)) return;
      failure = result.failure;
    }
    pending = undefined;
    if (result.ok) {
      await tick();
      if (!current(scope)) return;
      (connectionSelect ?? connectionNameInput)?.focus();
    }
  }

  beforeNavigate(() => {
    generation += 1;
    reset();
    loading = true;
  });
  afterNavigate(() => {
    const organizationId = page.params.organization_id;
    if (organizationId) void loadWorkspace(organizationId);
  });
</script>

<svelte:head
  ><title>Plane connections · {access?.display_name ?? 'Organization'} · Linex</title></svelte:head
>

<section class="grid w-full gap-6" aria-labelledby="plane-heading">
  {#if user?.platform_administrator}
    <AdminContextBanner
      description="Tenant access is being re-authorized server-side."
      returnHref={resolve('/admin/organizations')}
      returnLabel="Platform administration"
    />
  {/if}
  <div class="flex justify-end">
    {#if organizations.length > 0}
      <OrganizationSwitcher {organizations} currentId={access?.id} destination="plane" />
    {/if}
  </div>
  <header class="grid gap-2">
    <h1 id="plane-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
      Plane connections
    </h1>
    <p class="text-muted-foreground">Connect Plane Cloud and inspect access to a workspace.</p>
  </header>
  <ApiFeedback {failure} {success} onRefresh={refresh} />
  {#if loading}
    <LoadingCard label="Loading Plane connections" />
  {:else if !isOwner}
    <Card.Root>
      <Card.Header>
        <Card.Title
          ><h2>
            {access?.state === 'suspended' ? 'Organization unavailable' : 'Owner access required'}
          </h2></Card.Title
        >
        <Card.Description
          >Only an active Organization Owner can manage shared Plane connections.</Card.Description
        >
      </Card.Header>
      <Card.Footer
        ><Button href={resolve('/organizations')} variant="outline">Your organizations</Button
        ></Card.Footer
      >
    </Card.Root>
  {:else}
    <form onsubmit={add}>
      <Card.Root>
        <Card.Header>
          <Card.Title><h2>Add a Plane connection</h2></Card.Title>
          <Card.Description
            >The API key is write-only. Linex cannot display it after submission.</Card.Description
          >
        </Card.Header>
        <Card.Content>
          <Field.Group>
            <Field.Field>
              <Field.Label for="plane-name">Connection name</Field.Label>
              <Input
                id="plane-name"
                bind:ref={connectionNameInput}
                name="display_name"
                required
                maxlength={120}
                bind:value={displayName}
                disabled={busy}
              />
            </Field.Field>
            <Field.Field>
              <Field.Label for="plane-workspace">Workspace slug</Field.Label>
              <Input
                id="plane-workspace"
                name="workspace_slug"
                required
                maxlength={80}
                pattern="[a-z0-9](?:[a-z0-9\-]*[a-z0-9])?"
                autocomplete="off"
                spellcheck="false"
                bind:value={workspaceSlug}
                disabled={busy}
                aria-describedby="plane-workspace-help"
              />
              <Field.Description id="plane-workspace-help"
                >From your Plane URL, for example my-team in app.plane.so/my-team/projects/.</Field.Description
              >
            </Field.Field>
            <Field.Field>
              <Field.Label for="plane-api-key">Plane API key</Field.Label>
              <Input
                id="plane-api-key"
                name="api_key"
                type="password"
                required
                maxlength={4096}
                autocomplete="off"
                spellcheck="false"
                bind:value={apiKey}
                disabled={busy}
              />
              <Field.Description
                >The key is cleared from this form when submitted. It is never stored in your
                browser.</Field.Description
              >
            </Field.Field>
          </Field.Group>
        </Card.Content>
        <Card.Footer>
          <Button type="submit" disabled={busy}>
            {#if pending === 'add'}<Spinner
                data-icon="inline-start"
                aria-hidden="true"
              />Adding…{:else}<PlusIcon data-icon="inline-start" aria-hidden="true" />Add connection{/if}
          </Button>
        </Card.Footer>
      </Card.Root>
    </form>

    <Card.Root>
      <Card.Header>
        <Card.Action><Badge variant="outline">{connections.length} loaded</Badge></Card.Action>
        <Card.Title><h2>Organization connections</h2></Card.Title>
        <Card.Description
          >Names may repeat. Use the identifier to distinguish connections.</Card.Description
        >
      </Card.Header>
      <Card.Content>
        {#if connections.length === 0}
          <Empty.Root>
            <Empty.Header>
              <Empty.Media variant="icon"><PlugIcon aria-hidden="true" /></Empty.Media>
              <Empty.Title><h3>No Plane connections</h3></Empty.Title>
              <Empty.Description>Add a connection to check workspace access.</Empty.Description>
            </Empty.Header>
          </Empty.Root>
        {:else}
          <Field.Group>
            <Field.Field>
              <Field.Label for="plane-selection">Inspect connection</Field.Label>
              <NativeSelect.Root
                id="plane-selection"
                bind:ref={connectionSelect}
                value={selectedId}
                onchange={inspect}
                disabled={busy}
              >
                <NativeSelect.Option value="">Choose a connection</NativeSelect.Option>
                {#each connections as connection (connection.id)}
                  <NativeSelect.Option value={connection.id}
                    >{connection.display_name} · {connection.id.slice(-8)}</NativeSelect.Option
                  >
                {/each}
              </NativeSelect.Root>
            </Field.Field>
          </Field.Group>
        {/if}
      </Card.Content>
      {#if nextCursor}<Card.Footer
          ><Button variant="outline" onclick={loadMore} disabled={busy}
            >{#if pending === 'more'}<Spinner
                data-icon="inline-start"
                aria-hidden="true"
              />{/if}Load more connections</Button
          ></Card.Footer
        >{/if}
    </Card.Root>

    {#if pending === 'inspect'}
      <LoadingCard label="Loading connection details" />
    {/if}

    <AlertDialog.Root bind:open={removeDialogOpen}>
      {#if selected}
        <Card.Root aria-labelledby="plane-detail-heading">
          <Card.Header>
            <Card.Action
              ><Badge variant={selected.health === 'healthy' ? 'default' : 'secondary'}
                >{healthLabels[selected.health] ?? 'Unknown status'}</Badge
              ></Card.Action
            >
            <Card.Title
              ><h2 id="plane-detail-heading">
                {selected.display_name} · {selected.id.slice(-8)}
              </h2></Card.Title
            >
            <Card.Description
              >{healthGuidance[selected.health] ??
                'Test the connection to obtain a current result.'}</Card.Description
            >
          </Card.Header>
          <Card.Content class="grid gap-4">
            <dl class="grid gap-2 text-sm">
              <div>
                <dt class="text-muted-foreground">Connection ID</dt>
                <dd class="break-all">{selected.id}</dd>
              </div>
              <div>
                <dt class="text-muted-foreground">Configured workspace</dt>
                <dd>{selected.workspace_slug}</dd>
              </div>
              <div>
                <dt class="text-muted-foreground">Last checked</dt>
                <dd>
                  {#if selected.checked_at}<time datetime={selected.checked_at}
                      >{new Date(selected.checked_at).toLocaleString()}</time
                    >{:else}Never{/if}
                </dd>
              </div>
              {#if selected.retry_at}<div>
                  <dt class="text-muted-foreground">Retry after</dt>
                  <dd>
                    <time datetime={selected.retry_at}
                      >{new Date(selected.retry_at).toLocaleString()}</time
                    >
                  </dd>
                </div>{/if}
            </dl>
            <Field.Group>
              <Field.Field>
                <Field.Label for="plane-discovery-workspace">Workspace to check</Field.Label>
                <Input
                  id="plane-discovery-workspace"
                  required
                  maxlength={80}
                  pattern="[a-z0-9](?:[a-z0-9\-]*[a-z0-9])?"
                  bind:value={discoveryWorkspace}
                  disabled={busy}
                  aria-describedby="plane-discovery-help"
                />
                <Field.Description id="plane-discovery-help"
                  >Discovery lists accessible projects in this workspace. It does not enumerate
                  other workspaces.</Field.Description
                >
              </Field.Field>
            </Field.Group>
            {#if operation}
              <div class="grid gap-2" aria-live="polite">
                <p class="text-muted-foreground text-sm">
                  Checked workspace: {operation.workspace_slug}
                </p>
                <p>
                  Last {operation.kind === 'discover' ? 'discovery' : 'test'}: {operation.state.replaceAll(
                    '_',
                    ' ',
                  )} · {healthLabels[operation.health] ?? 'Unknown status'}
                </p>
                {#if operation.retry_at}<p class="text-muted-foreground text-sm">
                    Retry after <time datetime={operation.retry_at}
                      >{new Date(operation.retry_at).toLocaleString()}</time
                    >.
                  </p>{/if}
                {#if operation.state === 'pending' || operation.state === 'running'}
                  <Button variant="outline" onclick={checkProgress} disabled={busy}
                    >Check progress</Button
                  >
                {:else if operation.kind === 'discover' && operation.complete}
                  <p class="text-muted-foreground text-sm">
                    Complete discovery for {operation.workspace_slug}: {operation.projects.length} accessible
                    projects.
                  </p>
                  {#if operation.projects.length > 0}
                    <Field.Field>
                      <Field.Label for="plane-project-selection">Accessible project</Field.Label>
                      <NativeSelect.Root
                        id="plane-project-selection"
                        bind:value={selectedProjectId}
                      >
                        <NativeSelect.Option value=""
                          >Choose a project to inspect</NativeSelect.Option
                        >
                        {#each operation.projects as project (project.id)}
                          <NativeSelect.Option value={project.id}
                            >{project.name} · {project.id}</NativeSelect.Option
                          >
                        {/each}
                      </NativeSelect.Root>
                      {#if selectedProjectId}<Field.Description
                          >Selected project resource: {selectedProjectId}. Project automation
                          requires separate setup.</Field.Description
                        >{/if}
                    </Field.Field>
                  {:else}<p>No accessible projects were returned for this workspace.</p>{/if}
                {:else if operation.kind === 'discover'}
                  <p class="text-muted-foreground text-sm">
                    Discovery is incomplete. No complete workspace project list is available.
                  </p>
                {/if}
              </div>
            {/if}
          </Card.Content>
          <Card.Footer class="flex flex-wrap gap-3">
            <Button onclick={() => runOperation('test')} disabled={busy || !discoveryWorkspace}
              >{#if pending === 'test'}<Spinner
                  data-icon="inline-start"
                  aria-hidden="true"
                />Testing…{:else}Test connection{/if}</Button
            >
            <Button
              variant="outline"
              onclick={() => runOperation('discover')}
              disabled={busy || !discoveryWorkspace}
              >{#if pending === 'discover'}<Spinner
                  data-icon="inline-start"
                  aria-hidden="true"
                />Discovering…{:else}Discover projects{/if}</Button
            >
            <AlertDialog.Trigger>
              {#snippet child({ props })}
                <Button {...props} variant="destructive" disabled={busy}>Remove connection</Button>
              {/snippet}
            </AlertDialog.Trigger>
          </Card.Footer>
        </Card.Root>
      {/if}

      <AlertDialog.Content>
        <AlertDialog.Header>
          <AlertDialog.Title>Remove this Plane connection?</AlertDialog.Title>
          <AlertDialog.Description
            >{selected?.display_name} · {selected?.id.slice(-8)} will stop accepting new use immediately.
            Connection and check history will be retained.</AlertDialog.Description
          >
        </AlertDialog.Header>
        <AlertDialog.Footer>
          <AlertDialog.Cancel>Keep connection</AlertDialog.Cancel>
          <AlertDialog.Action variant="destructive" onclick={remove}
            >Remove Plane connection</AlertDialog.Action
          >
        </AlertDialog.Footer>
      </AlertDialog.Content>
    </AlertDialog.Root>
  {/if}
</section>
