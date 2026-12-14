<script lang="ts">
  import { afterNavigate } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { onDestroy } from 'svelte';
  import {
    beginCodexDevice,
    changeCodex,
    loadCodex,
    loadCodexAttempt,
  } from '$lib/api/codex-credentials';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import type {
    CodexCredentialResponse,
    CodexDeviceAttemptResponse,
    CurrentOrganizationResponse,
  } from '$lib/api/generated/types.gen';
  import { loadCurrentOrganizations } from '$lib/api/organizations';
  import AdminContextBanner from '$lib/components/AdminContextBanner.svelte';
  import ApiFeedback from '$lib/components/ApiFeedback.svelte';
  import CodexCredentialMetadata from '$lib/components/CodexCredentialMetadata.svelte';
  import LoadingCard from '$lib/components/LoadingCard.svelte';
  import OrganizationSwitcher from '$lib/components/OrganizationSwitcher.svelte';
  import * as AlertDialog from '$lib/components/ui/alert-dialog';
  import { Button } from '$lib/components/ui/button';
  import * as Card from '$lib/components/ui/card';
  import * as Field from '$lib/components/ui/field';
  import { Input } from '$lib/components/ui/input';
  import { Spinner } from '$lib/components/ui/spinner';
  import { Textarea } from '$lib/components/ui/textarea';

  let { administrative = false }: { administrative?: boolean } = $props();
  const organizationId = $derived(page.params.organization_id ?? '');
  let generation = 0;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let directories = $state.raw<CurrentOrganizationResponse[]>([]);
  let authorized = $state(false);
  let name = $state('');
  let reason = $state('');
  let submittedReason = $state('');
  let credential = $state.raw<CodexCredentialResponse>();
  let attempt = $state.raw<CodexDeviceAttemptResponse>();
  let loading = $state(true);
  let pending = $state<'connect' | 'device' | 'test' | 'remove'>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let removeOpen = $state(false);
  let key = $state('');
  const attemptActive = $derived(
    attempt?.state === 'starting' || attempt?.state === 'awaiting_user',
  );
  const deviceUrl = 'https://auth.openai.com/codex/device';

  type Scope = ReturnType<typeof capture>;
  function capture() {
    return {
      organizationId,
      pathname: page.url.pathname,
      generation,
      reason: administrative ? submittedReason : undefined,
    };
  }
  function current(scope: Scope) {
    return (
      scope.organizationId === organizationId &&
      scope.generation === generation &&
      scope.pathname === page.url.pathname &&
      scope.reason === (administrative ? submittedReason : undefined)
    );
  }

  afterNavigate(() => {
    generation += 1;
    clearTimeout(timer);
    directories = [];
    authorized = false;
    name = '';
    reason = '';
    submittedReason = '';
    credential = undefined;
    attempt = undefined;
    loading = true;
    pending = undefined;
    failure = undefined;
    success = undefined;
    removeOpen = false;
    key = '';
    void loadAccess(capture());
  });

  onDestroy(() => {
    generation += 1;
    clearTimeout(timer);
  });

  async function loadAccess(scope: Scope) {
    if (administrative) {
      const session = await loadCurrentUser().catch(() => undefined);
      if (!current(scope)) return;
      authorized = session?.data?.platform_administrator === true;
      if (!authorized) failure = safeApiFailure(session?.error);
      loading = false;
      return;
    }
    const result = await loadCurrentOrganizations();
    if (!current(scope)) return;
    if (!result.ok) {
      failure = result.failure;
      loading = false;
      return;
    }
    directories = result.value.items;
    const membership = directories.find((item) => item.id === scope.organizationId);
    name = membership?.display_name ?? '';
    authorized = membership?.role === 'owner' && membership.state === 'active';
    if (authorized) await reload(scope);
    else loading = false;
  }

  async function reload(scope: Scope) {
    clearTimeout(timer);
    const [status, login] = await Promise.all([loadCodex(scope), loadCodexAttempt(scope)]);
    if (!current(scope)) return;
    loading = false;
    credential = status.ok ? status.value : undefined;
    attempt = login.ok ? (login.value ?? undefined) : undefined;
    failure = !status.ok ? status.failure : !login.ok ? login.failure : undefined;
    if (attemptActive && attempt) schedulePoll(scope, attempt.id);
  }

  async function enterAdministration(event: SubmitEvent) {
    event.preventDefault();
    if (!authorized || !reason.trim() || loading) return;
    submittedReason = reason.trim();
    loading = true;
    await reload(capture());
  }

  function schedulePoll(scope: Scope, id: string) {
    clearTimeout(timer);
    timer = setTimeout(() => void poll(scope, id), 2000);
  }

  async function poll(scope: Scope, id: string) {
    if (!current(scope) || attempt?.id !== id) return;
    const response = await loadCodexAttempt(scope, id);
    if (!current(scope) || attempt?.id !== id) return;
    if (!response.ok) {
      failure = response.failure;
      attempt = { ...attempt, verification_url: null, user_code: null };
      if (response.status === 401 || response.status === 403 || response.status === 404) {
        attempt = undefined;
        credential = undefined;
      } else {
        schedulePoll(scope, id);
      }
      return;
    }
    attempt = response.value ?? undefined;
    if (attemptActive) schedulePoll(scope, id);
    if (attempt?.state === 'connected') {
      const status = await loadCodex(scope);
      if (!current(scope) || attempt?.id !== id) return;
      if (status.ok) {
        credential = status.value;
        success = 'The ChatGPT subscription is active.';
      } else failure = status.failure;
    }
  }

  async function startDevice() {
    if (!credential?.device_login_available || pending || attemptActive) return;
    const scope = capture();
    pending = 'device';
    failure = undefined;
    success = undefined;
    const response = await beginCodexDevice(scope, credential.revision, () => current(scope));
    if (!current(scope)) return;
    pending = undefined;
    if (response.ok) {
      attempt = response.value;
      schedulePoll(scope, attempt.id);
    } else if (response.failure.code === 'invalid_transition') {
      await reload(scope);
    } else failure = response.failure;
  }

  async function mutate(type: 'connect' | 'test' | 'remove', input = '') {
    if (!credential || pending) return;
    const scope = capture();
    pending = type;
    failure = undefined;
    success = undefined;
    const response = await changeCodex(
      scope,
      credential.revision,
      () => current(scope),
      type === 'connect' ? { type, key: input } : { type },
    );
    if (!current(scope)) return;
    pending = undefined;
    removeOpen = false;
    if (response.ok) {
      credential = response.value;
      success =
        type === 'connect'
          ? 'The OpenAI API key is active.'
          : type === 'remove'
            ? 'The active Codex credential was removed.'
            : 'Credential check finished.';
    } else {
      failure =
        response.failure.code === 'credential_unhealthy'
          ? {
              ...response.failure,
              message: 'OpenAI rejected this key. Check that the key can list models.',
            }
          : response.failure;
    }
  }

  function submitKey(event: SubmitEvent) {
    event.preventDefault();
    const input = key;
    key = '';
    void mutate('connect', input);
  }
