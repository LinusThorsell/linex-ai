<script lang="ts">
  import { beforeNavigate } from '$app/navigation';
  import { type SafeApiFailure } from '$lib/api/client';
  import type {
    EnvironmentStageDto,
    OrganizationSecretResponse,
    ProjectSecretGrantResponse,
    SecretGrantScope,
  } from '$lib/api/generated/types.gen';
  import type { ProjectAccess } from '$lib/api/projects';
  import { approveProjectSecret, loadSecrets, revokeProjectSecret } from '$lib/api/secrets';
  import ApiFeedback from './ApiFeedback.svelte';
  import { Button } from './ui/button';
  import { Input } from './ui/input';
  import * as NativeSelect from './ui/native-select';
  import * as Field from './ui/field';

  let {
    organizationId,
    projectId,
    access,
    revision,
    grants,
    stages,
    disabled,
    captureCurrent,
    onchanged,
  }: {
    organizationId: string;
    projectId: string;
    access: ProjectAccess;
    revision: number;
    grants: ProjectSecretGrantResponse[];
    stages: { key: EnvironmentStageDto; label: string }[];
    disabled: boolean;
    captureCurrent: () => () => boolean;
    onchanged: (revoked: boolean) => Promise<void>;
  } = $props();

  let pending = $state(false);
  let open = $state(false);
  let registry = $state.raw<OrganizationSecretResponse[]>([]);
  let cursor = $state<string>();
  let secretId = $state('');
  let confirming = $state<string>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  const chosen = $derived(registry.find((secret) => secret.id === secretId));

  beforeNavigate(() => {
    registry = [];
    cursor = undefined;
    secretId = '';
    confirming = undefined;
    failure = undefined;
    success = undefined;
    pending = false;
    open = false;
  });

  async function fetchRegistry(after?: string) {
    if (pending || disabled) return;
    const current = captureCurrent();
    const scope = { organizationId, access };
    pending = true;
    const result = await loadSecrets(scope, after);
    if (!current()) return;
    if (result.ok) {
      registry = after
        ? [
            ...registry,
            ...result.value.items.filter((item) => !registry.some((row) => row.id === item.id)),
          ]
        : result.value.items;
      cursor = result.value.next_cursor ?? undefined;
      open = true;
      failure = undefined;
    } else {
      failure = result.failure;
    }
    pending = false;
  }

  async function approve(event: SubmitEvent) {
    event.preventDefault();
    if (!chosen || disabled || pending) return;
    const current = captureCurrent();
    const scope = { organizationId, access };
    const fields = new FormData(event.currentTarget as HTMLFormElement);
    const grantScope: SecretGrantScope =
      chosen.kind === 'oci_registry'
        ? {
            kind: 'oci_registry',
            hostname: String(fields.get('hostname') ?? ''),
            namespace_prefix: String(fields.get('namespace') ?? ''),
          }
        : {
            kind: 'agent_environment',
            stages: stages
              .filter((stage) => fields.get(stage.key) === 'allow')
              .map((stage) => stage.key),
          };
    pending = true;
    failure = undefined;
    success = undefined;
    const result = await approveProjectSecret(
      scope,
      projectId,
      { secret_id: chosen.id, scope: grantScope },
      current,
    );
    if (!current()) return;
    if (result.ok) {
      open = false;
      secretId = '';
      success = 'Project grant approved.';
      await onchanged(false);
      if (!current()) return;
    } else failure = result.failure;
    pending = false;
  }

  async function revoke() {
    if (!confirming || disabled || pending) return;
    const current = captureCurrent();
    const scope = { organizationId, access };
    pending = true;
    failure = undefined;
    success = undefined;
    const result = await revokeProjectSecret(scope, projectId, confirming, revision, current);
    if (!current()) return;
    if (result.ok) {
      confirming = undefined;
      success = 'Project grant revoked.';
      await onchanged(true);
      if (!current()) return;
    } else failure = result.failure;
    pending = false;
  }

  function label(grant: ProjectSecretGrantResponse) {
    return `${grant.secret.display_name} (${grant.id})`;
  }
</script>

