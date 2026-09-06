<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import {
    listenForCommittedLogout,
    logoutCurrentSession,
    publishCommittedLogout,
  } from '$lib/api/browser-session';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type { CurrentUserResponse } from '$lib/api/generated/types.gen';

  let user = $state<CurrentUserResponse | undefined>();
  let failure = $state<SafeApiFailure | undefined>();
  let logoutFailure = $state<SafeApiFailure | undefined>();
  let logoutState = $state<'idle' | 'pending' | 'already_inactive'>('idle');

  async function loadIdentity() {
    const result = await loadCurrentUser().catch(() => undefined);
    if (!result) {
      failure = safeApiFailure(undefined);
      return;
    }
    if (result.data) {
      user = result.data;
      if (result.data.organization_access === 'available') {
        await goto(resolve('/organizations'), { replaceState: true });
      }
      return;
    }
    if (result.response?.status === 401) {
      await goto(resolve('/login'), { replaceState: true });
      return;
    }
    failure = safeApiFailure(result.error);
  }

  async function signOut() {
    logoutState = 'pending';
    logoutFailure = undefined;
    const result = await logoutCurrentSession();
    if (result.kind === 'committed') {
      publishCommittedLogout();
      await goto(resolve('/login'), { replaceState: true });
      return;
    }
    if (result.kind === 'already_inactive') {
      logoutState = 'already_inactive';
      return;
    }
    logoutFailure = result.failure;
    logoutState = 'idle';
  }

  onMount(() => {
    void loadIdentity();
    return listenForCommittedLogout(() => {
      void goto(resolve('/login'), { replaceState: true });
    });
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
      organization. Ask an organization Owner to add your existing Linex account using your exact
      verified email.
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

    {#if user.platform_administrator}
      <a class="admin-action" href={resolve('/admin/organizations')}
        >Open platform organization administration</a
      >
    {/if}

    <button
      class="secondary-action"
      type="button"
      disabled={logoutState === 'pending'}
      aria-busy={logoutState === 'pending'}
      onclick={signOut}
    >
      {logoutState === 'pending' ? 'Signing out…' : 'Sign out'}
    </button>
    <div aria-live="polite" aria-atomic="true">
      {#if logoutState === 'already_inactive'}
        <p class="logout-status">
          This session is already signed out. <a href={resolve('/login')}>Return to sign in</a>.
        </p>
      {:else if logoutFailure}
        <p class="status-card" role="alert">
          {logoutFailure.message}
          {#if logoutFailure.requestId}
            <span class="request-id">Request ID: {logoutFailure.requestId}</span>
          {/if}
        </p>
      {:else if logoutState === 'pending'}
        <p class="logout-status">Waiting for Linex to commit sign-out…</p>
      {/if}
    </div>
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

  .secondary-action {
    min-height: 2.75rem;
    margin-top: 1.5rem;
    padding: 0.65rem 1rem;
    border: 1px solid #8d9891;
    border-radius: 0.65rem;
    color: #17221d;
    background: #fff;
    cursor: pointer;
    font-weight: 700;
  }

  .admin-action {
    display: inline-block;
    margin-top: 1.5rem;
    color: #0a694a;
    font-weight: 750;
  }

  .secondary-action:hover:not(:disabled) {
    border-color: #17221d;
    background: #f1f4f1;
  }

  .secondary-action:disabled {
    cursor: wait;
    opacity: 0.65;
  }

  .logout-status {
    margin: 1rem 0 0;
    color: #526058;
    line-height: 1.5;
  }

  .logout-status a {
    color: #0a694a;
    font-weight: 700;
  }

  @media (max-width: 30rem) {
    dl div {
      grid-template-columns: 1fr;
      gap: 0.25rem;
    }
  }
</style>
