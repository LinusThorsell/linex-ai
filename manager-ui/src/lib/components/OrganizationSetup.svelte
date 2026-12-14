<script lang="ts">
  import { untrack } from 'svelte';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import type { CurrentUserResponse, OrganizationResponse } from '$lib/api/generated/types.gen';
  import { loadGitConnections } from '$lib/api/github-connections';
  import { loadPlaneConnections } from '$lib/api/plane-connections';
  import { safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type { UiApiResult } from '$lib/api/organizations';
  import ApiFeedback from './ApiFeedback.svelte';
  import { Button } from './ui/button';
  import { Badge } from './ui/badge';
  import * as Card from './ui/card';
  import * as Item from './ui/item';
  let {
    organization,
    user,
    owner,
  }: { organization: OrganizationResponse; user: CurrentUserResponse; owner: boolean } = $props();
  type ConnectionCheck =
    | { status: 'checking' }
    | { status: 'checked'; count: number }
    | { status: 'unavailable'; failure: SafeApiFailure };
  let github = $state<ConnectionCheck>({ status: 'checking' });
  let plane = $state<ConnectionCheck>({ status: 'checking' });
  const failure = $derived(
    github.status === 'unavailable'
      ? github.failure
      : plane.status === 'unavailable'
        ? plane.failure
        : undefined,
  );
  let generation = 0;
  type Scope = { organization: string; generation: number; path: string };
  function current(s: Scope) {
    return (
      s.generation === generation &&
      s.organization === organization.id &&
      s.organization === page.params.organization_id &&
      s.path === page.url.pathname &&
      owner
    );
  }
  async function countConnections<T extends { id: string }>(
    scope: Scope,
    read: (cursor?: string) => Promise<UiApiResult<{ items: T[]; next_cursor?: string | null }>>,
    connected: (connection: T) => boolean,
    publish: (result: ConnectionCheck) => void,
  ) {
    const observed: Record<string, boolean> = Object.create(null);
    let cursor: string | undefined;
    do {
      const result = await read(cursor);
      if (!current(scope)) return;
      if (!result.ok) {
        publish({ status: 'unavailable', failure: result.failure });
        return;
      }
      if (!Array.isArray(result.value?.items)) {
        publish({ status: 'unavailable', failure: safeApiFailure(undefined) });
        return;
      }
      for (const item of result.value.items) observed[item.id] = connected(item);
      cursor = result.value.next_cursor ?? undefined;
    } while (cursor);
    publish({ status: 'checked', count: Object.values(observed).filter(Boolean).length });
  }

  function refresh() {
    refreshFor(organization.id, page.url.pathname);
  }

  function refreshFor(organizationId: string, path: string) {
    const scope = { organization: organizationId, generation: ++generation, path };
    github = { status: 'checking' };
    plane = { status: 'checking' };
    if (!current(scope)) return;
    void countConnections(
      scope,
      (cursor) => loadGitConnections(scope.organization, { administrative: false }, cursor),
      (connection) => connection.state === 'active',
      (result) => {
        github = result;
      },
    );
    void countConnections(
      scope,
      (cursor) => loadPlaneConnections(scope.organization, cursor),
      (connection) => !connection.removed_at && connection.health === 'healthy',
      (result) => {
        plane = result;
      },
    );
  }

  function connectionLabel(check: ConnectionCheck) {
    if (!owner) return 'Owner required';
    if (check.status === 'checking') return 'Checking';
    if (check.status === 'unavailable') return 'Unavailable';
    return check.count ? 'Connected' : 'Action needed';
  }

  $effect(() => {
    const organizationId = organization.id;
    const path = page.url.pathname;
    if (owner && page.params.organization_id === organizationId) {
      // Start network reads on Owner/route changes. Result state is never a dependency.
      untrack(() => refreshFor(organizationId, path));
    }
    return () => {
      generation += 1;
    };
  });
</script>

<Card.Root>
  <Card.Header
    ><Card.Action><Badge variant="outline">Incomplete · scheduling blocked</Badge></Card.Action
    ><Card.Title><h2>Organization setup</h2></Card.Title><Card.Description
      >Continue from saved connections and project settings. Unavailable steps keep scheduling
      disabled.</Card.Description
    ></Card.Header
  >
  <Card.Content class="grid gap-4">
    <ApiFeedback {failure} onRefresh={refresh} />
    <Item.Group>
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>1. Confirm organization and Owner</Item.Title><Item.Description
            >{organization.display_name} · {organization.id}<br />Signed in as {user.display_name ??
              user.github_login} · {user.id}. {owner
              ? 'Your current membership is Owner.'
              : 'Ask an Owner to complete organization connections; Operators configure their assigned projects.'}</Item.Description
          ></Item.Content
        ><Item.Actions
          ><Badge variant="secondary">{owner ? 'Confirmed' : 'Owner required'}</Badge></Item.Actions
        ></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>2. Connect a Codex credential</Item.Title><Item.Description
            >Choose exactly one active ChatGPT account or API key when credential verification
            becomes available. This capability is not implemented yet.</Item.Description
          ></Item.Content
        ><Item.Actions><Badge variant="outline">Unavailable</Badge></Item.Actions></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>3. Connect GitHub App installations</Item.Title><Item.Description
            aria-live="polite"
          >
            {#if !owner}Organization Owners manage installations.
            {:else if github.status === 'checking'}Checking saved GitHub connections…
            {:else if github.status === 'unavailable'}Linex could not load saved GitHub connections.
            {:else if github.count}
              {github.count} GitHub App {github.count === 1 ? 'installation' : 'installations'} connected.
              Choose a repository when you set up a project.
            {:else}Connect a GitHub App installation to choose a repository during project setup.
            {/if}
          </Item.Description></Item.Content
        ><Item.Actions
          >{#if owner}<Button
              href={resolve('/organizations/[organization_id]/connections/github', {
                organization_id: organization.id,
              })}
              variant="outline">Manage GitHub connections</Button
            >{/if}<Badge variant="outline">{connectionLabel(github)}</Badge></Item.Actions
        ></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>4. Add Plane Cloud connections</Item.Title><Item.Description
            aria-live="polite"
          >
            {#if !owner}Organization Owners manage API keys.
            {:else if plane.status === 'checking'}Checking saved Plane connections…
            {:else if plane.status === 'unavailable'}Linex could not load saved Plane connections.
            {:else if plane.count}
              {plane.count} healthy Plane {plane.count === 1 ? 'connection' : 'connections'}.
              Project setup verifies labels, states, and the webhook.
            {:else}Add or test a Plane connection before choosing a Plane project.
            {/if}
          </Item.Description></Item.Content
        ><Item.Actions
          >{#if owner}<Button
              href={resolve('/organizations/[organization_id]/connections/plane', {
                organization_id: organization.id,
              })}
              variant="outline">Manage Plane connections</Button
            >{/if}<Badge variant="outline">{connectionLabel(plane)}</Badge></Item.Actions
        ></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>5. Select a default machine</Item.Title><Item.Description
            >Authoritative Hetzner availability and organization defaults are unavailable. The
            intended initial choice is x86-64 near 4 vCPU; no unverified machine can satisfy
            readiness.</Item.Description
          ></Item.Content
        ><Item.Actions><Badge variant="outline">Unavailable</Badge></Item.Actions></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>6. Confirm artifact retention</Item.Title><Item.Description
            >The v1 default is 30 days, with project overrides from 1 to 90 days. Review and save
            the effective retention in each project’s existing settings editor.</Item.Description
          ></Item.Content
        ><Item.Actions><Badge variant="outline">Review in project</Badge></Item.Actions></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>7. Create and configure the first project</Item.Title><Item.Description
            >Owners create projects. Assigned Operators can continue their project’s mappings,
            settings and provider setup after refresh.</Item.Description
          ></Item.Content
        ><Item.Actions
          ><Button
            href={resolve('/organizations/[organization_id]/projects', {
              organization_id: organization.id,
            })}
            variant="outline">Continue to projects</Button
          ></Item.Actions
        ></Item.Root
      >
    </Item.Group>
  </Card.Content>
  <Card.Footer
    >{#if owner}<Button
        onclick={refresh}
        disabled={github.status === 'checking' || plane.status === 'checking'}
        variant="outline">Refresh organization setup</Button
      >{/if}</Card.Footer
  >
</Card.Root>
