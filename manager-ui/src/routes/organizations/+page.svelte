<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentOrganizationResponse,
    CurrentUserResponse,
  } from '$lib/api/generated/types.gen';
  import { loadCurrentOrganizations } from '$lib/api/organizations';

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

<section class="workspace" aria-labelledby="organizations-heading">
  <header class="workspace-heading">
    <div>
      <p class="eyebrow">Linex workspace</p>
      <h1 id="organizations-heading">Your organizations</h1>
      {#if user}
        <p class="lede">Signed in as @{user.github_login}. Choose the organization to work in.</p>
      {/if}
    </div>
    {#if user?.platform_administrator}
      <a class="admin-link" href={resolve('/admin/organizations')}>Platform administration</a>
    {/if}
  </header>

  {#if failure}
    <p class="status-card" role="alert">
      {failure.message}
      {#if failure.requestId}
        <span class="request-id">Request ID: {failure.requestId}</span>
      {/if}
    </p>
  {/if}

  {#if loading}
    <p class="loading" aria-live="polite">Loading organizations…</p>
  {:else if organizations.length === 0}
    <div class="empty-state">
      <h2>No organization access yet</h2>
      <p>An Owner can add this existing Linex account using your exact verified email.</p>
      {#if user?.platform_administrator}
        <a href={resolve('/admin/organizations')}>Create an organization</a>
      {/if}
    </div>
  {:else}
    <ul class="organization-grid">
      {#each organizations as organization (organization.id)}
        <li>
          <a
            href={resolve('/organizations/[organization_id]', {
              organization_id: organization.id,
            })}
          >
            <span class="organization-name">{organization.display_name}</span>
            <span class="organization-meta">
              {organization.role === 'owner' ? 'Owner' : 'Member'} ·
              {organization.state === 'suspended' ? 'Suspended' : 'Active'}
            </span>
          </a>
        </li>
      {/each}
    </ul>
    {#if nextCursor}
      <button
        class="secondary-action"
        type="button"
        disabled={loadingMore}
        aria-busy={loadingMore}
        onclick={loadMore}
      >
        {loadingMore ? 'Loading…' : 'Load more organizations'}
      </button>
    {/if}
  {/if}
</section>

<style>
  .workspace {
    width: 100%;
  }

  .workspace-heading {
    display: flex;
    align-items: end;
    justify-content: space-between;
    gap: 2rem;
    padding-bottom: 1.5rem;
    border-bottom: 1px solid #d8dad2;
  }

  h1 {
    max-width: none;
    font-size: clamp(2.4rem, 7vw, 4.5rem);
  }

  .admin-link,
  .empty-state a {
    color: #0a694a;
    font-weight: 750;
  }

  .organization-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 18rem), 1fr));
    gap: 1rem;
    margin: 2rem 0 0;
    padding: 0;
    list-style: none;
  }

  .organization-grid a {
    display: grid;
    min-height: 9rem;
    align-content: space-between;
    padding: 1.25rem;
    border: 1px solid #d4d9d4;
    border-radius: 0.85rem;
    color: #17221d;
    background: rgb(255 255 252 / 88%);
    text-decoration: none;
  }

  .organization-grid a:hover {
    border-color: #79a391;
    box-shadow: 0 0.6rem 1.8rem rgb(36 50 42 / 8%);
  }

  .organization-name {
    font-family: Georgia, 'Times New Roman', serif;
    font-size: 1.6rem;
  }

  .organization-meta,
  .loading,
  .empty-state p {
    color: #5d6962;
  }

  .empty-state {
    margin-top: 2rem;
    padding: 1.5rem;
    border: 1px dashed #aeb8b0;
    border-radius: 0.75rem;
  }

  .empty-state h2 {
    margin: 0;
  }

  .secondary-action {
    min-height: 2.75rem;
    margin-top: 1.5rem;
    padding: 0.65rem 1rem;
    border: 1px solid #8d9891;
    border-radius: 0.65rem;
    color: #17221d;
    background: #fff;
    cursor: pointer;
    font-weight: 700;
  }

  @media (max-width: 42rem) {
    .workspace-heading {
      align-items: start;
      flex-direction: column;
      gap: 1rem;
    }
  }
</style>
