<script lang="ts">
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import { loadCurrentOrganizations, loadAdminOrganization } from '$lib/api/organizations';
  import {
    loadGitOperation,
    gitHealthLabels,
    gitHealthGuidance,
    type GitAccess,
  } from '$lib/api/github-connections';
  import type {
    CurrentOrganizationResponse,
    CurrentUserResponse,
    GitOperationResponse,
  } from '$lib/api/generated/types.gen';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Textarea } from '$lib/components/ui/textarea';
  import { Spinner } from '$lib/components/ui/spinner';
  import * as Card from '$lib/components/ui/card';
  import * as Field from '$lib/components/ui/field';

  type Destination = {
    organizationId: string;
    connectionId: string;
    operationId: string;
    administrative: boolean;
  };
  type Scope = { generation: number; href: string; organizationId: string; reason: string };
  const uuid = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;
  let generation = 0;
  let user = $state<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let target = $state<Destination>();
  let authorized = $state(false);
  let operation = $state<GitOperationResponse>();
  let reason = $state('');
  let currentReason = $state('');
  let loading = $state(true);
  let pending = $state(false);
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  const returnHref = $derived(
    target
      ? target.administrative
        ? resolve('/admin/organizations/[organization_id]/connections/github', {
            organization_id: target.organizationId,
          })
        : resolve('/organizations/[organization_id]/connections/github', {
            organization_id: target.organizationId,
          })
      : resolve('/organizations'),
  );

  function destination(): Destination | undefined {
    const params = page.url.searchParams;
    if (
      [...params.keys()].some(
        (key) =>
          !['organization_id', 'connection_id', 'operation_id', 'administrative'].includes(key),
      )
    )
      return undefined;
    const organizationId = params.get('organization_id');
    const connectionId = params.get('connection_id');
    const operationId = params.get('operation_id');
    const administrative = params.get('administrative');
    if (
      !organizationId ||
      !connectionId ||
      !operationId ||
      !uuid.test(organizationId) ||
      !uuid.test(connectionId) ||
      !uuid.test(operationId) ||
      !['true', 'false'].includes(administrative ?? '') ||
      [...params.keys()].some((key) => params.getAll(key).length !== 1)
    )
      return undefined;
    return { organizationId, connectionId, operationId, administrative: administrative === 'true' };
  }
  function capture(organizationId: string): Scope {
    return { generation, href: page.url.href, organizationId, reason: currentReason };
  }
  function current(scope: Scope): boolean {
    return (
      scope.generation === generation &&
      scope.href === page.url.href &&
      scope.organizationId === target?.organizationId &&
      scope.reason === currentReason
    );
  }
  async function rejected(result: { failure: SafeApiFailure; status?: number }, scope: Scope) {
    if (!current(scope)) return;
    if (result.status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      if (!current(scope)) return;
      return;
    }
    if (result.status === 403 || result.status === 404) {
      authorized = false;
      operation = undefined;
      success = undefined;
      pending = false;
    }
    failure = result.failure;
  }
  async function loadCompletion() {
    generation += 1;
    user = undefined;
    organizations = [];
    authorized = false;
    operation = undefined;
    reason = '';
    currentReason = '';
    failure = undefined;
    success = undefined;
    pending = false;
    target = destination();
    loading = true;
    if (!target) {
      failure = {
        code: 'invalid_request',
        message:
          'This GitHub authorization could not be completed. Return to your organization and start a new verification.',
      };
      loading = false;
      return;
    }
    const scope = capture(target.organizationId);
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
    if (target.administrative) {
      if (!user.platform_administrator)
        failure = {
          code: 'forbidden',
          message: 'Platform Administrator access is required for this authorization result.',
        };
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
      loaded = [
        ...loaded,
        ...result.value.items.filter((incoming) => !loaded.some((row) => row.id === incoming.id)),
      ];
      cursor = result.value.next_cursor ?? undefined;
    } while (!loaded.some((item) => item.id === scope.organizationId) && cursor);
    organizations = loaded;
    const access = loaded.find((item) => item.id === scope.organizationId);
    if (access?.role !== 'owner' || access.state !== 'active') {
      failure = {
        code: 'forbidden',
        message: 'Active Owner access is required to inspect this installation authorization.',
      };
      loading = false;
      return;
    }
    authorized = true;
    loading = false;
    pending = true;
    await poll(scope, target, { administrative: false });
    if (!current(scope)) return;
    pending = false;
  }
  async function openAdministration(event: SubmitEvent) {
    event.preventDefault();
    if (!target || !user?.platform_administrator || !reason.trim() || pending) return;
    generation += 1;
    currentReason = reason.trim();
    const scope = capture(target.organizationId);
    pending = true;
    failure = undefined;
    const organization = await loadAdminOrganization(scope.organizationId, currentReason);
    if (!current(scope)) return;
    if (!organization.ok) {
      await rejected(organization, scope);
      if (!current(scope)) return;
      pending = false;
      return;
    }
    if (organization.value.state !== 'active') {
      failure = {
        code: 'organization_suspended',
        message: 'This organization is suspended. A platform administrator can reactivate it.',
      };
      pending = false;
      return;
    }
    authorized = true;
    await poll(scope, target, { administrative: true, reason: currentReason });
    if (!current(scope)) return;
    pending = false;
  }
  async function poll(scope: Scope, target: Destination, access: GitAccess) {
    for (let attempt = 0; attempt < 20; attempt += 1) {
      const result = await loadGitOperation(
        scope.organizationId,
        target.connectionId,
        target.operationId,
        access,
      );
      if (!current(scope)) return;
      if (!result.ok) {
        await rejected(result, scope);
        if (!current(scope)) return;
        return;
      }
      if (
        result.value.connection_id !== target.connectionId ||
        result.value.id !== target.operationId ||
        result.value.kind !== 'authorization'
      ) {
        failure = {
          code: 'invalid_response',
          message:
            'Linex could not verify this authorization result. Start a new installation verification.',
        };
        return;
      }
      operation = result.value;
      if (['succeeded', 'failed', 'canceled'].includes(operation.state)) {
        success =
          operation.state === 'succeeded'
            ? 'GitHub installation verified. Inspect the selected repositories and check their permissions before use.'
            : undefined;
        return;
      }
      await new Promise<void>((done) => setTimeout(done, 500));
      if (!current(scope)) return;
    }
  }
  async function refresh() {
    if (!target || !authorized || pending) return;
    const scope = capture(target.organizationId);
    const access: GitAccess = target.administrative
      ? { administrative: true, reason: currentReason }
      : { administrative: false };
    pending = true;
    failure = undefined;
    await poll(scope, target, access);
    if (!current(scope)) return;
    pending = false;
  }
  beforeNavigate(() => {
    generation += 1;
  });
  afterNavigate(() => {
    void loadCompletion();
  });