<section class="grid gap-3 rounded border p-4" aria-labelledby="approved-grants-heading">
  <h2 id="approved-grants-heading" class="text-xl font-medium">Project secret grants</h2>
  <ApiFeedback {failure} {success} />
  <Button
    type="button"
    variant="outline"
    class="w-fit"
    disabled={disabled || pending}
    onclick={() => fetchRegistry()}>Approve a project grant</Button
  >
  {#if open}
    <form class="grid max-w-xl gap-3" onsubmit={approve}>
      <Field.Group>
        <Field.Field
          ><Field.Label for="approve-secret">Organization secret</Field.Label>
          <NativeSelect.Root
            id="approve-secret"
            class="bg-background rounded border p-2"
            bind:value={secretId}
            required
          >
            <NativeSelect.Option value="">Choose a secret</NativeSelect.Option>
            {#each registry as available (available.id)}
              {#if !available.removed_at && available.current_version_id}
                <NativeSelect.Option value={available.id}
                  >{available.display_name} ({available.id})</NativeSelect.Option
                >
              {/if}
            {/each}
          </NativeSelect.Root></Field.Field
        >
        {#if cursor}<Button
            type="button"
            variant="outline"
            disabled={disabled || pending}
            onclick={() => fetchRegistry(cursor)}>Load more organization secrets</Button
          >{/if}
        {#if chosen?.kind === 'oci_registry'}
          <Field.Field
            ><Field.Label for="grant-hostname">Exact public registry hostname</Field.Label>
            <Input
              id="grant-hostname"
              name="hostname"
              class="bg-background rounded border p-2"
              required
              maxlength={253}
            /></Field.Field
          >
          <Field.Field
            ><Field.Label for="grant-namespace">Namespace prefix</Field.Label>
            <Input
              id="grant-namespace"
              name="namespace"
              class="bg-background rounded border p-2"
              required
              maxlength={255}
            /></Field.Field
          >
          <p>Use a read-only registry credential whenever possible.</p>
        {:else if chosen}
          <Field.Set aria-describedby="grant-stage-warning">
            <Field.Legend>Approved environment stages</Field.Legend>
            <p id="grant-stage-warning">
              Repository code and Codex can read and exfiltrate values granted to these stages.
            </p>
            {#each stages as stage (stage.key)}
              <Field.Field
                ><Field.Label for={`approve-stage-${stage.key}`}>{stage.label}</Field.Label>
                <NativeSelect.Root id={`approve-stage-${stage.key}`} name={stage.key} value="none">
                  <NativeSelect.Option value="none">Not approved</NativeSelect.Option>
                  <NativeSelect.Option value="allow">Approve stage</NativeSelect.Option>
                </NativeSelect.Root></Field.Field
              >
            {/each}
          </Field.Set>
        {/if}
        <div class="flex flex-wrap gap-3">
          <Button type="submit" variant="outline" disabled={disabled || pending || !chosen}
            >Approve grant</Button
          >
          <Button
            type="button"
            variant="outline"
            onclick={() => {
              open = false;
              secretId = '';
            }}>Cancel</Button
          >
        </div>
      </Field.Group>
    </form>
  {/if}
  <ul class="grid gap-2">
    {#each grants as grant (grant.id)}
      <li class="flex flex-wrap items-center gap-2">
        <span class="break-all">{label(grant)}</span>
        {#if grant.scope.kind === 'oci_registry'}
          <span>{grant.scope.hostname}/{grant.scope.namespace_prefix}</span>
        {:else}
          <span
            >{(grant.scope.stages ?? []).length
              ? (grant.scope.stages ?? [])
                  .map((key) => stages.find((stage) => stage.key === key)?.label ?? key)
                  .join(', ')
              : 'No environment stages approved'}</span
          >
        {/if}
        {#if confirming === grant.id}
          <span>Queued work using this grant will pause.</span>
          <Button type="button" variant="outline" disabled={disabled || pending} onclick={revoke}
            >Confirm revocation</Button
          >
          <Button
            type="button"
            variant="outline"
            onclick={() => {
              confirming = undefined;
            }}>Cancel</Button
          >
        {:else}
          <Button
            type="button"
            variant="outline"
            disabled={disabled || pending}
            aria-label={`Revoke grant ${label(grant)}`}
            onclick={() => {
              confirming = grant.id;
            }}>Revoke grant</Button
          >
        {/if}
      </li>
    {/each}
  </ul>
</section>
