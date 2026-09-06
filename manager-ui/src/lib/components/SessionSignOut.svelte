<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import {
    listenForCommittedLogout,
    logoutCurrentSession,
    publishCommittedLogout,
  } from '$lib/api/browser-session';
  import type { SafeApiFailure } from '$lib/api/client';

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

<div class="session-control">
  <button type="button" disabled={pending} aria-busy={pending} onclick={signOut}>
    {pending ? 'Signing out…' : 'Sign out'}
  </button>
  {#if failure}
    <span role="alert" title={failure.requestId ? `Request ID: ${failure.requestId}` : undefined}
      >{failure.message}</span
    >
  {/if}
</div>

<style>
  .session-control {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }

  button {
    min-height: 2.4rem;
    padding: 0.5rem 0.8rem;
    border: 1px solid #8d9891;
    border-radius: 0.55rem;
    color: #17221d;
    background: #fff;
    cursor: pointer;
    font: inherit;
    font-weight: 700;
  }

  button:disabled {
    cursor: wait;
    opacity: 0.65;
  }

  span {
    max-width: 22rem;
    color: #792e25;
    font-size: 0.78rem;
  }
</style>
