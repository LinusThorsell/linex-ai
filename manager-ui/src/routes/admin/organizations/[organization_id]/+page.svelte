<script lang="ts">
  import CirclePauseIcon from '@lucide/svelte/icons/circle-pause';
  import CirclePlayIcon from '@lucide/svelte/icons/circle-play';
  import MoreHorizontalIcon from '@lucide/svelte/icons/more-horizontal';
  import PlusIcon from '@lucide/svelte/icons/plus';
  import SaveIcon from '@lucide/svelte/icons/save';
  import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
  import UsersIcon from '@lucide/svelte/icons/users';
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
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import { getBreadcrumbLabelState } from '$lib/components/breadcrumb-context';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import * as Empty from '$lib/components/ui/empty';
  import * as Field from '$lib/components/ui/field';
  import { Input } from '$lib/components/ui/input';
  import * as NativeSelect from '$lib/components/ui/native-select';
  import { Spinner } from '$lib/components/ui/spinner';
  import * as Table from '$lib/components/ui/table';
  import { Textarea } from '$lib/components/ui/textarea';

  const breadcrumbLabels = getBreadcrumbLabelState();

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
  let organizationDialogOpen = $state(false);
  let memberDialogOpen = $state(false);
  let selectedMember = $state<AdminMembershipResponse>();
  let selectedMemberAction = $state<'demote' | 'remove' | 'suspend' | 'reactivate'>();
  type AdminScope = { generation: number; organizationId: string };
  const organizationIsActive = $derived(organization?.state === 'active');

  function mergeById<T extends { id: string }>(current: T[], incoming: T[]): T[] {
    const merged = [...current];
    for (const item of incoming) {
      const index = merged.findIndex((candidate) => candidate.id === item.id);
      if (index === -1) merged.push(item);
      else merged[index] = item;
    }
    return merged;
  }

  function adminScope(organizationId: string): AdminScope {
    return { generation: loadGeneration, organizationId };
  }

  function adminScopeIsCurrent(scope: AdminScope): boolean {
    return (
      scope.generation === loadGeneration && page.params.organization_id === scope.organizationId
    );
  }

  function resetScopedState() {
    loadGeneration += 1;
    reason = '';
    organization = undefined;
    members = [];
    nextMemberCursor = undefined;
    displayName = '';
    memberEmail = '';
    memberRole = 'member';
    addMemberKey = undefined;
    failure = undefined;
    success = undefined;
    identityChecked = false;
    loading = false;
    pendingAction = undefined;
    organizationDialogOpen = false;
    memberDialogOpen = false;
    selectedMember = undefined;
    selectedMemberAction = undefined;
  }

  async function verifyAdministrator() {
    const generation = loadGeneration;
    const organizationId = page.params.organization_id;
    const result = await loadCurrentUser().catch(() => undefined);
    if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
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
    if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
    if (!organizationResult.ok) {
      if (await handleUnauthorized(organizationResult.status)) return;
      if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
      failure = organizationResult.failure;
      loading = false;
      return;
    }
    if (!memberResult.ok) {
      if (await handleUnauthorized(memberResult.status)) return;
      if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
      failure = memberResult.failure;
      loading = false;
      return;
    }
    organization = organizationResult.value;
    breadcrumbLabels.set(page.url.pathname, organizationResult.value.display_name);
    displayName = organizationResult.value.display_name;
    members = memberResult.value.items;
    nextMemberCursor = memberResult.value.next_cursor ?? undefined;
    loading = false;
  }

  async function rename(event: SubmitEvent) {
    event.preventDefault();
    if (!organization) return;
    const scope = adminScope(organization.id);
    const revision = organization.revision;
    const requestedDisplayName = displayName;
    const adminReason = reason;
    pendingAction = 'rename';
    failure = undefined;
    success = undefined;
    const result = await renameOrganizationAsAdmin(
      organization.id,
      revision,
      requestedDisplayName,
      adminReason,
    );
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      organization = result.value;
      breadcrumbLabels.set(page.url.pathname, result.value.display_name);
      displayName = result.value.display_name;
      success = 'Organization name updated and audited.';
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function transitionOrganization() {
    if (!organization) return;
    const scope = adminScope(organization.id);
    const revision = organization.revision;
    const adminReason = reason;
    organizationDialogOpen = false;
    const target = organization.state === 'active' ? 'suspended' : 'active';
    pendingAction = 'transition-organization';
    failure = undefined;
    success = undefined;
    const result = await transitionAdminOrganization(
      organization.id,
      revision,
      target,
      adminReason,
    );
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      organization = result.value;
      success = `${result.value.display_name} is now ${result.value.state}. Memberships and global sessions were preserved.`;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function addExistingMember(event: SubmitEvent) {
    event.preventDefault();
    if (!organization) return;
    const scope = adminScope(organization.id);
    const collectionWasIncomplete = nextMemberCursor !== undefined;
    const adminReason = reason;
    pendingAction = 'add-member';
    failure = undefined;
    success = undefined;
    addMemberKey ??= newIdempotencyKey();
    const result = await addMemberAsAdmin(
      organization.id,
      { email: memberEmail, role: memberRole },
      adminReason,
      addMemberKey,
    );
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      memberEmail = '';
      memberRole = 'member';
      addMemberKey = undefined;
      success = `Added @${result.value.github_login}.`;
      if (collectionWasIncomplete) {
        const refreshed = await loadAdminMembers(scope.organizationId, adminReason);
        if (!adminScopeIsCurrent(scope)) return;
        if (refreshed.ok) {
          members = refreshed.value.items;
          nextMemberCursor = refreshed.value.next_cursor ?? undefined;
        } else {
          if (await handleUnauthorized(refreshed.status)) return;
          if (!adminScopeIsCurrent(scope)) return;
          failure = refreshed.failure;
        }
      } else {
        members = mergeById(members, [result.value]);
      }
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function changeRole(member: AdminMembershipResponse) {
    if (!organization) return;
    const scope = adminScope(organization.id);
    const adminReason = reason;
    pendingAction = `role-${member.id}`;
    failure = undefined;
    success = undefined;
    const nextRole: OrganizationRoleDto = member.role === 'owner' ? 'member' : 'owner';
    const result = await changeMemberAsAdmin(
      organization.id,
      member.id,
      member.revision,
      nextRole,
      adminReason,
    );
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = members.map((item) => (item.id === result.value.id ? result.value : item));
      success = `@${result.value.github_login} is now ${result.value.role === 'owner' ? 'an Owner' : 'a Member'}.`;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function removeMembership(member: AdminMembershipResponse) {
    if (!organization) return;
    const scope = adminScope(organization.id);
    const adminReason = reason;
    pendingAction = `remove-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await removeMemberAsAdmin(
      organization.id,
      member.id,
      member.revision,
      adminReason,
    );
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = members.filter((item) => item.id !== member.id);
      success = `Removed @${member.github_login}.`;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function transitionUser(member: AdminMembershipResponse) {
    if (!organization) return;
    const scope = adminScope(organization.id);
    const adminReason = reason;
    const target = member.suspended_user ? 'active' : 'suspended';
    pendingAction = `user-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await transitionAdminUser(member.user_id, target, adminReason);
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = members.map((item) =>
        item.user_id === member.user_id
          ? { ...item, suspended_user: result.value.state === 'suspended' }
          : item,
      );
      success = `@${member.github_login} is now ${result.value.state}. Reactivation never revives old sessions.`;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  function requestMemberConfirmation(
    member: AdminMembershipResponse,
    action: 'demote' | 'remove' | 'suspend' | 'reactivate',
  ) {
    selectedMember = member;
    selectedMemberAction = action;
    memberDialogOpen = true;
  }

  async function confirmMemberAction() {
    if (!selectedMember || !selectedMemberAction) return;
    if (!organization) return;
    const scope = adminScope(organization.id);
    const member = selectedMember;
    const action = selectedMemberAction;
    memberDialogOpen = false;
    if (action === 'demote') {
      await changeRole(member);
    } else if (action === 'remove') {
      await removeMembership(member);
    } else {
      await transitionUser(member);
    }
    if (!adminScopeIsCurrent(scope)) return;
    selectedMember = undefined;
    selectedMemberAction = undefined;
  }

  async function loadMoreMembers() {
    if (!organization || !nextMemberCursor) return;
    const scope = adminScope(organization.id);
    const cursor = nextMemberCursor;
    const adminReason = reason;
    pendingAction = 'more-members';
    const result = await loadAdminMembers(scope.organizationId, adminReason, cursor);
    if (!adminScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = mergeById(members, result.value.items);
      nextMemberCursor = result.value.next_cursor ?? undefined;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!adminScopeIsCurrent(scope)) return;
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

<section class="grid w-full gap-6" aria-labelledby="admin-organization-heading">
  <AdminContextBanner
    description="Scoped cross-tenant context. Every protected read and change is durably audited."
  />
  {#if !identityChecked}
    <LoadingCard label="Checking platform authority" />
  {:else if !organization}
    <Card.Root class="max-w-2xl">
      <Card.Header>
        <Card.Action><Badge variant="outline">Audited access</Badge></Card.Action>
        <ShieldCheckIcon class="text-muted-foreground size-8" aria-hidden="true" />
        <Card.Title>
          <h1 id="admin-organization-heading" class="text-3xl tracking-tight">
            State your reason.
          </h1>
        </Card.Title>
        <Card.Description class="text-base leading-7">
          A bounded administrative reason is stored with each scoped audit event. Do not enter
          secrets, email addresses, source content, or request bodies.
        </Card.Description>
      </Card.Header>
      <form onsubmit={openAdministration}>
        <Card.Content>
          <Field.Group>
            <Field.Field>
              <Field.Label for="access-reason">Reason for organization access</Field.Label>
              <Textarea
                id="access-reason"
                name="reason"
                required
                minlength={1}
                maxlength={500}
                bind:value={reason}
              />
              <Field.Description>1–500 characters. Safe operational context only.</Field.Description
              >
            </Field.Field>
          </Field.Group>
        </Card.Content>
        <Card.Footer class="flex-col items-stretch gap-4 sm:items-start">
          <Button type="submit" disabled={loading} aria-busy={loading}>
            {#if loading}
              <Spinner data-icon="inline-start" aria-hidden="true" />
              Opening…
            {:else}
              <ShieldCheckIcon data-icon="inline-start" aria-hidden="true" />
              Open audited administration
            {/if}
          </Button>
          <ApiFeedback {failure} />
        </Card.Footer>
      </form>
    </Card.Root>
  {:else}
    <nav aria-label="Organization integrations">
      <Button
        href={resolve('/admin/organizations/[organization_id]/credentials/codex', {
          organization_id: organization.id,
        })}
        variant="outline">Codex credentials</Button
      >
      <Button
        href={resolve('/admin/organizations/[organization_id]/secrets', {
          organization_id: organization.id,
        })}
        variant="outline">Secrets</Button
      >
      <Button
        href={resolve('/admin/organizations/[organization_id]/projects', {
          organization_id: organization.id,
        })}
        variant="outline">Projects</Button
      >
      <Button
        href={resolve('/admin/organizations/[organization_id]/connections/github', {
          organization_id: organization.id,
        })}
        variant="outline">GitHub connections</Button
      >
    </nav>
    <header class="grid gap-2">
      <div class="flex flex-wrap items-center gap-2">
        <Badge variant="secondary">Platform organization</Badge>
        <Badge variant={organization.state === 'suspended' ? 'destructive' : 'outline'}>
          {organization.state === 'suspended' ? 'Suspended' : 'Active'}
        </Badge>
      </div>
      <h1 id="admin-organization-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
        {organization.display_name}
      </h1>
      <p class="text-muted-foreground">Revision {organization.revision}</p>
    </header>

    <ApiFeedback {failure} {success} />

    <div class="grid gap-4 lg:grid-cols-3">
      <form onsubmit={rename}>
        <Card.Root class="h-full">
          <Card.Header>
            <Card.Title><h2>Organization identity</h2></Card.Title>
            <Card.Description>Update the tenant’s display name.</Card.Description>
          </Card.Header>
          <Card.Content>
            <Field.Group>
              <Field.Field>
                <Field.Label for="admin-organization-name">Display name</Field.Label>
                <Input
                  id="admin-organization-name"
                  name="display_name"
                  required
                  maxlength={120}
                  bind:value={displayName}
                />
              </Field.Field>
            </Field.Group>
          </Card.Content>
          <Card.Footer>
            <Button type="submit" disabled={pendingAction !== undefined}>
              {#if pendingAction === 'rename'}
                <Spinner data-icon="inline-start" aria-hidden="true" />
                Saving…
              {:else}
                <SaveIcon data-icon="inline-start" aria-hidden="true" />
                Save name
              {/if}
            </Button>
          </Card.Footer>
        </Card.Root>
      </form>

      <Card.Root class="h-full" aria-labelledby="lifecycle-heading">
        <Card.Header>
          <Card.Title><h2 id="lifecycle-heading">Lifecycle</h2></Card.Title>
          <Card.Description>
            Suspension blocks tenant access immediately while preserving global sessions,
            memberships, and other organizations.
          </Card.Description>
        </Card.Header>
        <Card.Footer>
          <AlertDialog.Root bind:open={organizationDialogOpen}>
            <AlertDialog.Trigger>
              {#snippet child({ props })}
                <Button
                  {...props}
                  variant={organizationIsActive ? 'destructive' : 'default'}
                  disabled={pendingAction !== undefined}
                >
                  {#if organizationIsActive}
                    <CirclePauseIcon data-icon="inline-start" aria-hidden="true" />
                    Suspend organization
                  {:else}
                    <CirclePlayIcon data-icon="inline-start" aria-hidden="true" />
                    Reactivate organization
                  {/if}
                </Button>
              {/snippet}
            </AlertDialog.Trigger>
            <AlertDialog.Content>
              <AlertDialog.Header>
                <AlertDialog.Title>
                  {organizationIsActive
                    ? 'Suspend this organization?'
                    : 'Reactivate this organization?'}
                </AlertDialog.Title>
                <AlertDialog.Description>
                  {#if organizationIsActive}
                    Tenant access will stop immediately. Memberships, global sessions, and access to
                    other organizations remain intact.
                  {:else}
                    Members will regain access on their next authorized request. Existing global
                    sessions are unchanged.
                  {/if}
                </AlertDialog.Description>
              </AlertDialog.Header>
              <AlertDialog.Footer>
                <AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
                <AlertDialog.Action
                  variant={organizationIsActive ? 'destructive' : 'default'}
                  onclick={transitionOrganization}
                >
                  {organizationIsActive ? 'Suspend organization' : 'Reactivate organization'}
                </AlertDialog.Action>
              </AlertDialog.Footer>
            </AlertDialog.Content>
          </AlertDialog.Root>
        </Card.Footer>
      </Card.Root>

      <form onsubmit={addExistingMember}>
        <Card.Root class="h-full">
          <Card.Header>
            <Card.Title><h2>Add existing account</h2></Card.Title>
            <Card.Description>
              Exact current verified email only. No candidates or partial matches are returned.
            </Card.Description>
          </Card.Header>
          <Card.Content>
            <Field.Group>
              <Field.Field>
                <Field.Label for="admin-member-email">Exact verified email</Field.Label>
                <Input
                  id="admin-member-email"
                  name="email"
                  type="email"
                  required
                  maxlength={320}
                  autocomplete="off"
                  spellcheck="false"
                  bind:value={memberEmail}
                  oninput={() => (addMemberKey = undefined)}
                />
              </Field.Field>
              <Field.Field>
                <Field.Label for="admin-member-role">Organization role</Field.Label>
                <NativeSelect.Root
                  id="admin-member-role"
                  name="role"
                  class="w-full"
                  bind:value={memberRole}
                  onchange={() => (addMemberKey = undefined)}
                >
                  <NativeSelect.Option value="member">Member</NativeSelect.Option>
                  <NativeSelect.Option value="owner">Owner</NativeSelect.Option>
                </NativeSelect.Root>
              </Field.Field>
            </Field.Group>
          </Card.Content>
          <Card.Footer>
            <Button type="submit" disabled={pendingAction !== undefined}>
              {#if pendingAction === 'add-member'}
                <Spinner data-icon="inline-start" aria-hidden="true" />
                Adding…
              {:else}
                <PlusIcon data-icon="inline-start" aria-hidden="true" />
                Add account
              {/if}
            </Button>
          </Card.Footer>
        </Card.Root>
      </form>
    </div>

    <Card.Root aria-labelledby="admin-members-heading">
      <Card.Header>
        <Card.Action><Badge variant="outline">{members.length} loaded</Badge></Card.Action>
        <Card.Title><h2 id="admin-members-heading">Members</h2></Card.Title>
        <Card.Description>
          Membership and user lifecycle changes use the stated reason and durable audit context.
        </Card.Description>
      </Card.Header>
      <Card.Content>
        {#if members.length === 0}
          <Empty.Root>
            <Empty.Header>
              <Empty.Media variant="icon"><UsersIcon aria-hidden="true" /></Empty.Media>
              <Empty.Title><h3>No members found</h3></Empty.Title>
            </Empty.Header>
          </Empty.Root>
        {:else}
          <Table.Root>
            <Table.Caption class="sr-only">Audited organization members</Table.Caption>
            <Table.Header>
              <Table.Row>
                <Table.Head>Member</Table.Head>
                <Table.Head>Role</Table.Head>
                <Table.Head>Status</Table.Head>
                <Table.Head class="text-right">Actions</Table.Head>
              </Table.Row>
            </Table.Header>
            <Table.Body>
              {#each members as member (member.id)}
                <Table.Row>
                  <Table.Cell>
                    <div class="grid gap-0.5">
                      <span class="font-medium"
                        >{member.display_name ?? `@${member.github_login}`}</span
                      >
                      <span class="text-muted-foreground text-xs">@{member.github_login}</span>
                    </div>
                  </Table.Cell>
                  <Table.Cell>
                    <Badge variant={member.role === 'owner' ? 'default' : 'secondary'}>
                      {member.role === 'owner' ? 'Owner' : 'Member'}
                    </Badge>
                  </Table.Cell>
                  <Table.Cell>
                    <Badge variant={member.suspended_user ? 'destructive' : 'outline'}>
                      {member.suspended_user ? 'User suspended' : 'Active'}
                    </Badge>
                  </Table.Cell>
                  <Table.Cell>
                    <div class="flex justify-end">
                      <DropdownMenu.Root>
                        <DropdownMenu.Trigger>
                          {#snippet child({ props })}
                            <Button
                              {...props}
                              variant="outline"
                              size="icon-sm"
                              disabled={pendingAction !== undefined}
                              aria-label={`Administrative actions for @${member.github_login}`}
                            >
                              <MoreHorizontalIcon aria-hidden="true" />
                            </Button>
                          {/snippet}
                        </DropdownMenu.Trigger>
                        <DropdownMenu.Content align="end">
                          <DropdownMenu.Group>
                            <DropdownMenu.GroupHeading>Membership</DropdownMenu.GroupHeading>
                            <DropdownMenu.Item
                              onclick={() =>
                                member.role === 'owner'
                                  ? requestMemberConfirmation(member, 'demote')
                                  : changeRole(member)}
                            >
                              {member.role === 'owner' ? 'Make Member' : 'Make Owner'}
                            </DropdownMenu.Item>
                            <DropdownMenu.Item
                              onclick={() =>
                                requestMemberConfirmation(
                                  member,
                                  member.suspended_user ? 'reactivate' : 'suspend',
                                )}
                            >
                              {member.suspended_user ? 'Reactivate user' : 'Suspend user'}
                            </DropdownMenu.Item>
                            <DropdownMenu.Item
                              variant="destructive"
                              onclick={() => requestMemberConfirmation(member, 'remove')}
                            >
                              Remove membership
                            </DropdownMenu.Item>
                          </DropdownMenu.Group>
                        </DropdownMenu.Content>
                      </DropdownMenu.Root>
                    </div>
                  </Table.Cell>
                </Table.Row>
              {/each}
            </Table.Body>
          </Table.Root>
        {/if}
      </Card.Content>
      {#if nextMemberCursor}
        <Card.Footer>
          <Button
            variant="outline"
            type="button"
            disabled={pendingAction !== undefined}
            onclick={loadMoreMembers}
          >
            {#if pendingAction === 'more-members'}
              <Spinner data-icon="inline-start" aria-hidden="true" />
              Loading…
            {:else}
              Load more members
            {/if}
          </Button>
        </Card.Footer>
      {/if}
    </Card.Root>

    <AlertDialog.Root bind:open={memberDialogOpen}>
      <AlertDialog.Content>
        <AlertDialog.Header>
          <AlertDialog.Title>
            {#if selectedMemberAction === 'demote'}
              Change this Owner to Member?
            {:else if selectedMemberAction === 'remove'}
              Remove this membership?
            {:else if selectedMemberAction === 'suspend'}
              Suspend this user?
            {:else}
              Reactivate this user?
            {/if}
          </AlertDialog.Title>
          <AlertDialog.Description>
            {#if selectedMemberAction === 'demote'}
              @{selectedMember?.github_login} will lose Owner permissions. Linex still enforces the final-Owner
              invariant.
            {:else if selectedMemberAction === 'remove'}
              @{selectedMember?.github_login} will immediately lose access to this organization. Linex
              still enforces the final-Owner invariant.
            {:else if selectedMemberAction === 'suspend'}
              All sessions for @{selectedMember?.github_login} will be revoked atomically with the suspension
              and audit event.
            {:else}
              @{selectedMember?.github_login} may sign in again, but no previously revoked session will
              be restored.
            {/if}
          </AlertDialog.Description>
        </AlertDialog.Header>
        <AlertDialog.Footer>
          <AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
          <AlertDialog.Action
            variant={selectedMemberAction === 'reactivate' ? 'default' : 'destructive'}
            onclick={confirmMemberAction}
          >
            {#if selectedMemberAction === 'demote'}
              Make Member
            {:else if selectedMemberAction === 'remove'}
              Remove membership
            {:else if selectedMemberAction === 'suspend'}
              Suspend user
            {:else}
              Reactivate user
            {/if}
          </AlertDialog.Action>
        </AlertDialog.Footer>
      </AlertDialog.Content>
    </AlertDialog.Root>
  {/if}
</section>
