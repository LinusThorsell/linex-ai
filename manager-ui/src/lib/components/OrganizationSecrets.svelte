<script lang="ts">
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { tick } from 'svelte';
  import type { SafeApiFailure } from '$lib/api/client';
  import type {
    CurrentOrganizationResponse,
    OrganizationSecretResponse,
    RegistryCredentialTestResponse,
    SecretValueInputWritable,
    SecretVersionResponse,
  } from '$lib/api/generated/types.gen';
  import { loadCurrentOrganizations, type UiApiResult } from '$lib/api/organizations';
  import {
    loadSecrets,
    loadSecretVersions,
    testRegistryCredential,
    writeSecret,
  } from '$lib/api/secrets';
  import ApiFeedback from './ApiFeedback.svelte';
  import { Button } from './ui/button';
  import { Input } from './ui/input';
  import { Textarea } from './ui/textarea';
  import * as NativeSelect from './ui/native-select';
  import * as Field from './ui/field';
  import AdminContextBanner from './AdminContextBanner.svelte';
  import OrganizationSwitcher from './OrganizationSwitcher.svelte';

  let { administrative = false }: { administrative?: boolean } = $props();
  const organizationId = $derived(page.params.organization_id ?? '');
  let generation = 0;
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let reason = $state('');
  let authorizedReason = $state('');
  let busy = $state(false);
  let authorized = $state(false);
  let rows = $state.raw<OrganizationSecretResponse[]>([]);
  let cursor = $state<string>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let editing = $state.raw<OrganizationSecretResponse>();
  let checking = $state.raw<OrganizationSecretResponse>();
  let checkHostname = $state<HTMLInputElement | null>(null);
  let checkTrigger: HTMLElement | undefined;
  let observation = $state.raw<RegistryCredentialTestResponse>();
  let creating = $state(false);
  let kind = $state('agent_environment');
  let viewing = $state.raw<OrganizationSecretResponse>();
  let versions = $state.raw<SecretVersionResponse[]>([]);
  let versionCursor = $state<string>();
  let confirmation = $state.raw<{ secret: OrganizationSecretResponse; version?: string }>();

  function capture() {
    return {
      generation,
      organizationId,
      pathname: page.url.pathname,
      access: administrative
        ? ({ administrative: true, reason: authorizedReason } as const)
        : ({ administrative: false } as const),
    };
  }
  type Scope = ReturnType<typeof capture>;
  function current(scope: Scope) {
    return (
      generation === scope.generation &&
      organizationId === scope.organizationId &&
      page.url.pathname === scope.pathname &&
      (!scope.access.administrative || scope.access.reason === authorizedReason)
    );
  }
  function rejected(result: UiApiResult<unknown>) {
    if (result.ok) return;
    if (result.status === 401) {
      void goto(resolve('/login'), { replaceState: true });
      return;
    }
    if (result.status === 403 || result.status === 404) {
      authorized = false;
      rows = [];
      cursor = undefined;
      versions = [];
      versionCursor = undefined;
      viewing = undefined;
      editing = undefined;
      checking = undefined;
      observation = undefined;
      creating = false;
      confirmation = undefined;
    }
    failure = result.failure;
  }
  async function load(scope: Scope, after?: string) {
    const result = await loadSecrets(scope, after);
    if (!current(scope)) return;
    if (!result.ok) {
      rejected(result);
      return;
    }
    authorized = true;
    rows = after
      ? [...rows, ...result.value.items.filter((item) => !rows.some((row) => row.id === item.id))]
      : result.value.items;
    cursor = result.value.next_cursor ?? undefined;
  }
  async function refresh(after?: string) {
    if (busy) return;
    const scope = capture();
    busy = true;
    failure = undefined;
    await load(scope, after);
    if (current(scope)) busy = false;
  }
  async function loadOrganizations(scope: Scope) {
    const response = await loadCurrentOrganizations();
    if (!current(scope)) return;
    if (response.ok) organizations = response.value.items;
  }
  function reset() {
    organizations = [];
    authorized = false;
    generation += 1;
    rows = [];
    cursor = undefined;
    versions = [];
    versionCursor = undefined;
    viewing = undefined;
    confirmation = undefined;
    failure = undefined;
    success = undefined;
    creating = false;
    editing = undefined;
    checking = undefined;
    observation = undefined;
    checkTrigger = undefined;
    kind = 'agent_environment';
    reason = '';
    authorizedReason = '';
    busy = false;
  }
  beforeNavigate(() => {
    generation += 1;
    creating = false;
    editing = undefined;
    checking = undefined;
    observation = undefined;
  });
  afterNavigate(() => {
    reset();
    if (!administrative) {
      void loadOrganizations(capture());
      void refresh();
    }
  });
  function authorize(event: SubmitEvent) {
    event.preventDefault();
    authorizedReason = reason.trim();
    if (authorizedReason) void refresh();
  }
  function openForm(secret?: OrganizationSecretResponse) {
    editing = secret;
    creating = secret === undefined;
    kind = secret?.kind ?? 'agent_environment';
    confirmation = undefined;
    checking = undefined;
    observation = undefined;
    failure = undefined;
    success = undefined;
  }
  async function openCheck(secret: OrganizationSecretResponse, trigger: HTMLElement) {
    const scope = capture();
    creating = false;
    editing = undefined;
    confirmation = undefined;
    checking = secret;
    observation = undefined;
    failure = undefined;
    success = undefined;
    checkTrigger = trigger;
    await tick();
    if (current(scope) && checking?.id === secret.id) checkHostname?.focus();
  }
  function closeCheck() {
    checking = undefined;
    observation = undefined;
    checkTrigger?.focus();
    checkTrigger = undefined;
  }
  async function checkCredential(event: SubmitEvent) {
    event.preventDefault();
    const secret = checking;
    const version = secret?.current_version_id;
    if (busy || !secret || !version) return;
    const scope = capture();
    const fields = new FormData(event.currentTarget as HTMLFormElement);
    busy = true;
    failure = undefined;
    observation = undefined;
    const result = await testRegistryCredential(
      scope,
      secret,
      version,
      {
        hostname: String(fields.get('hostname') ?? '').trim(),
        repository: String(fields.get('repository') ?? '').trim(),
      },
      () => current(scope),
    );
    if (!current(scope)) return;
    busy = false;
    if (result.ok) {
      observation = result.value;
    } else if (result.status === 401) {
      rejected(result);
    } else {
      failure = result.failure;
    }
  }
  async function save(event: SubmitEvent) {
    event.preventDefault();
    if (busy) return;
    const scope = capture();
    const form = event.currentTarget as HTMLFormElement;
    const fields = new FormData(form);
    const displayName = String(fields.get('display_name') ?? '');
    const value: SecretValueInputWritable =
      kind === 'oci_registry'
        ? {
            kind: 'oci_registry',
            username: String(fields.get('username') ?? ''),
            password: String(fields.get('password') ?? ''),
          }
        : { kind: 'agent_environment', value: String(fields.get('value') ?? '') };
    fields.delete('username');
    fields.delete('password');
    fields.delete('value');
    form.reset();
    const secret = editing;
    editing = undefined;
    creating = false;
    busy = true;
    failure = undefined;
    success = undefined;
    const result = await writeSecret(
      scope,
      secret ? { kind: 'replace', secret, value } : { kind: 'create', displayName, value },
      () => current(scope),
    );
    if (!current(scope)) return;
    if (result.ok) {
      success = secret ? 'A new value version was created.' : 'Secret saved.';
      await load(scope);
      if (!current(scope)) return;
      if (viewing?.id === result.value.id) {
        viewing = result.value;
        await loadVersions(scope, result.value);
        if (!current(scope)) return;
      }
    } else rejected(result);
    busy = false;
  }
  async function loadVersions(scope: Scope, secret: OrganizationSecretResponse, after?: string) {
    const result = await loadSecretVersions(scope, secret.id, after);
    if (!current(scope) || viewing?.id !== secret.id) return;
    if (!result.ok) {
      rejected(result);
      return;
    }
    versions = after
      ? [
          ...versions,
          ...result.value.items.filter(
            (item) => !versions.some((version) => version.id === item.id),
          ),
        ]
      : result.value.items;
    versionCursor = result.value.next_cursor ?? undefined;
  }
  async function showVersions(secret: OrganizationSecretResponse, after?: string) {
    if (busy) return;
    const scope = capture();
    busy = true;
    viewing = secret;
    if (!after) {
      versions = [];
      versionCursor = undefined;
    }
    await loadVersions(scope, secret, after);
    if (current(scope)) busy = false;
  }
  async function remove() {
    if (busy || !confirmation) return;
    const scope = capture();
    const { secret, version } = confirmation;
    confirmation = undefined;
    checking = undefined;
    observation = undefined;
    busy = true;
    success = undefined;
    failure = undefined;
    const result = await writeSecret(
      scope,
      version ? { kind: 'revoke', secret, version } : { kind: 'remove', secret },
      () => current(scope),
    );
    if (!current(scope)) return;
    if (result.ok) {
      success = version ? 'Value version revoked.' : 'Secret removed.';
      await load(scope);
      if (!current(scope)) return;
      if (viewing?.id === result.value.id) {
        viewing = result.value;
        await loadVersions(scope, result.value);
        if (!current(scope)) return;
      }
    } else rejected(result);
    busy = false;
  }
  function label(secret: OrganizationSecretResponse) {
    return `${secret.display_name} (${secret.id})`;
  }
  function healthMessage(health: string) {
    switch (health) {
      case 'healthy':
        return 'Authenticated repository read succeeded.';
      case 'denied':
        return 'The registry denied the credential.';
      case 'missing':
        return 'The registry could not find the repository.';
      case 'policy_denied':
        return 'The registry address or authentication flow is outside the permitted scope.';
      case 'unverified':
        return 'The response could not verify authenticated repository access.';
      case 'rate_limited':
        return 'The registry rate limit prevented the check.';
      case 'timeout':
        return 'The registry check timed out.';
      default:
        return 'The registry check could not complete.';
    }
  }
