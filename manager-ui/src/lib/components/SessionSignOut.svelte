<script lang="ts">
  import LogOutIcon from '@lucide/svelte/icons/log-out';
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import {
    listenForCommittedLogout,
    logoutCurrentSession,
    publishCommittedLogout,
  } from '$lib/api/browser-session';
  import type { SafeApiFailure } from '$lib/api/client';
  import * as Alert from '$lib/components/ui/alert';
  import { Button } from '$lib/components/ui/button';
  import { Spinner } from '$lib/components/ui/spinner';

  let pending = $state(false);
  let failure = $state<SafeApiFailure>();

  async function signOut() {
    pending = true;
    failure = undefined;
    const result = await logoutCurrentSession();
    if (result.kind === 'committed') publishCommittedLogout();
    if (result.kind === 'committed' || result.kind === 'already_inactive') {
      await goto(resolve('/login'), { replaceState: true });
      return;
    }
    failure = result.failure;
    pending = false;
  }

  onMount(() =>
    listenForCommittedLogout(() => {
      void goto(resolve('/login'), { replaceState: true });
    }),
  );
</script>

<div class="flex flex-col items-end gap-2">
  {#if failure}
    <Alert.Root variant="destructive" class="max-w-sm py-2">
      <Alert.Title>Sign-out failed</Alert.Title>
      <Alert.Description>
        {failure.message}
        {#if failure.requestId}
          <span class="block font-mono text-xs break-all">Request ID: {failure.requestId}</span>
        {/if}
      </Alert.Description>
    </Alert.Root>
  {/if}
  <Button variant="outline" size="sm" disabled={pending} aria-busy={pending} onclick={signOut}>
    {#if pending}
      <Spinner data-icon="inline-start" aria-hidden="true" />
      Signing out…
    {:else}
      <LogOutIcon data-icon="inline-start" aria-hidden="true" />
      Sign out
    {/if}
  </Button>
</div>
