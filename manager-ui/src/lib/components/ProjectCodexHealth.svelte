<script lang="ts">
  import { afterNavigate } from '$app/navigation';
  import { page } from '$app/state';
  import { onDestroy } from 'svelte';
  import { loadProjectCodex } from '$lib/api/codex-credentials';
  import type { CodexHealthResponse } from '$lib/api/generated/types.gen';
  import CodexCredentialMetadata from '$lib/components/CodexCredentialMetadata.svelte';
  import * as Card from '$lib/components/ui/card';

  let { organizationId, projectId }: { organizationId: string; projectId: string } = $props();
  let generation = 0;
  let metadata = $state.raw<CodexHealthResponse | null>();
  let unavailable = $state(false);

  afterNavigate(() => {
    generation += 1;
    metadata = undefined;
    unavailable = false;
    void load(organizationId, projectId, generation);
  });
  onDestroy(() => {
    generation += 1;
  });

  async function load(org: string, project: string, requested: number) {
    const result = await loadProjectCodex(org, project);
    if (
      org !== page.params.organization_id ||
      project !== page.params.project_id ||
      requested !== generation
    )
      return;
    if (result.ok) metadata = result.value;
    else unavailable = true;
  }
</script>

<Card.Root>
  <Card.Header><Card.Title><h2>Codex credential health</h2></Card.Title></Card.Header>
  <Card.Content aria-live="polite">
    {#if unavailable}
      <p class="text-muted-foreground text-sm">Codex credential health is unavailable.</p>
    {:else if metadata !== undefined}
      <CodexCredentialMetadata credential={metadata} />
    {:else}
      <p class="text-muted-foreground text-sm">Loading Codex credential health…</p>
    {/if}
  </Card.Content>
</Card.Root>
