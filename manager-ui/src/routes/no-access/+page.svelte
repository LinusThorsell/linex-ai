<script lang="ts">
  import Building2Icon from '@lucide/svelte/icons/building-2';
  import MailWarningIcon from '@lucide/svelte/icons/mail-warning';
  import ShieldCheckIcon from '@lucide/svelte/icons/shield-check';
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
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import * as Alert from '$lib/components/ui/alert';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Item from '$lib/components/ui/item';
  import { Spinner } from '$lib/components/ui/spinner';

  let user = $state<CurrentUserResponse>();
  let failure = $state<SafeApiFailure>();
  let logoutFailure = $state<SafeApiFailure>();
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

<section class="mx-auto w-full max-w-2xl" aria-labelledby="access-heading">
  {#if user}
    <Card.Root>
      <Card.Header>
        <Card.Action>
          <Badge variant="secondary">Signed in as @{user.github_login}</Badge>
        </Card.Action>
        <Building2Icon class="text-muted-foreground size-8" aria-hidden="true" />
        <Card.Title>
          <h1 id="access-heading" class="text-3xl tracking-tight">
            You’re in. Your workspace isn’t—yet.
          </h1>
        </Card.Title>
        <Card.Description class="max-w-prose text-base leading-7">
          Your GitHub identity is authenticated, but you do not currently have access to a Linex
          organization. Ask an organization Owner to add your existing Linex account using your
          exact verified email.
        </Card.Description>
      </Card.Header>
      <Card.Content class="grid gap-5">
        {#if user.verified_email_status === 'missing'}
          <Alert.Root>
            <MailWarningIcon aria-hidden="true" />
            <Alert.Title><h2>No verified GitHub email found</h2></Alert.Title>
            <Alert.Description>
              You can remain signed in, but membership admission cannot use this account until
              GitHub reports a verified email.
            </Alert.Description>
          </Alert.Root>
        {/if}

        <Item.Group>
          <Item.Root size="sm" role="listitem">
            <Item.Content>
              <Item.Title>Identity</Item.Title>
              <Item.Description>{user.display_name ?? `@${user.github_login}`}</Item.Description>
            </Item.Content>
          </Item.Root>
          <Item.Root size="sm" role="listitem">
            <Item.Content>
              <Item.Title>Organization access</Item.Title>
            </Item.Content>
            <Item.Actions><Badge variant="outline">None</Badge></Item.Actions>
          </Item.Root>
          <Item.Root size="sm" role="listitem">
            <Item.Content>
              <Item.Title>Invitation eligible</Item.Title>
            </Item.Content>
            <Item.Actions>
              <Badge variant={user.invitation_eligible ? 'secondary' : 'outline'}>
                {user.invitation_eligible ? 'Yes' : 'No'}
              </Badge>
            </Item.Actions>
          </Item.Root>
        </Item.Group>

        {#if user.platform_administrator}
          <Button href={resolve('/admin/organizations')} variant="outline" class="w-full sm:w-fit">
            <ShieldCheckIcon data-icon="inline-start" aria-hidden="true" />
            Open platform organization administration
          </Button>
        {/if}

        <ApiFeedback failure={logoutFailure} />
        {#if logoutState === 'already_inactive'}
          <Alert.Root>
            <Alert.Title>Session already signed out</Alert.Title>
            <Alert.Description>
              <Button href={resolve('/login')} variant="link" class="h-auto p-0">
                Return to sign in
              </Button>
            </Alert.Description>
          </Alert.Root>
        {:else if logoutState === 'pending'}
          <Alert.Root role="status">
            <Spinner aria-hidden="true" />
            <Alert.Title>Signing out</Alert.Title>
            <Alert.Description>Waiting for Linex to commit sign-out…</Alert.Description>
          </Alert.Root>
        {/if}
      </Card.Content>
      <Card.Footer>
        <Button
          variant="outline"
          type="button"
          disabled={logoutState === 'pending'}
          aria-busy={logoutState === 'pending'}
          onclick={signOut}
        >
          {#if logoutState === 'pending'}
            <Spinner data-icon="inline-start" aria-hidden="true" />
            Signing out…
          {:else}
            Sign out
          {/if}
        </Button>
      </Card.Footer>
    </Card.Root>
  {:else if failure}
    <Card.Root>
      <Card.Header>
        <Card.Title><h1 id="access-heading">We couldn’t load your access.</h1></Card.Title>
      </Card.Header>
      <Card.Content><ApiFeedback {failure} /></Card.Content>
    </Card.Root>
  {:else}
    <h1 id="access-heading" class="sr-only">Loading your access</h1>
    <LoadingCard label="Loading your access" />
  {/if}
</section>
