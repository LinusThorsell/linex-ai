<script lang="ts">
  import { afterNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentOrganizationResponse,
    CurrentUserResponse,
    MembershipResponse,
    OrganizationResponse,
    OrganizationRoleDto,
  } from '$lib/api/generated/types.gen';
  import {
    addOwnedMember,
    changeOwnedMember,
    loadCurrentOrganizations,
    loadMembers,
    loadOrganization,
    newIdempotencyKey,
    removeOwnedMember,
    renameOwnedOrganization,
  } from '$lib/api/organizations';

  let user = $state<CurrentUserResponse>();
  let organizations = $state<CurrentOrganizationResponse[]>([]);
  let currentAccess = $state<CurrentOrganizationResponse>();
  let organization = $state<OrganizationResponse>();
  let members = $state<MembershipResponse[]>([]);
  let nextMemberCursor = $state<string>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let loading = $state(true);
  let pendingAction = $state<string>();
  let displayName = $state('');
  let memberEmail = $state('');
  let memberRole = $state<OrganizationRoleDto>('member');
  let loadGeneration = 0;
  let addMemberKey = $state<string>();

  const isOwner = $derived(currentAccess?.role === 'owner');
  const isSuspended = $derived(currentAccess?.state === 'suspended');

  function resetTenantState() {
    currentAccess = undefined;
    organization = undefined;
    members = [];
    nextMemberCursor = undefined;
    failure = undefined;
    success = undefined;
    displayName = '';
    memberEmail = '';
    addMemberKey = undefined;
    pendingAction = undefined;
  }

  async function handleUnauthorized(status?: number) {
    if (status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      return true;
    }
    return false;
  }

  async function loadWorkspace(organizationId: string) {
    const generation = ++loadGeneration;
    resetTenantState();
    loading = true;

    const [identity, organizationPage] = await Promise.all([
      loadCurrentUser().catch(() => undefined),
      loadCurrentOrganizations(),
    ]);
    if (generation !== loadGeneration) return;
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
    if (!organizationPage.ok) {
      if (await handleUnauthorized(organizationPage.status)) return;
      failure = organizationPage.failure;
      loading = false;
      return;
    }
    organizations = organizationPage.value.items;
    currentAccess = organizations.find((item) => item.id === organizationId);
    if (!currentAccess) {
      failure = { code: 'not_found', message: 'The requested resource is unavailable.' };
      loading = false;
      return;
    }
    if (currentAccess.state === 'suspended') {
      loading = false;
      return;
    }

    const [organizationResult, memberResult] = await Promise.all([
      loadOrganization(organizationId),
      loadMembers(organizationId),
    ]);
    if (generation !== loadGeneration) return;
    if (!organizationResult.ok) {
      if (await handleUnauthorized(organizationResult.status)) return;
      failure = organizationResult.failure;
      loading = false;
      return;
    }
    if (!memberResult.ok) {
      if (await handleUnauthorized(memberResult.status)) return;
      failure = memberResult.failure;
      loading = false;
      return;
    }
    organization = organizationResult.value;
    displayName = organization.display_name;
    members = memberResult.value.items;
    nextMemberCursor = memberResult.value.next_cursor ?? undefined;
    loading = false;
  }

  async function refreshCurrent() {
    const organizationId = page.params.organization_id;
    if (organizationId) await loadWorkspace(organizationId);
  }

  async function rename(event: SubmitEvent) {
    event.preventDefault();
    if (!organization || !isOwner) return;
    pendingAction = 'rename';
    failure = undefined;
    success = undefined;
    const result = await renameOwnedOrganization(
      organization.id,
      organization.revision,
      displayName,
    );
    if (result.ok) {
      organization = result.value;
      displayName = result.value.display_name;
      organizations = organizations.map((item) =>
        item.id === result.value.id ? { ...item, ...result.value } : item,
      );
      currentAccess = organizations.find((item) => item.id === result.value.id);
      success = 'Organization name updated.';
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function addExistingMember(event: SubmitEvent) {
    event.preventDefault();
    if (!organization || !isOwner) return;
    pendingAction = 'add-member';
    failure = undefined;
    success = undefined;
    addMemberKey ??= newIdempotencyKey();
    const result = await addOwnedMember(
      organization.id,
      { email: memberEmail, role: memberRole },
      addMemberKey,
    );
    if (result.ok) {
      members = [...members, result.value];
      memberEmail = '';
      memberRole = 'member';
      addMemberKey = undefined;
      success = `Added @${result.value.github_login}.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function changeRole(member: MembershipResponse) {
    if (!organization || !isOwner) return;
    pendingAction = `role-${member.id}`;
    failure = undefined;
    success = undefined;
    const nextRole: OrganizationRoleDto = member.role === 'owner' ? 'member' : 'owner';
    const result = await changeOwnedMember(organization.id, member.id, member.revision, nextRole);
    if (result.ok) {
      members = members.map((item) => (item.id === result.value.id ? result.value : item));
      if (member.id === currentAccess?.membership_id) {
        currentAccess = { ...currentAccess, role: result.value.role };
      }
      success = `@${result.value.github_login} is now ${result.value.role === 'owner' ? 'an Owner' : 'a Member'}.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function removeMembership(member: MembershipResponse) {
    if (!organization || !isOwner) return;
    pendingAction = `remove-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await removeOwnedMember(organization.id, member.id, member.revision);
    if (result.ok) {
      members = members.filter((item) => item.id !== member.id);
      success = `Removed @${member.github_login}.`;
      if (member.id === currentAccess?.membership_id) {
        await goto(resolve('/organizations'), { replaceState: true, invalidateAll: true });
        return;
      }
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function loadMoreMembers() {
    if (!organization || !nextMemberCursor) return;
    pendingAction = 'more-members';
    const result = await loadMembers(organization.id, nextMemberCursor);
    if (result.ok) {
      members = [...members, ...result.value.items];
      nextMemberCursor = result.value.next_cursor ?? undefined;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  afterNavigate(() => {
    const organizationId = page.params.organization_id;
    if (organizationId) void loadWorkspace(organizationId);
  });
</script>

<svelte:head>
  <title>{currentAccess?.display_name ?? 'Organization'} · Linex</title>
</svelte:head>

<section class="workspace" aria-labelledby="organization-heading">
  {#if user?.platform_administrator}
    <aside class="admin-banner" aria-label="Platform administrator context">
      Platform Administrator · Tenant access is being re-authorized server-side.
      <a href={resolve('/admin/organizations')}>Return to platform administration</a>
    </aside>
  {/if}

  <nav class="workspace-navigation" aria-label="Organization navigation">
    <a href={resolve('/organizations')}>All organizations</a>
    {#if organizations.length > 0}
      <OrganizationSwitcher {organizations} currentId={currentAccess?.id} />
    {/if}
  </nav>

  {#if loading}
    <p class="loading" aria-live="polite">Loading organization…</p>
  {:else if isSuspended && currentAccess}
    <div class="suspended-state">
      <p class="eyebrow">Organization suspended</p>
      <h1 id="organization-heading">{currentAccess.display_name} is unavailable.</h1>
      <p class="lede">
        Your membership is preserved, but tenant reads and changes are blocked until a Platform
        Administrator reactivates this organization. Your Linex sign-in and access to other active
        organizations are unchanged.
      </p>
      {#if user?.platform_administrator}
        <a
          class="primary-action"
          href={resolve('/admin/organizations/[organization_id]', {
            organization_id: currentAccess.id,
          })}>Manage suspension</a
        >
      {/if}
    </div>
  {:else if organization}
    <header class="workspace-heading">
      <div>
        <p class="eyebrow">{isOwner ? 'Organization Owner' : 'Organization Member'}</p>
        <h1 id="organization-heading">{organization.display_name}</h1>
        <p class="lede">Membership and organization access are enforced on every request.</p>
      </div>
    </header>

    <div class="feedback" aria-live="polite" aria-atomic="true">
      {#if failure}
        <p class="status-card" role="alert">
          {failure.message}
          {#if failure.requestId}
            <span class="request-id">Request ID: {failure.requestId}</span>
          {/if}
          {#if failure.code === 'revision_conflict'}
            <button type="button" class="inline-action" onclick={refreshCurrent}>Refresh</button>
          {/if}
        </p>
      {:else if success}
        <p class="success-card">{success}</p>
      {/if}
    </div>

    {#if isOwner}
      <div class="management-grid">
        <form class="management-card" onsubmit={rename}>
          <h2>Organization name</h2>
          <label for="organization-name">Display name</label>
          <input
            id="organization-name"
            name="display_name"
            required
            maxlength="120"
            bind:value={displayName}
          />
          <button type="submit" disabled={pendingAction !== undefined}>
            {pendingAction === 'rename' ? 'Saving…' : 'Save name'}
          </button>
        </form>

        <form class="management-card" onsubmit={addExistingMember}>
          <h2>Add existing account</h2>
          <p>Enter one complete current verified email. Linex never returns candidates.</p>
          <label for="member-email">Exact verified email</label>
          <input
            id="member-email"
            name="email"
            type="email"
            required
            maxlength="320"
            autocomplete="off"
            spellcheck="false"
            bind:value={memberEmail}
            oninput={() => (addMemberKey = undefined)}
          />
          <label for="member-role">Organization role</label>
          <select
            id="member-role"
            name="role"
            bind:value={memberRole}
            onchange={() => (addMemberKey = undefined)}
          >
            <option value="member">Member</option>
            <option value="owner">Owner</option>
          </select>
          <button type="submit" disabled={pendingAction !== undefined}>
            {pendingAction === 'add-member' ? 'Adding…' : 'Add account'}
          </button>
        </form>
      </div>
    {/if}

    <section class="members" aria-labelledby="members-heading">
      <div class="section-heading">
        <div>
          <p class="eyebrow">Directory-free membership</p>
          <h2 id="members-heading">Members</h2>
        </div>
        <span>{members.length} loaded</span>
      </div>
      <ul class="member-list">
        {#each members as member (member.id)}
          <li>
            <div>
              <strong>{member.display_name ?? `@${member.github_login}`}</strong>
              <span>@{member.github_login} · {member.role === 'owner' ? 'Owner' : 'Member'}</span>
              {#if member.suspended_user}<span class="suspended-label">User suspended</span>{/if}
            </div>
            {#if isOwner}
              <div class="member-actions">
                <button
                  type="button"
                  disabled={pendingAction !== undefined}
                  onclick={() => changeRole(member)}
                >
                  {member.role === 'owner' ? 'Make Member' : 'Make Owner'}
                </button>
                <button
                  class="danger-action"
                  type="button"
                  disabled={pendingAction !== undefined}
                  onclick={() => removeMembership(member)}>Remove</button
                >
              </div>
            {/if}
          </li>
        {/each}
      </ul>
      {#if nextMemberCursor}
        <button
          type="button"
          class="secondary-action"
          disabled={pendingAction !== undefined}
          onclick={loadMoreMembers}
          >{pendingAction === 'more-members' ? 'Loading…' : 'Load more members'}</button
        >
      {/if}
    </section>

    <section class="project-placeholder" aria-labelledby="projects-heading">
      <p class="eyebrow">Projects</p>
      <h2 id="projects-heading">No project access yet</h2>
      <p>Project roles and project setup arrive in the next authorization package.</p>
    </section>
  {:else if failure}
    <div>
      <p class="eyebrow">Organization access</p>
      <h1 id="organization-heading">This organization is unavailable.</h1>
      <p class="status-card" role="alert">
        {failure.message}
        {#if failure.requestId}
          <span class="request-id">Request ID: {failure.requestId}</span>
        {/if}
      </p>
    </div>
  {/if}
</section>

<style>
  .workspace {
    width: 100%;
  }

  .admin-banner {
    display: flex;
    flex-wrap: wrap;
    justify-content: space-between;
    gap: 0.75rem;
    margin-bottom: 1rem;
    padding: 0.8rem 1rem;
    border: 1px solid #9c7d23;
    border-radius: 0.55rem;
    color: #54420c;
    background: #fff3c4;
    font-weight: 700;
  }

  .admin-banner a,
  .workspace-navigation > a {
    color: #0a694a;
  }

  .workspace-navigation {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    margin-bottom: 2rem;
    padding-bottom: 1rem;
    border-bottom: 1px solid #d8dad2;
  }

  .workspace-navigation > a {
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

  .feedback {
    min-height: 1rem;
  }

  .success-card {
    padding: 0.9rem 1rem;
    border-left: 4px solid #0c7a55;
    color: #14573f;
    background: #e6f6ed;
  }

  .inline-action {
    margin-left: 0.75rem;
    border: 0;
    color: inherit;
    background: transparent;
    cursor: pointer;
    font-weight: 750;
    text-decoration: underline;
  }

  .management-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr));
    gap: 1rem;
    margin-top: 2rem;
  }

  .management-card,
  .members,
  .project-placeholder,
  .suspended-state {
    padding: 1.35rem;
    border: 1px solid #d4d9d4;
    border-radius: 0.8rem;
    background: rgb(255 255 252 / 88%);
  }

  .management-card {
    display: grid;
    align-content: start;
    gap: 0.7rem;
  }

  .management-card p,
  .project-placeholder p,
  .member-list span,
  .section-heading span,
  .loading {
    color: #5d6962;
  }

  label {
    margin-top: 0.35rem;
    font-weight: 700;
  }

  input,
  select,
  form button,
  .member-actions button,
  .secondary-action {
    min-height: 2.75rem;
    padding: 0.6rem 0.75rem;
    border: 1px solid #aeb8b0;
    border-radius: 0.55rem;
    font: inherit;
  }

  input,
  select {
    color: #17221d;
    background: #fff;
  }

  form button,
  .member-actions button,
  .secondary-action {
    color: #17221d;
    background: #f7f8f5;
    cursor: pointer;
    font-weight: 700;
  }

  button:disabled {
    cursor: wait;
    opacity: 0.6;
  }

  .members,
  .project-placeholder {
    margin-top: 1rem;
  }

  .section-heading {
    display: flex;
    align-items: end;
    justify-content: space-between;
    gap: 1rem;
  }

  .member-list {
    margin: 1.2rem 0 0;
    padding: 0;
    list-style: none;
  }

  .member-list li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
    padding: 1rem 0;
    border-top: 1px solid #e0e3dd;
  }

  .member-list li > div:first-child {
    display: grid;
    gap: 0.2rem;
  }

  .member-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: end;
    gap: 0.5rem;
  }

  .member-actions .danger-action {
    color: #792e25;
    border-color: #d0a49f;
    background: #fff5f3;
  }

  .suspended-label {
    color: #792e25 !important;
    font-weight: 750;
  }

  .secondary-action {
    margin-top: 1rem;
  }

  @media (max-width: 40rem) {
    .member-list li {
      align-items: stretch;
      flex-direction: column;
    }

    .member-actions {
      justify-content: start;
    }
  }
</style>
