<script lang="ts">
  import { healthLabel } from '$lib/api/codex-credentials';
  import type { CodexHealthResponse } from '$lib/api/generated/types.gen';
  import { Badge } from '$lib/components/ui/badge';

  let { credential }: { credential?: CodexHealthResponse | null } = $props();
</script>

{#if credential}
  <dl class="flex flex-wrap gap-x-8 gap-y-3">
    <div>
      <dt class="text-muted-foreground text-sm">Type</dt>
      <dd>{credential.kind === 'api_key' ? 'OpenAI API key' : 'ChatGPT subscription'}</dd>
    </div>
    {#if credential.last_four}
      <div>
        <dt class="text-muted-foreground text-sm">Key ending</dt>
        <dd class="font-mono">{credential.last_four}</dd>
      </div>
    {/if}
    {#if credential.masked_identity}
      <div>
        <dt class="text-muted-foreground text-sm">Account</dt>
        <dd>{credential.masked_identity}</dd>
      </div>
    {/if}
    {#if credential.plan}
      <div>
        <dt class="text-muted-foreground text-sm">Plan</dt>
        <dd class="capitalize">{credential.plan.replaceAll('_', ' ')}</dd>
      </div>
    {/if}
    <div>
      <dt class="text-muted-foreground text-sm">Health</dt>
      <dd><Badge variant="outline">{healthLabel[credential.health] ?? 'Unknown'}</Badge></dd>
    </div>
    <div>
      <dt class="text-muted-foreground text-sm">Last checked</dt>
      <dd>
        <time datetime={credential.checked_at}
          >{new Date(credential.checked_at).toLocaleString()}</time
        >
      </dd>
    </div>
  </dl>
{:else}
  <p class="text-muted-foreground text-sm">No active Codex credential.</p>
{/if}
