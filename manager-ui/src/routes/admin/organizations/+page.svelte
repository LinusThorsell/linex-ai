<script lang="ts">
  import Building2Icon from '@lucide/svelte/icons/building-2';
  import ChevronRightIcon from '@lucide/svelte/icons/chevron-right';
  import PlusIcon from '@lucide/svelte/icons/plus';
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type { OrganizationResponse } from '$lib/api/generated/types.gen';
  import {
    createAdminOrganization,
    loadAdminOrganizations,
    newIdempotencyKey,
  } from '$lib/api/organizations';
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Empty from '$lib/components/ui/empty';
  import * as Field from '$lib/components/ui/field';
  import { Input } from '$lib/components/ui/input';
  import * as Item from '$lib/components/ui/item';
  import { Spinner } from '$lib/components/ui/spinner';

  let organizations = $state<OrganizationResponse[]>([]);
  let nextCursor = $state<string>();
  let displayName = $state('');
  let firstOwnerEmail = $state('');
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let loading = $state(true);
  let pending = $state(false);
  let createKey = $state<string>();

  function mergeById<T extends { id: string }>(current: T[], incoming: T[]): T[] {
    const merged = [...current];
    for (const item of incoming) {
      const index = merged.findIndex((candidate) => candidate.id === item.id);
      if (index === -1) merged.push(item);
      else merged[index] = item;
    }
    return merged;
  }

  async function loadPage(cursor?: string) {
    const result = await loadAdminOrganizations(cursor);
    if (!result.ok) {
      if (result.status === 401) {
        await goto(resolve('/login'), { replaceState: true });
        return;
      }
      if (result.status === 403) {
        await goto(resolve('/no-access'), { replaceState: true });
        return;
      }
      failure = result.failure;
      return;
    }
    organizations = cursor ? mergeById(organizations, result.value.items) : result.value.items;
    nextCursor = result.value.next_cursor ?? undefined;
  }

  async function loadAdministration() {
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
    if (!identity.data.platform_administrator) {
      await goto(resolve('/no-access'), { replaceState: true });
      return;
    }
    await loadPage();
    loading = false;
  }

  async function createNewOrganization(event: SubmitEvent) {
    event.preventDefault();
    const collectionWasIncomplete = nextCursor !== undefined;
    pending = true;
    failure = undefined;
    success = undefined;
    createKey ??= newIdempotencyKey();
    const result = await createAdminOrganization(displayName, firstOwnerEmail, createKey);
    if (result.ok) {
      displayName = '';
      firstOwnerEmail = '';
      createKey = undefined;
      success = `Created ${result.value.organization.display_name} with @${result.value.first_owner.github_login} as its first Owner.`;
      if (collectionWasIncomplete) {
        await loadPage();
      } else {
        organizations = mergeById(organizations, [result.value.organization]);
      }
    } else if (result.status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      return;
    } else if (result.status === 403) {
      await goto(resolve('/no-access'), { replaceState: true });
      return;
    } else {
      failure = result.failure;
    }
    pending = false;
  }

  async function loadMore() {
    if (!nextCursor) return;
    pending = true;
    await loadPage(nextCursor);
    pending = false;
  }

  onMount(() => {
    void loadAdministration();
  });
</script>

<svelte:head>
  <title>Platform organizations · Linex</title>
</svelte:head>

