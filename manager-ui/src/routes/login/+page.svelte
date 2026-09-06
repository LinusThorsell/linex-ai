<script lang="ts">
  import LockKeyholeIcon from '@lucide/svelte/icons/lock-keyhole';
  import LogInIcon from '@lucide/svelte/icons/log-in';
  import { onMount } from 'svelte';
  import { beginGitHubAuthorization, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Spinner } from '$lib/components/ui/spinner';

  let interactive = $state(false);
  let pending = $state(false);
  let failure = $state<SafeApiFailure>();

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

<section class="mx-auto w-full max-w-lg" aria-labelledby="login-heading">
  <Card.Root>
    <Card.Header>
      <Card.Action>
        <Badge variant="secondary">
          <LockKeyholeIcon data-icon="inline-start" aria-hidden="true" />
          Secure access
        </Badge>
      </Card.Action>
      <Card.Title>
        <h1 id="login-heading" class="text-3xl tracking-tight">Move work forward.</h1>
      </Card.Title>
      <Card.Description class="max-w-prose text-base leading-7">
        Sign in with your GitHub identity. Linex asks only for your public profile and verified
        email addresses—never repository access.
      </Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      <Button
        type="button"
        size="lg"
        class="w-full"
        disabled={!interactive || pending}
        aria-busy={pending}
        aria-describedby="login-privacy"
        onclick={signIn}
      >
        {#if pending}
          <Spinner data-icon="inline-start" aria-hidden="true" />
          Connecting to GitHub…
        {:else}
          <LogInIcon data-icon="inline-start" aria-hidden="true" />
          Continue with GitHub
        {/if}
      </Button>
      <p id="login-privacy" class="text-muted-foreground text-center text-xs">
        Requested scopes: <code>read:user</code> and <code>user:email</code>.
      </p>
      <ApiFeedback {failure} />
    </Card.Content>
  </Card.Root>
</section>
