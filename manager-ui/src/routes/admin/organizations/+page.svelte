<script lang="ts">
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

  let organizations = $state<OrganizationResponse[]>([]);
  let nextCursor = $state<string>();
  let displayName = $state('');
  let firstOwnerEmail = $state('');
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let loading = $state(true);
  let pending = $state(false);
  let createKey = $state<string>();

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
    organizations = cursor ? [...organizations, ...result.value.items] : result.value.items;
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
    pending = true;
    failure = undefined;
    success = undefined;
    createKey ??= newIdempotencyKey();
    const result = await createAdminOrganization(displayName, firstOwnerEmail, createKey);
    if (result.ok) {
      organizations = [...organizations, result.value.organization];
      displayName = '';
      firstOwnerEmail = '';
      createKey = undefined;
      success = `Created ${result.value.organization.display_name} with @${result.value.first_owner.github_login} as its first Owner.`;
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

<section class="workspace" aria-labelledby="admin-organizations-heading">
  <aside class="admin-banner" aria-label="Platform administrator context">
    Platform Administrator · Authority is derived from your current numeric GitHub ID on every
    request.
  </aside>
  <nav aria-label="Workspace navigation">
    <a href={resolve('/organizations')}>Your organizations</a>
  </nav>
  <header>
    <p class="eyebrow">Platform administration</p>
    <h1 id="admin-organizations-heading">Organizations</h1>
    <p class="lede">Cross-tenant reads and changes create durable audit events.</p>
  </header>

  <div aria-live="polite" aria-atomic="true">
    {#if failure}
      <p class="status-card" role="alert">
        {failure.message}
        {#if failure.requestId}
          <span class="request-id">Request ID: {failure.requestId}</span>
        {/if}
      </p>
    {:else if success}
      <p class="success-card">{success}</p>
    {/if}
  </div>

  <form class="creation-card" onsubmit={createNewOrganization}>
    <div>
      <p class="eyebrow">Atomic setup</p>
      <h2>Create organization</h2>
      <p>The organization and its first Owner commit together.</p>
    </div>
    <label for="new-organization-name">Display name</label>
    <input
      id="new-organization-name"
      name="display_name"
      required
      maxlength="120"
      bind:value={displayName}
      oninput={() => (createKey = undefined)}
    />
    <label for="first-owner-email">First Owner’s exact verified email</label>
    <input
      id="first-owner-email"
      name="first_owner_email"
      type="email"
      required
      maxlength="320"
      autocomplete="off"
      spellcheck="false"
      bind:value={firstOwnerEmail}
      oninput={() => (createKey = undefined)}
    />
    <button type="submit" disabled={pending} aria-busy={pending}>
      {pending ? 'Creating…' : 'Create organization'}
    </button>
  </form>

  <section class="organization-section" aria-labelledby="all-organizations-heading">
    <div class="section-heading">
      <h2 id="all-organizations-heading">All organizations</h2>
      <span>{organizations.length} loaded</span>
    </div>
    {#if loading}
      <p aria-live="polite">Loading organizations…</p>
    {:else if organizations.length === 0}
      <p>No organizations exist yet.</p>
    {:else}
      <ul>
        {#each organizations as organization (organization.id)}
          <li>
            <div>
              <strong>{organization.display_name}</strong>
              <span
                >{organization.state === 'suspended' ? 'Suspended' : 'Active'} · revision {organization.revision}</span
              >
            </div>
            <a
              href={resolve('/admin/organizations/[organization_id]', {
                organization_id: organization.id,
              })}>Administer</a
            >
          </li>
        {/each}
      </ul>
      {#if nextCursor}
        <button class="secondary-action" type="button" disabled={pending} onclick={loadMore}>
          {pending ? 'Loading…' : 'Load more organizations'}
        </button>
      {/if}
    {/if}
  </section>
</section>

<style>
  .workspace {
    width: 100%;
  }

  .admin-banner {
    margin-bottom: 1rem;
    padding: 0.8rem 1rem;
    border: 1px solid #9c7d23;
    border-radius: 0.55rem;
    color: #54420c;
    background: #fff3c4;
    font-weight: 700;
  }

  nav {
    margin-bottom: 2rem;
  }

  nav a,
  li a {
    color: #0a694a;
    font-weight: 750;
  }

  h1 {
    max-width: none;
  }

  h2 {
    margin: 0;
    font-family: Georgia, 'Times New Roman', serif;
    font-size: 1.55rem;
  }

  .success-card {
    padding: 0.9rem 1rem;
    border-left: 4px solid #0c7a55;
    color: #14573f;
    background: #e6f6ed;
  }

  .creation-card {
    display: grid;
    grid-template-columns: minmax(12rem, 1fr) minmax(12rem, 1fr) minmax(15rem, 1.2fr) auto;
    align-items: end;
    gap: 0.75rem;
    margin-top: 2rem;
    padding: 1.25rem;
    border: 1px solid #d4d9d4;
    border-radius: 0.8rem;
    background: rgb(255 255 252 / 88%);
  }

  .creation-card > div p:last-child {
    margin-bottom: 0;
    color: #5d6962;
  }

  label {
    display: grid;
    gap: 0.35rem;
    font-weight: 700;
  }

  input,
  button {
    min-height: 2.75rem;
    padding: 0.6rem 0.75rem;
    border: 1px solid #aeb8b0;
    border-radius: 0.55rem;
    font: inherit;
  }

  input {
    color: #17221d;
    background: #fff;
  }

  button {
    color: #fff;
    background: #17221d;
    cursor: pointer;
    font-weight: 700;
  }

  button:disabled {
    cursor: wait;
    opacity: 0.6;
  }

  .organization-section {
    margin-top: 2rem;
    padding: 1.25rem;
    border: 1px solid #d4d9d4;
    border-radius: 0.8rem;
    background: rgb(255 255 252 / 88%);
  }

  .section-heading,
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
  }

  .section-heading span,
  li span {
    color: #5d6962;
  }

  ul {
    margin: 1rem 0 0;
    padding: 0;
    list-style: none;
  }

  li {
    padding: 1rem 0;
    border-top: 1px solid #e0e3dd;
  }

  li div {
    display: grid;
    gap: 0.25rem;
  }

  .secondary-action {
    margin-top: 1rem;
    color: #17221d;
    background: #f7f8f5;
  }

  @media (max-width: 64rem) {
    .creation-card {
      grid-template-columns: 1fr 1fr;
    }
  }

  @media (max-width: 40rem) {
    .creation-card {
      grid-template-columns: 1fr;
    }
  }
</style>