<section class="grid w-full gap-6" aria-labelledby="admin-organizations-heading">
  <AdminContextBanner
    description="Authority is derived from your current numeric GitHub ID on every request."
  />

  <header class="grid gap-2 border-b pb-6">
    <Badge variant="secondary" class="w-fit">Platform administration</Badge>
    <h1 id="admin-organizations-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
      Organizations
    </h1>
    <p class="text-muted-foreground">Cross-tenant reads and changes create durable audit events.</p>
  </header>

  <ApiFeedback {failure} {success} />

  <form onsubmit={createNewOrganization}>
    <Card.Root>
      <Card.Header>
        <Card.Action><Badge variant="outline">Atomic setup</Badge></Card.Action>
        <Card.Title><h2>Create organization</h2></Card.Title>
        <Card.Description>The organization and its first Owner commit together.</Card.Description>
      </Card.Header>
      <Card.Content>
        <Field.Group class="grid gap-5 md:grid-cols-2">
          <Field.Field>
            <Field.Label for="new-organization-name">Display name</Field.Label>
            <Input
              id="new-organization-name"
              name="display_name"
              required
              maxlength={120}
              bind:value={displayName}
              oninput={() => (createKey = undefined)}
            />
            <Field.Description>1–120 UTF-8 bytes after normalization.</Field.Description>
          </Field.Field>
          <Field.Field>
            <Field.Label for="first-owner-email">First Owner’s exact verified email</Field.Label>
            <Input
              id="first-owner-email"
              name="first_owner_email"
              type="email"
              required
              maxlength={320}
              autocomplete="off"
              spellcheck="false"
              bind:value={firstOwnerEmail}
              oninput={() => (createKey = undefined)}
            />
            <Field.Description>No directory search or candidate results.</Field.Description>
          </Field.Field>
        </Field.Group>
      </Card.Content>
      <Card.Footer>
        <Button type="submit" disabled={pending} aria-busy={pending}>
          {#if pending}
            <Spinner data-icon="inline-start" aria-hidden="true" />
            Creating…
          {:else}
            <PlusIcon data-icon="inline-start" aria-hidden="true" />
            Create organization
          {/if}
        </Button>
      </Card.Footer>
    </Card.Root>
  </form>

  <Card.Root aria-labelledby="all-organizations-heading">
    <Card.Header>
      <Card.Action><Badge variant="outline">{organizations.length} loaded</Badge></Card.Action>
      <Card.Title><h2 id="all-organizations-heading">All organizations</h2></Card.Title>
      <Card.Description>Open a scoped, audited administrative context.</Card.Description>
    </Card.Header>
    <Card.Content>
      {#if loading}
        <LoadingCard label="Loading platform organizations" />
      {:else if organizations.length === 0}
        <Empty.Root>
          <Empty.Header>
            <Empty.Media variant="icon"><Building2Icon aria-hidden="true" /></Empty.Media>
            <Empty.Title><h3>No organizations exist yet</h3></Empty.Title>
            <Empty.Description
              >Use the form above to create the first organization.</Empty.Description
            >
          </Empty.Header>
        </Empty.Root>
      {:else}
        <Item.Group>
          {#each organizations as organization (organization.id)}
            <Item.Root variant="outline" role="listitem">
              <Item.Media variant="icon"><Building2Icon aria-hidden="true" /></Item.Media>
              <Item.Content>
                <Item.Title>{organization.display_name}</Item.Title>
                <Item.Description>Revision {organization.revision}</Item.Description>
              </Item.Content>
              <Item.Actions>
                <div class="flex flex-wrap items-center justify-end gap-2">
                  <Badge variant={organization.state === 'suspended' ? 'destructive' : 'secondary'}>
                    {organization.state === 'suspended' ? 'Suspended' : 'Active'}
                  </Badge>
                  <Button
                    href={resolve('/admin/organizations/[organization_id]', {
                      organization_id: organization.id,
                    })}
                    variant="outline"
                  >
                    Administer
                    <ChevronRightIcon data-icon="inline-end" aria-hidden="true" />
                  </Button>
                </div>
              </Item.Actions>
            </Item.Root>
          {/each}
        </Item.Group>
      {/if}
    </Card.Content>
    {#if nextCursor}
      <Card.Footer>
        <Button variant="outline" type="button" disabled={pending} onclick={loadMore}>
          {#if pending}
            <Spinner data-icon="inline-start" aria-hidden="true" />
            Loading…
          {:else}
            Load more organizations
          {/if}
        </Button>
      </Card.Footer>
    {/if}
  </Card.Root>
</section>
