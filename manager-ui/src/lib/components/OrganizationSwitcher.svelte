<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import type { CurrentOrganizationResponse } from '$lib/api/generated/types.gen';

  let {
    organizations,
    currentId,
  }: { organizations: CurrentOrganizationResponse[]; currentId?: string } = $props();

  async function switchOrganization(event: Event) {
    const organizationId = (event.currentTarget as HTMLSelectElement).value;
    if (!organizationId || organizationId === currentId) return;
    await goto(resolve('/organizations/[organization_id]', { organization_id: organizationId }), {
      invalidateAll: true,
    });
  }
</script>

<div class="switcher">
  <label for="organization-switcher">Organization</label>
  <select id="organization-switcher" value={currentId ?? ''} onchange={switchOrganization}>
    {#if !currentId}
      <option value="">Choose an organization</option>
    {/if}
    {#each organizations as organization (organization.id)}
      <option value={organization.id}>{organization.display_name}</option>
    {/each}
  </select>
  {#if organizations.length >= 100}
    <a href={resolve('/organizations')}>See all organizations</a>
  {/if}
</div>

<style>
  .switcher {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.65rem;
  }

  label {
    color: #57635d;
    font-size: 0.78rem;
    font-weight: 750;
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }

  select {
    min-height: 2.65rem;
    max-width: min(22rem, 70vw);
    padding: 0.55rem 2.3rem 0.55rem 0.75rem;
    border: 1px solid #b8c0ba;
    border-radius: 0.55rem;
    color: #17221d;
    background: #fff;
    font: inherit;
  }

  a {
    color: #0a694a;
    font-size: 0.85rem;
    font-weight: 700;
  }
</style>