</script>

<svelte:head><title>Codex credentials — Linex AI</title></svelte:head>

<section class="grid max-w-4xl gap-5">
  {#if administrative}
    <AdminContextBanner
      description="Codex credential access for this organization is audited."
      returnHref={resolve('/admin/organizations/[organization_id]', {
        organization_id: organizationId,
      })}
      returnLabel="Back to organization"
    />
  {:else}
    <OrganizationSwitcher
      organizations={directories}
      currentId={organizationId}
      destination="codex"
    />
  {/if}

  <header class="grid gap-1">
    <h1 class="text-2xl font-semibold">Codex credentials</h1>
    <p class="text-muted-foreground text-sm">{name || 'Organization'} · {organizationId}</p>
  </header>

  <ApiFeedback {failure} {success} onRefresh={() => reload(capture())} />

  {#if loading}
    <LoadingCard label="Loading Codex credentials" />
  {:else if administrative && authorized && !credential}
    <form onsubmit={enterAdministration} class="grid max-w-xl gap-3">
      <Field.Group>
        <Field.Field>
          <Field.Label for="codex-admin-reason">Reason for access</Field.Label>
          <Textarea id="codex-admin-reason" bind:value={reason} required maxlength={500} />
        </Field.Field>
      </Field.Group>
      <Button type="submit" class="justify-self-start">Open audited credential management</Button>
    </form>
  {:else if credential && authorized}
    <Card.Root>
      <Card.Header><Card.Title><h2>Active credential</h2></Card.Title></Card.Header>
      <Card.Content><CodexCredentialMetadata credential={credential.credential} /></Card.Content>
      {#if credential.credential}
        <Card.Footer class="flex flex-wrap gap-2">
          <Button variant="outline" onclick={() => mutate('test')} disabled={pending !== undefined}>
            {#if pending === 'test'}<Spinner data-icon="inline-start" />{/if} Test credential
          </Button>
          <AlertDialog.Root bind:open={removeOpen}>
            <AlertDialog.Trigger disabled={pending !== undefined}
              >Remove credential</AlertDialog.Trigger
            >
            <AlertDialog.Content>
              <AlertDialog.Header>
                <AlertDialog.Title>Remove the active Codex credential?</AlertDialog.Title>
                <AlertDialog.Description>
                  This organization will need a new credential for future Codex work.
                </AlertDialog.Description>
              </AlertDialog.Header>
              <AlertDialog.Footer>
                <AlertDialog.Cancel>Keep credential</AlertDialog.Cancel>
                <Button
                  variant="destructive"
                  disabled={pending !== undefined}
                  onclick={() => mutate('remove')}
                >
                  Confirm removal
                </Button>
              </AlertDialog.Footer>
            </AlertDialog.Content>
          </AlertDialog.Root>
        </Card.Footer>
      {/if}
    </Card.Root>

    <p class="text-muted-foreground text-sm">
      During a Codex execution, repository code can read and exfiltrate the credential used by the
      agent.
    </p>

    <div class="grid gap-4 md:grid-cols-2">
      <Card.Root>
        <Card.Header>
          <Card.Title><h2>OpenAI API key</h2></Card.Title>
          <Card.Description
            >Linex tests the key before activating it. Submit it over HTTPS.</Card.Description
          >
        </Card.Header>
        <Card.Content>
          <form onsubmit={submitKey} class="grid gap-3" autocomplete="off">
            <Field.Group>
              <Field.Field>
                <Field.Label for="codex-api-key">API key</Field.Label>
                <Input
                  id="codex-api-key"
                  type="password"
                  bind:value={key}
                  autocomplete="off"
                  required
                  minlength={12}
                  maxlength={4096}
                  disabled={pending !== undefined}
                />
              </Field.Field>
            </Field.Group>
            <Button type="submit" class="justify-self-start" disabled={pending !== undefined}>
              {#if pending === 'connect'}<Spinner data-icon="inline-start" />{/if}
              {credential.credential ? 'Replace with API key' : 'Connect API key'}
            </Button>
          </form>
        </Card.Content>
      </Card.Root>

      <Card.Root>
        <Card.Header>
          <Card.Title><h2>ChatGPT subscription</h2></Card.Title>
          <Card.Description
            >Enable device code login in your ChatGPT security settings or ask your workspace
            administrator to enable it.</Card.Description
          >
        </Card.Header>
        <Card.Content class="grid gap-3">
          {#if !credential.device_login_available}
            <p class="text-sm">ChatGPT device login is unavailable on this deployment.</p>
          {/if}
          <div class="grid gap-2" role="status" aria-live="polite">
            {#if attempt?.state === 'starting'}
              <p>Requesting a device code…</p>
            {:else if attempt?.state === 'awaiting_user' && attempt.user_code && attempt.verification_url === deviceUrl}
              <p>Open the OpenAI device page and enter this one-time code.</p>
              <p class="font-mono text-lg font-semibold">{attempt.user_code}</p>
            {:else if attempt?.state === 'awaiting_user'}
              <p>Reconnecting to the sign-in attempt…</p>
            {:else if attempt?.state === 'restart_required'}
              <p>This sign-in expired or lost its connection. Start a new sign-in to continue.</p>
            {:else if attempt?.state === 'failed'}
              <p>
                {attempt.error_code === 'revision_conflict'
                  ? 'The active credential changed during sign-in. Start a new sign-in to try again.'
                  : 'ChatGPT sign-in could not be verified. Check device login settings and try again.'}
              </p>
            {/if}
          </div>
          {#if attempt?.state === 'awaiting_user' && attempt.verification_url === deviceUrl}
            <Button
              href={deviceUrl}
              target="_blank"
              rel="noopener noreferrer"
              variant="outline"
              class="justify-self-start"
            >
              Open OpenAI device page (new tab)
            </Button>
          {/if}
          <Button
            onclick={startDevice}
            class="justify-self-start"
            disabled={!credential.device_login_available || pending !== undefined || attemptActive}
          >
            {#if pending === 'device'}<Spinner data-icon="inline-start" />{/if}
            {attempt?.state === 'restart_required' || attempt?.state === 'failed'
              ? 'Restart ChatGPT sign-in'
              : 'Start ChatGPT sign-in'}
          </Button>
        </Card.Content>
      </Card.Root>
    </div>
  {:else if !failure}
    <p>Organization Owners manage Codex credentials.</p>
  {/if}
</section>