</script>

<svelte:head>
  <title>Organization secrets · Linex</title>
</svelte:head>

<section
  class="grid max-w-4xl gap-5"
  aria-labelledby="organization-secrets-heading"
  aria-busy={busy}
>
  {#if administrative}
    <AdminContextBanner description="Cross-tenant secret management is audited." />
  {/if}
  {#if !administrative && organizations.length > 1}
    <OrganizationSwitcher {organizations} currentId={organizationId} destination="secrets" />
  {/if}
  <h1 class="text-3xl font-semibold" id="organization-secrets-heading">Organization secrets</h1>
  <ApiFeedback {failure} {success} onRefresh={() => refresh()} />
  {#if administrative && !authorizedReason}
    <form class="grid max-w-xl gap-3" onsubmit={authorize}>
      <Field.Group>
        <Field.Field
          ><Field.Label for="secret-admin-reason">Reason for access</Field.Label>
          <Input
            id="secret-admin-reason"
            class="bg-background rounded border p-2"
            bind:value={reason}
            required
            maxlength={256}
          /></Field.Field
        >
        <Button variant="outline" class="w-fit" type="submit">Open secret registry</Button>
      </Field.Group>
    </form>
  {:else if authorized}
    <Button
      variant="outline"
      class="w-fit"
      type="button"
      disabled={busy}
      onclick={() => openForm()}
    >
      Add secret
    </Button>
    {#if creating || editing}
      <form class="grid max-w-xl gap-3 rounded border p-4" onsubmit={save}>
        <Field.Group>
          <h2 class="text-xl font-medium">
            {editing ? `Replace ${label(editing)}` : 'New secret'}
          </h2>
          {#if creating}
            <Field.Field
              ><Field.Label for="secret-display-name">Display name</Field.Label>
              <Input
                id="secret-display-name"
                name="display_name"
                class="bg-background rounded border p-2"
                maxlength={160}
                required
              /></Field.Field
            >
            <Field.Field
              ><Field.Label for="organization-secret-kind">Secret type</Field.Label>
              <NativeSelect.Root
                id="organization-secret-kind"
                class="bg-background rounded border p-2"
                bind:value={kind}
              >
                <NativeSelect.Option value="agent_environment"
                  >Environment value</NativeSelect.Option
                >
                <NativeSelect.Option value="oci_registry"
                  >OCI registry credential</NativeSelect.Option
                >
              </NativeSelect.Root></Field.Field
            >
          {/if}
          {#if kind === 'oci_registry'}
            <p>Use a read-only registry credential whenever possible.</p>
            <Field.Field
              ><Field.Label for="registry-secret-username">Registry username</Field.Label>
              <Input
                id="registry-secret-username"
                name="username"
                class="bg-background rounded border p-2"
                autocomplete="off"
                required
              /></Field.Field
            >
            <Field.Field
              ><Field.Label for="registry-secret-password">Registry password</Field.Label>
              <Input
                id="registry-secret-password"
                name="password"
                class="bg-background rounded border p-2"
                type="password"
                autocomplete="new-password"
                required
              /></Field.Field
            >
          {:else}
            <Field.Field
              ><Field.Label for="organization-secret-value">Environment value</Field.Label>
              <Textarea
                id="organization-secret-value"
                name="value"
                class="bg-background rounded border p-2"
                autocomplete="off"
                spellcheck={false}
              /></Field.Field
            >
          {/if}
          <div class="flex flex-wrap gap-3">
            <Button variant="outline" type="submit" disabled={busy}>Save value</Button>
            <Button
              variant="outline"
              type="button"
              onclick={() => {
                editing = undefined;
                creating = false;
              }}>Cancel</Button
            >
          </div>
        </Field.Group>
      </form>
    {/if}
    {#if checking}
      <form class="grid max-w-xl gap-3 rounded border p-4" onsubmit={checkCredential}>
        <Field.Group>
          <h2 class="text-xl font-medium break-all">Check {label(checking)}</h2>
          <p>Use a read-only registry credential.</p>
          {#if administrative}
            <p>Enter the exact hostname and repository the Owner approved for this version.</p>
          {:else}
            <p>Submit only a registry and repository you authorize to receive this credential.</p>
          {/if}
          <Field.Field>
            <Field.Label for="registry-check-hostname">Registry hostname</Field.Label>
            <Input
              id="registry-check-hostname"
              name="hostname"
              bind:ref={checkHostname}
              maxlength={253}
              spellcheck={false}
              required
            />
          </Field.Field>
          <Field.Field>
            <Field.Label for="registry-check-repository">Registry repository</Field.Label>
            <Input
              id="registry-check-repository"
              name="repository"
              maxlength={255}
              spellcheck={false}
              required
            />
          </Field.Field>
          <div class="flex flex-wrap gap-3">
            <Button variant="outline" type="submit" disabled={busy}>Run check</Button>
            <Button variant="outline" type="button" disabled={busy} onclick={closeCheck}
              >Close check</Button
            >
          </div>
          <p role="status" class="break-all">
            {#if observation}
              {healthMessage(observation.health)}
              {observation.hostname}/{observation.repository} ·
              <time datetime={observation.checked_at}>{observation.checked_at}</time>
            {/if}
          </p>
        </Field.Group>
      </form>
    {/if}
    {#if confirmation}
      <div class="grid gap-3 rounded border p-4">
        <p>
          {confirmation.version ? 'Revoke the selected version of' : 'Remove'}
          {label(confirmation.secret)}? Queued work using it will pause.
        </p>
        <div class="flex flex-wrap gap-3">
          <Button variant="outline" type="button" onclick={remove}
            >Confirm {confirmation.version ? 'revocation' : 'removal'}</Button
          >
          <Button
            variant="outline"
            type="button"
            onclick={() => {
              confirmation = undefined;
            }}>Cancel</Button
          >
        </div>
      </div>
    {/if}
    {#if !rows.length && !busy && !failure}<p>No secrets have been created.</p>{/if}
    <ul class="grid gap-3">
      {#each rows as secret (secret.id)}
        <li class="grid gap-2 rounded border p-4">
          <h2 class="font-medium break-all">{label(secret)}</h2>
          <p>
            {secret.kind === 'oci_registry' ? 'OCI registry credential' : 'Environment value'} · {secret.removed_at
              ? 'Removed'
              : secret.current_version_id
                ? 'Active'
                : 'No active version'}
          </p>
          <div class="flex flex-wrap gap-3">
            <Button
              type="button"
              variant="outline"
              aria-label={`Versions of ${label(secret)}`}
              onclick={() => showVersions(secret)}
              disabled={busy}>Versions</Button
            >
            {#if !secret.removed_at}
              {#if secret.kind === 'oci_registry' && secret.current_version_id}
                <Button
                  type="button"
                  variant="outline"
                  aria-label={`Check credential for ${label(secret)}`}
                  onclick={(event) => openCheck(secret, event.currentTarget)}
                  disabled={busy}>Check credential</Button
                >
              {/if}
              <Button
                type="button"
                variant="outline"
                aria-label={`Replace value of ${label(secret)}`}
                onclick={() => openForm(secret)}
                disabled={busy}>Replace value</Button
              >
              <Button
                type="button"
                variant="outline"
                aria-label={`Remove ${label(secret)}`}
                onclick={() => {
                  confirmation = { secret };
                }}
                disabled={busy}>Remove</Button
              >
            {/if}
          </div>
        </li>
      {/each}
    </ul>
    {#if cursor}<Button
        variant="outline"
        class="w-fit"
        type="button"
        disabled={busy}
        onclick={() => refresh(cursor)}>Load more secrets</Button
      >{/if}
    {#if viewing}
      <section class="grid gap-3 rounded border p-4" aria-labelledby="secret-versions-heading">
        <h2 id="secret-versions-heading" class="font-medium break-all">
          Versions of {label(viewing)}
        </h2>
        <ul class="grid gap-2">
          {#each versions as version (version.id)}
            <li class="flex flex-wrap items-center gap-3">
              Version {version.number} ·
              <time datetime={version.created_at}>{version.created_at}</time>
              {#if version.revoked_at}
                <span>Revoked</span>
              {:else if !viewing.removed_at}
                {@const secret = viewing}
                <Button
                  variant="outline"
                  type="button"
                  aria-label={`Revoke version ${version.number} of ${label(secret)}`}
                  disabled={busy}
                  onclick={() => {
                    confirmation = { secret, version: version.id };
                  }}
                >
                  Revoke version
                </Button>
              {/if}
            </li>
          {/each}
        </ul>
        {#if versionCursor}
          {@const secret = viewing}
          <Button
            variant="outline"
            class="w-fit"
            type="button"
            disabled={busy}
            onclick={() => showVersions(secret, versionCursor)}>Load more versions</Button
          >
        {/if}
      </section>
    {/if}
  {/if}
</section>
