<script lang="ts">
  import { afterNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    AdminMembershipResponse,
    OrganizationResponse,
    OrganizationRoleDto,
  } from '$lib/api/generated/types.gen';
  import {
    addMemberAsAdmin,
    changeMemberAsAdmin,
    loadAdminMembers,
    loadAdminOrganization,
    newIdempotencyKey,
    removeMemberAsAdmin,
    renameOrganizationAsAdmin,
    transitionAdminOrganization,
    transitionAdminUser,
  } from '$lib/api/organizations';

  let reason = $state('');
  let organization = $state<OrganizationResponse>();
  let members = $state<AdminMembershipResponse[]>([]);
  let nextMemberCursor = $state<string>();
  let displayName = $state('');
  let memberEmail = $state('');
  let memberRole = $state<OrganizationRoleDto>('member');
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let identityChecked = $state(false);
  let loading = $state(false);
  let pendingAction = $state<string>();
  let loadGeneration = 0;
  let addMemberKey = $state<string>();

  function resetScopedState() {
    loadGeneration += 1;
    reason = '';
    organization = undefined;
    members = [];
    nextMemberCursor = undefined;
    displayName = '';
    memberEmail = '';
    addMemberKey = undefined;
    failure = undefined;
    success = undefined;
    pendingAction = undefined;
  }

  async function verifyAdministrator() {
    const result = await loadCurrentUser().catch(() => undefined);
    if (!result?.data) {
      if (result?.response?.status === 401) {
        await goto(resolve('/login'), { replaceState: true });
        return;
      }
      failure = safeApiFailure(result?.error);
      identityChecked = true;
      return;
    }
    if (!result.data.platform_administrator) {
      await goto(resolve('/no-access'), { replaceState: true });
      return;
    }
    identityChecked = true;
  }

  async function handleUnauthorized(status?: number) {
    if (status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      return true;
    }
    if (status === 403) {
      await goto(resolve('/no-access'), { replaceState: true });
      return true;
    }
    return false;
  }

  async function openAdministration(event: SubmitEvent) {
    event.preventDefault();
    loading = true;
    failure = undefined;
    success = undefined;
    const generation = ++loadGeneration;
    const organizationId = page.params.organization_id;
    if (!organizationId) {
      failure = { code: 'not_found', message: 'The requested resource is unavailable.' };
      loading = false;
      return;
    }
    const [organizationResult, memberResult] = await Promise.all([
      loadAdminOrganization(organizationId, reason),
      loadAdminMembers(organizationId, reason),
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
    displayName = organizationResult.value.display_name;
    members = memberResult.value.items;
    nextMemberCursor = memberResult.value.next_cursor ?? undefined;
    loading = false;
  }

  async function rename(event: SubmitEvent) {
    event.preventDefault();
    if (!organization) return;
    pendingAction = 'rename';
    failure = undefined;
    success = undefined;
    const result = await renameOrganizationAsAdmin(
      organization.id,
      organization.revision,
      displayName,
      reason,
    );
    if (result.ok) {
      organization = result.value;
      displayName = result.value.display_name;
      success = 'Organization name updated and audited.';
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function transitionOrganization() {
    if (!organization) return;
    const target = organization.state === 'active' ? 'suspended' : 'active';
    pendingAction = 'transition-organization';
    failure = undefined;
    success = undefined;
    const result = await transitionAdminOrganization(
      organization.id,
      organization.revision,
      target,
      reason,
    );
    if (result.ok) {
      organization = result.value;
      success = `${result.value.display_name} is now ${result.value.state}. Memberships and global sessions were preserved.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function addExistingMember(event: SubmitEvent) {
    event.preventDefault();
    if (!organization) return;
    pendingAction = 'add-member';
    failure = undefined;
    success = undefined;
    addMemberKey ??= newIdempotencyKey();
    const result = await addMemberAsAdmin(
      organization.id,
      { email: memberEmail, role: memberRole },
      reason,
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

  async function changeRole(member: AdminMembershipResponse) {
    if (!organization) return;
    pendingAction = `role-${member.id}`;
    failure = undefined;
    success = undefined;
    const nextRole: OrganizationRoleDto = member.role === 'owner' ? 'member' : 'owner';
    const result = await changeMemberAsAdmin(
      organization.id,
      member.id,
      member.revision,
      nextRole,
      reason,
    );
    if (result.ok) {
      members = members.map((item) => (item.id === result.value.id ? result.value : item));
      success = `@${result.value.github_login} is now ${result.value.role === 'owner' ? 'an Owner' : 'a Member'}.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function removeMembership(member: AdminMembershipResponse) {
    if (!organization) return;
    pendingAction = `remove-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await removeMemberAsAdmin(organization.id, member.id, member.revision, reason);
    if (result.ok) {
      members = members.filter((item) => item.id !== member.id);
      success = `Removed @${member.github_login}.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function transitionUser(member: AdminMembershipResponse) {
    const target = member.suspended_user ? 'active' : 'suspended';
    pendingAction = `user-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await transitionAdminUser(member.user_id, target, reason);
    if (result.ok) {
      members = members.map((item) =>
        item.user_id === member.user_id
          ? { ...item, suspended_user: result.value.state === 'suspended' }
          : item,
      );
      success = `@${member.github_login} is now ${result.value.state}. Reactivation never revives old sessions.`;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function loadMoreMembers() {
    if (!organization || !nextMemberCursor) return;
    pendingAction = 'more-members';
    const result = await loadAdminMembers(organization.id, reason, nextMemberCursor);
    if (result.ok) {
      members = [...members, ...result.value.items];
      nextMemberCursor = result.value.next_cursor ?? undefined;
    } else if (!(await handleUnauthorized(result.status))) {
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  afterNavigate(() => {
    resetScopedState();
    void verifyAdministrator();
  });
</script>

<svelte:head>
  <title>{organization?.display_name ?? 'Organization administration'} · Linex</title>
</svelte:head>

<section class="workspace" aria-labelledby="admin-organization-heading">
  <aside class="admin-banner" aria-label="Platform administrator context">
    Platform Administrator · Scoped cross-tenant context · Every protected read and change is
    durably audited.
  </aside>
  <nav aria-label="Platform administration navigation">
    <a href={resolve('/admin/organizations')}>All platform organizations</a>
  </nav>

  {#if !identityChecked}
    <p aria-live="polite">Checking platform authority…</p>
  {:else if !organization}
    <div class="reason-gate">
      <p class="eyebrow">Audited access</p>
      <h1 id="admin-organization-heading">State your reason.</h1>
      <p class="lede">
        A bounded administrative reason is stored with each scoped audit event. Do not enter
        secrets, email addresses, source content, or request bodies.
      </p>
      <form onsubmit={openAdministration}>
        <label for="access-reason">Reason for organization access</label>
        <textarea
          id="access-reason"
          name="reason"
          required
          minlength="1"
          maxlength="500"
          bind:value={reason}></textarea>
        <button type="submit" disabled={loading} aria-busy={loading}>
          {loading ? 'Opening…' : 'Open audited administration'}
        </button>
      </form>
      {#if failure}
        <p class="status-card" role="alert">
          {failure.message}
          {#if failure.requestId}
            <span class="request-id">Request ID: {failure.requestId}</span>
          {/if}
        </p>
      {/if}
    </div>
  {:else}
    <header>
      <p class="eyebrow">Platform organization</p>
      <h1 id="admin-organization-heading">{organization.display_name}</h1>
      <p class="lede">
        {organization.state === 'suspended' ? 'Suspended tenant access' : 'Active tenant access'} · revision
        {organization.revision}
      </p>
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

    <div class="management-grid">
      <form class="management-card" onsubmit={rename}>
        <h2>Organization identity</h2>
        <label for="admin-organization-name">Display name</label>
        <input
          id="admin-organization-name"
          name="display_name"
          required
          maxlength="120"
          bind:value={displayName}
        />
        <button type="submit" disabled={pendingAction !== undefined}>
          {pendingAction === 'rename' ? 'Saving…' : 'Save name'}
        </button>
      </form>

      <section class="management-card" aria-labelledby="lifecycle-heading">
        <h2 id="lifecycle-heading">Lifecycle</h2>
        <p>
          Suspension blocks tenant access immediately while preserving global sessions, memberships,
          and other organizations.
        </p>
        <button
          class:danger-action={organization.state === 'active'}
          type="button"
          disabled={pendingAction !== undefined}
          onclick={transitionOrganization}
        >
          {#if pendingAction === 'transition-organization'}
            Committing…
          {:else if organization.state === 'active'}
            Suspend organization
          {:else}
            Reactivate organization
          {/if}
        </button>
      </section>

      <form class="management-card" onsubmit={addExistingMember}>
        <h2>Add existing account</h2>
        <p>Exact current verified email only. No candidates or partial matches are returned.</p>
        <label for="admin-member-email">Exact verified email</label>
        <input
          id="admin-member-email"
          name="email"
          type="email"
          required
          maxlength="320"
          autocomplete="off"
          spellcheck="false"
          bind:value={memberEmail}
          oninput={() => (addMemberKey = undefined)}
        />
        <label for="admin-member-role">Organization role</label>
        <select
          id="admin-member-role"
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

    <section class="members" aria-labelledby="admin-members-heading">
      <div class="section-heading">
        <div>
          <p class="eyebrow">Audited membership</p>
          <h2 id="admin-members-heading">Members</h2>
        </div>
        <span>{members.length} loaded</span>
      </div>
      <ul>
        {#each members as member (member.id)}
          <li>
            <div class="member-identity">
              <strong>{member.display_name ?? `@${member.github_login}`}</strong>
              <span>@{member.github_login} · {member.role === 'owner' ? 'Owner' : 'Member'}</span>
              {#if member.suspended_user}<span class="suspended-label">User suspended</span>{/if}
            </div>
            <div class="member-actions">
              <button
                type="button"
                disabled={pendingAction !== undefined}
                onclick={() => changeRole(member)}
                >{member.role === 'owner' ? 'Make Member' : 'Make Owner'}</button
              >
              <button
                type="button"
                disabled={pendingAction !== undefined}
                onclick={() => transitionUser(member)}
                >{member.suspended_user ? 'Reactivate user' : 'Suspend user'}</button
              >
              <button
                class="danger-action"
                type="button"
                disabled={pendingAction !== undefined}
                onclick={() => removeMembership(member)}>Remove</button
              >
            </div>
          </li>
        {/each}
      </ul>
      {#if nextMemberCursor}
        <button
          class="secondary-action"
          type="button"
          disabled={pendingAction !== undefined}
          onclick={loadMoreMembers}
          >{pendingAction === 'more-members' ? 'Loading…' : 'Load more members'}</button
        >
      {/if}
    </section>
  {/if}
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

  nav a {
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

  .reason-gate {
    width: min(100%, 42rem);
    padding: clamp(1.5rem, 5vw, 3rem);
    border: 1px solid #d4d9d4;
    border-radius: 1rem;
    background: rgb(255 255 252 / 88%);
  }

  .reason-gate form,
  .management-card {
    display: grid;
    gap: 0.7rem;
  }

  .reason-gate form {
    margin-top: 1.5rem;
  }

  textarea {
    min-height: 7rem;
    resize: vertical;
  }

  label {
    font-weight: 700;
  }

  input,
  select,
  textarea,
  button {
    min-height: 2.75rem;
    padding: 0.6rem 0.75rem;
    border: 1px solid #aeb8b0;
    border-radius: 0.55rem;
    font: inherit;
  }

  input,
  select,
  textarea {
    color: #17221d;
    background: #fff;
  }

  button {
    color: #17221d;
    background: #f7f8f5;
    cursor: pointer;
    font-weight: 700;
  }

  button:disabled {
    cursor: wait;
    opacity: 0.6;
  }

  .danger-action {
    color: #792e25;
    border-color: #d0a49f;
    background: #fff5f3;
  }

  .success-card {
    padding: 0.9rem 1rem;
    border-left: 4px solid #0c7a55;
    color: #14573f;
    background: #e6f6ed;
  }

  .management-grid {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 20rem), 1fr));
    gap: 1rem;
    margin-top: 2rem;
  }

  .management-card,
  .members {
    align-content: start;
    padding: 1.25rem;
    border: 1px solid #d4d9d4;
    border-radius: 0.8rem;
    background: rgb(255 255 252 / 88%);
  }

  .management-card p,
  .section-heading span,
  .member-identity span {
    color: #5d6962;
  }

  .members {
    margin-top: 1rem;
  }

  .section-heading,
  li {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 1rem;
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

  .member-identity {
    display: grid;
    gap: 0.2rem;
  }

  .member-actions {
    display: flex;
    flex-wrap: wrap;
    justify-content: end;
    gap: 0.5rem;
  }

  .suspended-label {
    color: #792e25 !important;
    font-weight: 750;
  }

  .secondary-action {
    margin-top: 1rem;
  }

  @media (max-width: 46rem) {
    li {
      align-items: stretch;
      flex-direction: column;
    }

    .member-actions {
      justify-content: start;
    }
  }
</style>
