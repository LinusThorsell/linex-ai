<script lang="ts">
  import { onMount } from 'svelte';
  import { beginGitHubAuthorization, safeApiFailure, type SafeApiFailure } from '$lib/api/client';

  let interactive = $state(false);
  let pending = $state(false);
  let failure = $state<SafeApiFailure | undefined>();

  onMount(() => {
    interactive = true;
  });

  async function signIn() {
    pending = true;
    failure = undefined;
    const result = await beginGitHubAuthorization();
    if (result.data) {
      window.location.assign(result.data.authorization_url);
      return;
    }
    failure = safeApiFailure(result.error);
    pending = false;
  }
</script>

<svelte:head>
  <title>Sign in · Linex</title>
</svelte:head>

<section class="panel" aria-labelledby="login-heading">
  <p class="eyebrow">Secure workspace access</p>
  <h1 id="login-heading">Move work forward.</h1>
  <p class="lede">
    Sign in with your GitHub identity. Linex asks only for your public profile and verified email
    addresses—never repository access.
  </p>

  <button
    class="primary-action"
    type="button"
    disabled={!interactive || pending}
    aria-busy={pending}
    aria-describedby="login-privacy"
    onclick={signIn}
  >
    <span aria-hidden="true">GH</span>
    {pending ? 'Connecting to GitHub…' : 'Continue with GitHub'}
  </button>
  <p id="login-privacy" class="privacy-note">Requested scopes: read:user and user:email.</p>

  <div aria-live="polite" aria-atomic="true">
    {#if failure}
      <p class="status-card" role="alert">
        {failure.message}
        {#if failure.requestId}
          <span class="request-id">Request ID: {failure.requestId}</span>
        {/if}
      </p>
    {/if}
  </div>
</section>

<style>
  .privacy-note {
    margin: 0.85rem 0 0;
    color: #68736d;
    font-size: 0.84rem;
  }
</style>
