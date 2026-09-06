<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type { CurrentUserResponse } from '$lib/api/generated/types.gen';

  let user = $state<CurrentUserResponse | undefined>();
  let failure = $state<SafeApiFailure | undefined>();

  async function loadIdentity() {
    const result = await loadCurrentUser();
    if (result.data) {
      user = result.data;
      return;
    }
    if (result.response?.status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      return;
    }
    failure = safeApiFailure(result.error);
  }

  onMount(() => {
    void loadIdentity();
  });
</script>

<svelte:head>
  <title>No organization access · Linex</title>
</svelte:head>

<section class="panel" aria-labelledby="access-heading">
  {#if user}
    <p class="eyebrow">Signed in as @{user.github_login}</p>
    <h1 id="access-heading">You’re in. Your workspace isn’t—yet.</h1>
    <p class="lede">
      Your GitHub identity is authenticated, but you do not currently have access to a Linex
      organization. Ask an organization administrator for an invitation.
    </p>

    {#if user.verified_email_status === 'missing'}
      <aside class="email-warning" aria-labelledby="email-warning-heading">
        <h2 id="email-warning-heading">No verified GitHub email found</h2>
        <p>
          You can remain signed in, but organization invitations and future Plane identity matching
          cannot use this account until GitHub reports a verified email.
        </p>
      </aside>
    {/if}

    <dl>
      <div>
        <dt>Identity</dt>
        <dd>{user.display_name ?? `@${user.github_login}`}</dd>
      </div>
      <div>
        <dt>Organization access</dt>
        <dd>None</dd>
      </div>
      <div>
        <dt>Invitation eligible</dt>
        <dd>{user.invitation_eligible ? 'Yes' : 'No'}</dd>
      </div>
    </dl>
  {:else if failure}
    <p class="eyebrow">Linex identity</p>
    <h1 id="access-heading">We couldn’t load your access.</h1>
    <p class="status-card" role="alert">
      {failure.message}
      {#if failure.requestId}
        <span class="request-id">Request ID: {failure.requestId}</span>
      {/if}
    </p>
  {:else}
    <p class="eyebrow">Linex identity</p>
    <h1 id="access-heading">Loading your access.</h1>
    <p class="lede" aria-live="polite">Checking organization access…</p>
  {/if}
</section>

<style>
  .email-warning {
    margin-top: 1.75rem;
    padding: 1rem 1.1rem;
    border: 1px solid #d5a434;
    border-radius: 0.65rem;
    background: #fff8df;
  }

  .email-warning h2 {
    margin: 0;
    font-size: 1rem;
  }

  .email-warning p {
    margin: 0.45rem 0 0;
    color: #5f512d;
    line-height: 1.5;
  }

  dl {
    display: grid;
    gap: 0;
    margin: 2rem 0 0;
    border-top: 1px solid #dfe2dc;
  }

  dl div {
    display: grid;
    grid-template-columns: minmax(8rem, 1fr) 1fr;
    gap: 1rem;
    padding: 0.85rem 0;
    border-bottom: 1px solid #dfe2dc;
  }

  dt {
    color: #657169;
  }

  dd {
    margin: 0;
    font-weight: 700;
  }

  @media (max-width: 30rem) {
    dl div {
      grid-template-columns: 1fr;
      gap: 0.25rem;
    }
  }
</style>
