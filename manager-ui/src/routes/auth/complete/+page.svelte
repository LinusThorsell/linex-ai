<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { finishGitHubAuthorization, safeApiFailure, type SafeApiFailure } from '$lib/api/client';

  let failure = $state<SafeApiFailure | undefined>();

  async function complete() {
    const result = await finishGitHubAuthorization();
    if (result.data?.status === 'authenticated' && result.data.next_path === '/no-access') {
      await goto(resolve('/no-access'), { replaceState: true });
      return;
    }
    failure = safeApiFailure(result.error);
  }

  onMount(() => {
    void complete();
  });
</script>

<svelte:head>
  <title>Completing sign in · Linex</title>
</svelte:head>

<section class="panel" aria-labelledby="completion-heading">
  <p class="eyebrow">GitHub identity</p>
  <h1 id="completion-heading">Completing sign in.</h1>
  <div aria-live="polite" aria-atomic="true">
    {#if failure}
      <p class="status-card" role="alert">
        {failure.message}
        {#if failure.requestId}
          <span class="request-id">Request ID: {failure.requestId}</span>
        {/if}
      </p>
      <a class="retry-link" href={resolve('/login')}>Start a new sign-in</a>
    {:else}
      <p class="lede">Checking the one-time result from GitHub…</p>
      <span class="spinner" aria-hidden="true"></span>
    {/if}
  </div>
</section>

<style>
  .spinner {
    display: block;
    width: 2.25rem;
    height: 2.25rem;
    margin-top: 1.5rem;
    border: 3px solid #c7d0ca;
    border-top-color: #0c7a55;
    border-radius: 999px;
    animation: rotate 800ms linear infinite;
  }

  .retry-link {
    display: inline-block;
    margin-top: 1rem;
    color: #0a694a;
    font-weight: 700;
  }

  @keyframes rotate {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation: none;
    }
  }
</style>
