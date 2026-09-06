<script lang="ts">
  import CircleAlertIcon from '@lucide/svelte/icons/circle-alert';
  import CircleCheckIcon from '@lucide/svelte/icons/circle-check';
  import RefreshCwIcon from '@lucide/svelte/icons/refresh-cw';
  import type { SafeApiFailure } from '$lib/api/client';
  import * as Alert from '$lib/components/ui/alert';
  import { Button } from '$lib/components/ui/button';

  let {
    failure,
    success,
    onRefresh,
  }: {
    failure?: SafeApiFailure;
    success?: string;
    onRefresh?: () => void | Promise<void>;
  } = $props();
</script>

<div class="grid gap-3" aria-live="polite" aria-atomic="true">
  {#if failure}
    <Alert.Root variant="destructive">
      <CircleAlertIcon aria-hidden="true" />
      <Alert.Title>Request could not be completed</Alert.Title>
      <Alert.Description>
        <p>{failure.message}</p>
        {#if failure.requestId}
          <p class="mt-1 font-mono text-xs break-all">Request ID: {failure.requestId}</p>
        {/if}
      </Alert.Description>
      {#if failure.code === 'revision_conflict' && onRefresh}
        <Alert.Action>
          <Button variant="outline" size="sm" onclick={onRefresh}>
            <RefreshCwIcon data-icon="inline-start" aria-hidden="true" />
            Refresh
          </Button>
        </Alert.Action>
      {/if}
    </Alert.Root>
  {:else if success}
    <Alert.Root>
      <CircleCheckIcon aria-hidden="true" />
      <Alert.Title>Change saved</Alert.Title>
      <Alert.Description>{success}</Alert.Description>
    </Alert.Root>
  {/if}
</div>