</script>

<svelte:head><title>GitHub installation verification · Linex</title></svelte:head>
<section class="grid w-full max-w-3xl gap-6" aria-labelledby="github-completion-heading">
  {#if target?.administrative}<AdminContextBanner
      description="Authorization results require fresh, scoped and audited Platform Administrator access."
    />{:else if organizations.length && target}<OrganizationSwitcher
      {organizations}
      currentId={target.organizationId}
      destination="github"
    />{/if}
  <header class="grid gap-2">
    <h1 id="github-completion-heading" class="text-3xl font-semibold tracking-tight">
      GitHub installation verification
    </h1>
    <p class="text-muted-foreground">GitHub authorization is separate from signing in to Linex.</p>
  </header>
  <ApiFeedback {failure} {success} onRefresh={authorized ? refresh : undefined} />
  {#if loading}<LoadingCard label="Checking installation authorization" />
  {:else if target?.administrative && user?.platform_administrator && !authorized}
    <form onsubmit={openAdministration}>
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Inspect authorization result</h2></Card.Title><Card.Description
            >Enter a fresh administrative reason to inspect organization {target.organizationId}.
            Every protected read is audited.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="github-completion-reason">Administrative reason</Field.Label
              ><Textarea
                id="github-completion-reason"
                required
                maxlength={500}
                bind:value={reason}
                disabled={pending}
              /></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer
          ><Button type="submit" disabled={pending || !reason.trim()}
            >{#if pending}<Spinner data-icon="inline-start" aria-hidden="true" />{/if}Open audited
            result</Button
          ></Card.Footer
        ></Card.Root
      >
    </form>
  {/if}
  {#if authorized && target}<Card.Root aria-live="polite"
      ><Card.Header
        ><Card.Title
          ><h2>
            {operation?.state === 'succeeded' ? 'Installation verified' : 'Authorization status'}
          </h2></Card.Title
        ><Card.Description
          >Connection {target.connectionId} · operation {target.operationId}</Card.Description
        ></Card.Header
      ><Card.Content class="flex flex-col gap-3"
        >{#if operation}<p>
            Status: {operation.state}. {gitHealthLabels[operation.health] ?? 'Unknown status'}.
          </p>
          <p>
            {operation.state === 'succeeded'
              ? 'Open connection management to review the repositories available to this organization.'
              : (gitHealthGuidance[operation.health] ?? 'Wait briefly, then refresh the result.')}
          </p>
          {#if operation.retry_at}<p>
              Retry after {new Date(operation.retry_at).toLocaleString()}.
            </p>{/if}{:else}<p>Waiting for a verified result.</p>{/if}</Card.Content
      ><Card.Footer
        ><Button variant="outline" onclick={refresh} disabled={pending}
          >{#if pending}<Spinner data-icon="inline-start" aria-hidden="true" />{/if}Refresh
          authorization status</Button
        ></Card.Footer
      ></Card.Root
    >{/if}
  <div class="flex flex-wrap gap-3">
    <Button href={authorized ? returnHref : resolve('/organizations')} variant="outline"
      >{authorized ? 'Open GitHub connections' : 'Your organizations'}</Button
    >
  </div>
</section>
