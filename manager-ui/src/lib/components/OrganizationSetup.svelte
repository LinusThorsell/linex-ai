<script lang="ts">
  import { onDestroy } from 'svelte';
  import { afterNavigate, beforeNavigate } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import type {
    CurrentUserResponse,
    OrganizationResponse,
    GitConnectionResponse,
    PlaneConnectionResponse,
  } from '$lib/api/generated/types.gen';
  import { loadGitConnections } from '$lib/api/github-connections';
  import { loadPlaneConnections } from '$lib/api/plane-connections';
  import type { SafeApiFailure } from '$lib/api/client';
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
  let github = $state.raw<GitConnectionResponse[]>([]);
  let plane = $state.raw<PlaneConnectionResponse[]>([]);
  let failure = $state<SafeApiFailure>();
  let loading = $state(true);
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
  async function refresh() {
    generation += 1;
    github = [];
    plane = [];
    failure = undefined;
    loading = true;
    if (!owner) {
      loading = false;
      return;
    }
    const s = { organization: organization.id, generation, path: page.url.pathname };
    let cursor: string | undefined;
    do {
      const result = await loadGitConnections(s.organization, { administrative: false }, cursor);
      if (!current(s)) return;
      if (!result.ok) {
        failure = result.failure;
        loading = false;
        return;
      }
      github = [
        ...github,
        ...result.value.items.filter((item) => !github.some((old) => old.id === item.id)),
      ];
      cursor = result.value.next_cursor ?? undefined;
    } while (cursor);
    do {
      const result = await loadPlaneConnections(s.organization, cursor);
      if (!current(s)) return;
      if (!result.ok) {
        failure = result.failure;
        loading = false;
        return;
      }
      plane = [
        ...plane,
        ...result.value.items.filter((item) => !plane.some((old) => old.id === item.id)),
      ];
      cursor = result.value.next_cursor ?? undefined;
    } while (cursor);
    loading = false;
  }
  const activeGit = $derived(github.filter((item) => item.state === 'active'));
  const healthyPlane = $derived(
    plane.filter((item) => !item.removed_at && item.health === 'healthy'),
  );
  beforeNavigate(() => {
    generation += 1;
    github = [];
    plane = [];
  });
  afterNavigate(() => {
    void refresh();
  });
  onDestroy(() => {
    generation += 1;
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
            >{!owner
              ? 'Organization Owners manage installations.'
              : loading
                ? 'Checking saved connections…'
                : `${activeGit.length} active installation(s) observed. Repository, branch and permissions are verified per project.`}</Item.Description
          ></Item.Content
        ><Item.Actions
          >{#if owner}<Button
              href={resolve('/organizations/[organization_id]/connections/github', {
                organization_id: organization.id,
              })}
              variant="outline">Manage GitHub connections</Button
            >{/if}<Badge variant="outline"
            >{owner && !loading && activeGit.length ? 'Connected' : 'Action needed'}</Badge
          ></Item.Actions
        ></Item.Root
      >
      <Item.Root role="listitem" variant="outline"
        ><Item.Content
          ><Item.Title>4. Add Plane Cloud connections</Item.Title><Item.Description
            >{!owner
              ? 'Organization Owners manage API keys. Project Operators never receive those keys.'
              : loading
                ? 'Checking saved connections…'
                : `${healthyPlane.length} healthy connection(s) observed. Select a project and verify its labels, states and webhook separately.`}</Item.Description
          ></Item.Content
        ><Item.Actions
          >{#if owner}<Button
              href={resolve('/organizations/[organization_id]/connections/plane', {
                organization_id: organization.id,
              })}
              variant="outline">Manage Plane connections</Button
            >{/if}<Badge variant="outline"
            >{owner && !loading && healthyPlane.length ? 'Connected' : 'Action needed'}</Badge
          ></Item.Actions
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
    >{#if owner}<Button onclick={refresh} disabled={loading} variant="outline"
        >Refresh organization setup</Button
      >{/if}</Card.Footer
  >
</Card.Root>
