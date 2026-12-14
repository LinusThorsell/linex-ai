<script lang="ts">
  import FolderKanbanIcon from '@lucide/svelte/icons/folder-kanban';
  import MoreHorizontalIcon from '@lucide/svelte/icons/more-horizontal';
  import PlusIcon from '@lucide/svelte/icons/plus';
  import SaveIcon from '@lucide/svelte/icons/save';
  import UsersIcon from '@lucide/svelte/icons/users';
  import { afterNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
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
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import { getBreadcrumbLabelState } from '$lib/components/breadcrumb-context';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import OrganizationSetup from '$lib/components/OrganizationSetup.svelte';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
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

  const breadcrumbLabels = getBreadcrumbLabelState();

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
  let memberDialogOpen = $state(false);
  let selectedMember = $state<MembershipResponse>();
  let selectedMemberAction = $state<'demote' | 'remove'>();

  type TenantScope = { generation: number; organizationId: string };

  const isOwner = $derived(currentAccess?.role === 'owner');
  const isSuspended = $derived(currentAccess?.state === 'suspended');

  function mergeById<T extends { id: string }>(current: T[], incoming: T[]): T[] {
    const merged = [...current];
    for (const item of incoming) {
      const index = merged.findIndex((candidate) => candidate.id === item.id);
      if (index === -1) merged.push(item);
      else merged[index] = item;
    }
    return merged;
  }

  function tenantScope(organizationId: string): TenantScope {
    return { generation: loadGeneration, organizationId };
  }

  function tenantScopeIsCurrent(scope: TenantScope): boolean {
    return (
      scope.generation === loadGeneration && page.params.organization_id === scope.organizationId
    );
  }

  function resetTenantState() {
    currentAccess = undefined;
    organization = undefined;
    members = [];
    nextMemberCursor = undefined;
    failure = undefined;
    success = undefined;
    displayName = '';
    memberEmail = '';
    memberRole = 'member';
    addMemberKey = undefined;
    pendingAction = undefined;
    memberDialogOpen = false;
    selectedMember = undefined;
    selectedMemberAction = undefined;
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
    if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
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
      if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
      failure = organizationPage.failure;
      loading = false;
      return;
    }
    let loadedOrganizations = organizationPage.value.items;
    let selectedOrganization = loadedOrganizations.find((item) => item.id === organizationId);
    let nextOrganizationCursor = organizationPage.value.next_cursor ?? undefined;
    while (!selectedOrganization && nextOrganizationCursor) {
      const nextPage = await loadCurrentOrganizations(nextOrganizationCursor);
      if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
      if (!nextPage.ok) {
        if (await handleUnauthorized(nextPage.status)) return;
        if (generation !== loadGeneration || page.params.organization_id !== organizationId) return;
        failure = nextPage.failure;
        loading = false;
        return;
      }
      loadedOrganizations = mergeById(loadedOrganizations, nextPage.value.items);
      selectedOrganization = loadedOrganizations.find((item) => item.id === organizationId);
      nextOrganizationCursor = nextPage.value.next_cursor ?? undefined;
    }
    organizations = loadedOrganizations;
    currentAccess = selectedOrganization;
    if (!currentAccess) {
      failure = { code: 'not_found', message: 'The requested resource is unavailable.' };
      loading = false;
      return;
    }
    breadcrumbLabels.set(page.url.pathname, currentAccess.display_name);
    if (currentAccess.state === 'suspended') {
      loading = false;
      return;
    }

    const [organizationResult, memberResult] = await Promise.all([
      loadOrganization(organizationId),
      loadMembers(organizationId),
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
    const scope = tenantScope(organization.id);
    const revision = organization.revision;
    const requestedDisplayName = displayName;
    pendingAction = 'rename';
    failure = undefined;
    success = undefined;
    const result = await renameOwnedOrganization(organization.id, revision, requestedDisplayName);
    if (!tenantScopeIsCurrent(scope)) return;
    if (result.ok) {
      organization = result.value;
      displayName = result.value.display_name;
      organizations = organizations.map((item) =>
        item.id === result.value.id ? { ...item, ...result.value } : item,
      );
      currentAccess = organizations.find((item) => item.id === result.value.id);
      breadcrumbLabels.set(page.url.pathname, result.value.display_name);
      success = 'Organization name updated.';
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!tenantScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function addExistingMember(event: SubmitEvent) {
    event.preventDefault();
    if (!organization || !isOwner) return;
    const scope = tenantScope(organization.id);
    const collectionWasIncomplete = nextMemberCursor !== undefined;
    pendingAction = 'add-member';
    failure = undefined;
    success = undefined;
    addMemberKey ??= newIdempotencyKey();
    const result = await addOwnedMember(
      organization.id,
      { email: memberEmail, role: memberRole },
      addMemberKey,
    );
    if (!tenantScopeIsCurrent(scope)) return;
    if (result.ok) {
      memberEmail = '';
      memberRole = 'member';
      addMemberKey = undefined;
      success = `Added @${result.value.github_login}.`;
      if (collectionWasIncomplete) {
        const refreshed = await loadMembers(scope.organizationId);
        if (!tenantScopeIsCurrent(scope)) return;
        if (refreshed.ok) {
          members = refreshed.value.items;
          nextMemberCursor = refreshed.value.next_cursor ?? undefined;
        } else {
          if (await handleUnauthorized(refreshed.status)) return;
          if (!tenantScopeIsCurrent(scope)) return;
          failure = refreshed.failure;
        }
      } else {
        members = mergeById(members, [result.value]);
      }
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!tenantScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function changeRole(member: MembershipResponse) {
    if (!organization || !isOwner) return;
    const scope = tenantScope(organization.id);
    pendingAction = `role-${member.id}`;
    failure = undefined;
    success = undefined;
    const nextRole: OrganizationRoleDto = member.role === 'owner' ? 'member' : 'owner';
    const result = await changeOwnedMember(organization.id, member.id, member.revision, nextRole);
    if (!tenantScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = members.map((item) => (item.id === result.value.id ? result.value : item));
      if (member.id === currentAccess?.membership_id) {
        currentAccess = { ...currentAccess, role: result.value.role };
      }
      success = `@${result.value.github_login} is now ${result.value.role === 'owner' ? 'an Owner' : 'a Member'}.`;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!tenantScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  async function removeMembership(member: MembershipResponse) {
    if (!organization || !isOwner) return;
    const scope = tenantScope(organization.id);
    pendingAction = `remove-${member.id}`;
    failure = undefined;
    success = undefined;
    const result = await removeOwnedMember(organization.id, member.id, member.revision);
    if (!tenantScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = members.filter((item) => item.id !== member.id);
      success = `Removed @${member.github_login}.`;
      if (member.id === currentAccess?.membership_id) {
        await goto(resolve('/organizations'), { replaceState: true, invalidateAll: true });
        return;
      }
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!tenantScopeIsCurrent(scope)) return;
      failure = result.failure;
    }
    pendingAction = undefined;
  }

  function requestMemberConfirmation(member: MembershipResponse, action: 'demote' | 'remove') {
    selectedMember = member;
    selectedMemberAction = action;
    memberDialogOpen = true;
  }

  async function confirmMemberAction() {
    if (!selectedMember || !selectedMemberAction) return;
    if (!organization) return;
    const scope = tenantScope(organization.id);
    const member = selectedMember;
    const action = selectedMemberAction;
    memberDialogOpen = false;
    if (action === 'demote') {
      await changeRole(member);
    } else {
      await removeMembership(member);
    }
    if (!tenantScopeIsCurrent(scope)) return;
    selectedMember = undefined;
    selectedMemberAction = undefined;
  }

  async function loadMoreMembers() {
    if (!organization || !nextMemberCursor) return;
    const scope = tenantScope(organization.id);
    const cursor = nextMemberCursor;
    pendingAction = 'more-members';
    const result = await loadMembers(scope.organizationId, cursor);
    if (!tenantScopeIsCurrent(scope)) return;
    if (result.ok) {
      members = mergeById(members, result.value.items);
      nextMemberCursor = result.value.next_cursor ?? undefined;
    } else {
      if (await handleUnauthorized(result.status)) return;
      if (!tenantScopeIsCurrent(scope)) return;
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

<section class="grid w-full gap-6" aria-labelledby="organization-heading">
  {#if user?.platform_administrator}
    <AdminContextBanner
      description="Tenant access is being re-authorized server-side."
      returnHref={resolve('/admin/organizations')}
      returnLabel="Platform administration"
    />
  {/if}

  <div class="flex justify-end">
    {#if organizations.length > 0}
      <OrganizationSwitcher {organizations} currentId={currentAccess?.id} />
    {/if}
  </div>

  {#if loading}
    <LoadingCard label="Loading organization" />
  {:else if isSuspended && currentAccess}
    <Card.Root>
      <Card.Header>
        <Card.Action><Badge variant="destructive">Suspended</Badge></Card.Action>
        <Card.Title>
          <h1 id="organization-heading" class="text-3xl tracking-tight">
            {currentAccess.display_name} is unavailable.
          </h1>
        </Card.Title>
        <Card.Description class="max-w-3xl text-base leading-7">
          Your membership is preserved, but tenant reads and changes are blocked until a Platform
          Administrator reactivates this organization. Your Linex sign-in and access to other active
          organizations are unchanged.
        </Card.Description>
      </Card.Header>
      {#if user?.platform_administrator}
        <Card.Footer>
          <Button
            href={resolve('/admin/organizations/[organization_id]', {
              organization_id: currentAccess.id,
            })}
          >
            Manage suspension
          </Button>
        </Card.Footer>
      {/if}
    </Card.Root>
  {:else if organization}
    <header class="grid gap-2">
      <Badge variant="secondary" class="w-fit">
        {isOwner ? 'Organization Owner' : 'Organization Member'}
      </Badge>
      <h1 id="organization-heading" class="text-3xl font-semibold tracking-tight sm:text-4xl">
        {organization.display_name}
      </h1>
      <p class="text-muted-foreground">
        Membership and organization access are enforced on every request.
      </p>
    </header>

    <ApiFeedback {failure} {success} onRefresh={refreshCurrent} />

    <nav aria-label="Project navigation" class="flex flex-wrap gap-3">
      <Button
        href={resolve('/organizations/[organization_id]/projects', {
          organization_id: organization.id,
        })}
        variant="outline">Projects</Button
      >
    </nav>
    {#if user}<OrganizationSetup {organization} {user} owner={isOwner} />{/if}
    {#if isOwner}
      <nav aria-label="Organization integrations" class="flex flex-wrap gap-3">
        <Button
          href={resolve('/organizations/[organization_id]/credentials/codex', {
            organization_id: organization.id,
          })}
          variant="outline">Codex credentials</Button
        >
        <Button
          href={resolve('/organizations/[organization_id]/connections/github', {
            organization_id: organization.id,
          })}
          variant="outline">GitHub connections</Button
        >
        <Button
          href={resolve('/organizations/[organization_id]/connections/plane', {
            organization_id: organization.id,
          })}
          variant="outline">Plane connections</Button
        >
      </nav>
      <div class="grid gap-4 lg:grid-cols-2">
        <form onsubmit={rename}>
          <Card.Root class="h-full">
            <Card.Header>
              <Card.Title><h2>Organization name</h2></Card.Title>
              <Card.Description>Update the name shown throughout this workspace.</Card.Description>
            </Card.Header>
            <Card.Content>
              <Field.Group>
                <Field.Field>
                  <Field.Label for="organization-name">Display name</Field.Label>
                  <Input
                    id="organization-name"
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

        <form onsubmit={addExistingMember}>
          <Card.Root class="h-full">
            <Card.Header>
              <Card.Title><h2>Add existing account</h2></Card.Title>
              <Card.Description>
                Enter one complete current verified email. Linex never returns candidates.
              </Card.Description>
            </Card.Header>
            <Card.Content>
              <Field.Group>
                <Field.Field>
                  <Field.Label for="member-email">Exact verified email</Field.Label>
                  <Input
                    id="member-email"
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
                  <Field.Label for="member-role">Organization role</Field.Label>
                  <NativeSelect.Root
                    id="member-role"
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
    {/if}

    <Card.Root aria-labelledby="members-heading">
      <Card.Header>
        <Card.Action><Badge variant="outline">{members.length} loaded</Badge></Card.Action>
        <Card.Title><h2 id="members-heading">Members</h2></Card.Title>
        <Card.Description>
          Membership details exclude verified-email snapshots and directory search.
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
            <Table.Caption class="sr-only">Organization members</Table.Caption>
            <Table.Header>
              <Table.Row>
                <Table.Head>Member</Table.Head>
                <Table.Head>Role</Table.Head>
                <Table.Head>Status</Table.Head>
                {#if isOwner}<Table.Head class="text-right">Actions</Table.Head>{/if}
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
                  {#if isOwner}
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
                                aria-label={`Actions for @${member.github_login}`}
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
                  {/if}
                </Table.Row>
              {/each}
            </Table.Body>
          </Table.Root>
        {/if}
      </Card.Content>
      {#if nextMemberCursor}
        <Card.Footer>
          <Button
            type="button"
            variant="outline"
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
            {selectedMemberAction === 'demote'
              ? 'Change this Owner to Member?'
              : 'Remove this membership?'}
          </AlertDialog.Title>
          <AlertDialog.Description>
            {#if selectedMemberAction === 'demote'}
              @{selectedMember?.github_login} will lose Owner permissions. Linex will reject the change
              if this is the final Owner.
            {:else}
              @{selectedMember?.github_login} will immediately lose access to this organization. Linex
              will reject the removal if this is the final Owner.
            {/if}
          </AlertDialog.Description>
        </AlertDialog.Header>
        <AlertDialog.Footer>
          <AlertDialog.Cancel>Cancel</AlertDialog.Cancel>
          <AlertDialog.Action variant="destructive" onclick={confirmMemberAction}>
            {selectedMemberAction === 'demote' ? 'Make Member' : 'Remove membership'}
          </AlertDialog.Action>
        </AlertDialog.Footer>
      </AlertDialog.Content>
    </AlertDialog.Root>

    <Card.Root aria-labelledby="projects-heading">
      <Card.Header>
        <FolderKanbanIcon class="text-muted-foreground size-8" aria-hidden="true" />
        <Card.Title><h2 id="projects-heading">No project access yet</h2></Card.Title>
        <Card.Description>
          Project roles and project setup arrive in the next authorization package.
        </Card.Description>
      </Card.Header>
    </Card.Root>
  {:else if failure}
    <Card.Root>
      <Card.Header>
        <Card.Title>
          <h1 id="organization-heading">This organization is unavailable.</h1>
        </Card.Title>
      </Card.Header>
      <Card.Content><ApiFeedback {failure} /></Card.Content>
    </Card.Root>
  {/if}
</section>
