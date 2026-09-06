<script lang="ts">
  import LogInIcon from '@lucide/svelte/icons/log-in';
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { onMount } from 'svelte';
  import { finishGitHubAuthorization, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import * as Alert from '$lib/components/ui/alert';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import { Spinner } from '$lib/components/ui/spinner';

  let failure = $state<SafeApiFailure>();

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

<section class="mx-auto w-full max-w-lg" aria-labelledby="completion-heading">
  <Card.Root>
    <Card.Header>
      <LogInIcon class="text-muted-foreground size-8" aria-hidden="true" />
      <Card.Title>
        <h1 id="completion-heading" class="text-2xl tracking-tight">Completing sign in</h1>
      </Card.Title>
      <Card.Description>Checking the one-time result from GitHub.</Card.Description>
    </Card.Header>
    <Card.Content class="grid gap-4">
      {#if failure}
        <ApiFeedback {failure} />
        <Button href={resolve('/login')} variant="outline">Start a new sign-in</Button>
      {:else}
        <Alert.Root role="status">
          <Spinner aria-hidden="true" />
          <Alert.Title>Securely finalizing your session</Alert.Title>
          <Alert.Description>Checking the one-time result from GitHub.</Alert.Description>
        </Alert.Root>
      {/if}
    </Card.Content>
  </Card.Root>
</section>
