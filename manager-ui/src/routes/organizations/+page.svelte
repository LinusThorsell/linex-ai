<script lang="ts">
  import Building2Icon from '@lucide/svelte/icons/building-2';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import PlusIcon from '@lucide/svelte/icons/plus';
  import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentOrganizationResponse,
    CurrentUserResponse,
  } from '$lib/api/generated/types.gen';
  import { loadCurrentOrganizations } from '$lib/api/organizations';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Empty from '$lib/components/ui/empty';
  import { Spinner } from '$lib/components/ui/spinner';

  let user = $state<CurrentUserResponse>();
  let organizations = $state<CurrentOrganizationResponse[]>([]);
  let nextCursor = $state<string>();
  let failure = $state<SafeApiFailure>();
  let loading = $state(true);
  let loadingMore = $state(false);

  async function loadPage(cursor?: string) {
    const result = await loadCurrentOrganizations(cursor);
    if (!result.ok) {
      if (result.status === 401) {
        await goto(resolve('/login'), { replaceState: true });
        return;
      }
      failure = result.failure;
      return;
    }
    organizations = cursor ? [...organizations, ...result.value.items] : result.value.items;
    nextCursor = result.value.next_cursor ?? undefined;
  }

  async function loadWorkspace() {
    const identity = await loadCurrentUser().catch(() => undefined);
    if (!identity?.data) {
      if (identity?.response?.status === 401) {
        await goto(resolve('/login'), { replaceState: true });
        return;
      }
      failure = safeApiFailure(identity?.error);
      loading = false;
      return;
    }
    user = identity.data;
    await loadPage();
    loading = false;
  }

  async function loadMore() {
    if (!nextCursor) return;
    loadingMore = true;
    failure = undefined;
    await loadPage(nextCursor);
    loadingMore = false;
  }

  onMount(() => {
    void loadWorkspace();
  });
</script>

<svelte:head>
  <title>Your organizations · Linex</title>
</svelte:head>

<section class="grid w-full gap-6" aria-labelledby="organizations-heading">
  <header class="flex flex-col justify-between gap-4 border-b pb-6 sm:flex-row sm:items-end">
    <div class="grid gap-2">
      <Badge variant="secondary" class="w-fit">Linex workspace</Badge>
      <h1 id="organizations-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
        Your organizations
      </h1>
      {#if user}
        <p class="text-muted-foreground">
          Signed in as @{user.github_login}. Choose the organization to work in.
        </p>
      {/if}
    </div>
    {#if user?.platform_administrator}
      <Button href={resolve('/admin/organizations')} variant="outline">
        <ShieldCheckIcon data-icon="inline-start" aria-hidden="true" />
        Platform administration
      </Button>
    {/if}
  </header>

  <ApiFeedback {failure} />

  {#if loading}
    <div class="grid gap-4 sm:grid-cols-2 lg:grid-cols-3">
      <LoadingCard label="Loading organizations" />
      <LoadingCard label="Loading organizations" />
    </div>
  {:else if organizations.length === 0}
    <Card.Root>
      <Card.Content>
        <Empty.Root>
          <Empty.Header>
            <Empty.Media variant="icon"><Building2Icon aria-hidden="true" /></Empty.Media>
            <Empty.Title><h2>No organization access yet</h2></Empty.Title>
            <Empty.Description>
              An Owner can add this existing Linex account using your exact verified email.
            </Empty.Description>
          </Empty.Header>
          {#if user?.platform_administrator}
            <Empty.Content>
              <Button href={resolve('/admin/organizations')}>
                <PlusIcon data-icon="inline-start" aria-hidden="true" />
                Create an organization
              </Button>
            </Empty.Content>
          {/if}
        </Empty.Root>
      </Card.Content>
    </Card.Root>
  {:else}
    <ul class="grid list-none gap-4 p-0 sm:grid-cols-2 lg:grid-cols-3">
      {#each organizations as organization (organization.id)}
        <li>
          <Card.Root class="hover:border-foreground/20 h-full transition-colors">
            <Card.Header>
              <Card.Action>
                <Badge variant={organization.state === 'suspended' ? 'destructive' : 'secondary'}>
                  {organization.state === 'suspended' ? 'Suspended' : 'Active'}
                </Badge>
              </Card.Action>
              <Card.Title><h2>{organization.display_name}</h2></Card.Title>
              <Card.Description>
                {organization.role === 'owner' ? 'Organization Owner' : 'Organization Member'}
              </Card.Description>
            </Card.Header>
            <Card.Footer>
              <Button
                href={resolve('/organizations/[organization_id]', {
                  organization_id: organization.id,
                })}
                variant="outline"
                class="w-full"
                aria-label={`Open ${organization.display_name}`}
              >
                Open organization
                <ChevronRightIcon data-icon="inline-end" aria-hidden="true" />
              </Button>
            </Card.Footer>
          </Card.Root>
        </li>
      {/each}
    </ul>
    {#if nextCursor}
      <Button
        variant="outline"
        class="w-fit"
        type="button"
        disabled={loadingMore}
        aria-busy={loadingMore}
        onclick={loadMore}
      >
        {#if loadingMore}
          <Spinner data-icon="inline-start" aria-hidden="true" />
          Loading…
        {:else}
          Load more organizations
        {/if}
      </Button>
    {/if}
  {/if}
</section>
