<script lang="ts">
  import { onDestroy } from 'svelte';
  import { afterNavigate, beforeNavigate, goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import { loadCurrentUser, safeApiFailure, type SafeApiFailure } from '$lib/api/client';
  import {
    loadCurrentOrganizations,
    loadOrganization,
    loadAdminOrganization,
    newIdempotencyKey,
    type UiApiResult,
  } from '$lib/api/organizations';
  import { loadProject, type ProjectAccess } from '$lib/api/projects';
  import {
    loadProjectSetup,
    loadSetupOperation,
    startProjectSetup,
    replaceProjectWebhook,
  } from '$lib/api/project-setup';
  import type {
    CurrentUserResponse,
    CurrentOrganizationResponse,
    OrganizationResponse,
    ProjectConfigurationResponse,
    ProjectSetupResponse,
    ProjectSetupOperationResponse,
  } from '$lib/api/generated/types.gen';
  import ApiFeedback from './ApiFeedback.svelte';
  import LoadingCard from './LoadingCard.svelte';
  import OrganizationSwitcher from './OrganizationSwitcher.svelte';
  import AdminContextBanner from './AdminContextBanner.svelte';
  import { getBreadcrumbLabelState } from './breadcrumb-context';
  import { Button } from './ui/button';
  import { Input } from './ui/input';
  import { Badge } from './ui/badge';
  import { Spinner } from './ui/spinner';
  import * as Card from './ui/card';
  import * as Field from './ui/field';
  import * as Alert from './ui/alert';
  import * as Item from './ui/item';
  let { administrative = false }: { administrative?: boolean } = $props();
  const labels = getBreadcrumbLabelState();
  const organizationId = $derived(page.params.organization_id ?? '');
  const projectId = $derived(page.params.project_id ?? '');
  let user = $state.raw<CurrentUserResponse>();
  let organizations = $state.raw<CurrentOrganizationResponse[]>([]);
  let organization = $state.raw<OrganizationResponse>();
  let configuration = $state.raw<ProjectConfigurationResponse>();
  let setup = $state.raw<ProjectSetupResponse>();
  let operation = $state.raw<ProjectSetupOperationResponse>();
  let loading = $state(true);
  let pending = $state<string>();
  let failure = $state<SafeApiFailure>();
  let success = $state<string>();
  let secret = $state('');
  let reason = $state('');
  let authorizedReason = $state('');
  let startKey: string | undefined;
  let generation = 0;
  let pollTimer: ReturnType<typeof setTimeout> | undefined;
  const access: ProjectAccess = $derived(
    administrative ? { administrative: true, reason: authorizedReason } : { administrative: false },
  );
  const busy = $derived(loading || pending !== undefined);
  const running = $derived(operation?.state === 'pending' || operation?.state === 'running');
  type Scope = {
    org: string;
    project: string;
    generation: number;
    path: string;
    access: ProjectAccess;
  };
  function capture(): Scope {
    return { org: organizationId, project: projectId, generation, path: page.url.pathname, access };
  }
  function current(s: Scope) {
    return (
      s.generation === generation &&
      s.org === organizationId &&
      s.project === projectId &&
      s.path === page.url.pathname &&
      (!s.access.administrative || s.access.reason === authorizedReason)
    );
  }
  function stopPolling() {
    if (pollTimer) clearTimeout(pollTimer);
    pollTimer = undefined;
  }
  function reset() {
    stopPolling();
    setup = undefined;
    operation = undefined;
    configuration = undefined;
    secret = '';
    pending = undefined;
    failure = undefined;
    success = undefined;
    startKey = undefined;
  }
  function rejected<T>(r: UiApiResult<T>, s: Scope) {
    if (!current(s) || r.ok) return;
    if (r.status === 401) {
      void goto(resolve('/login'), { replaceState: true });
      return;
    }
    if (r.status === 403 || r.status === 404) reset();
    failure = r.failure;
  }
  function schedule(s: Scope) {
    stopPolling();
    if (current(s) && operation && (operation.state === 'pending' || operation.state === 'running'))
      pollTimer = setTimeout(() => {
        void poll(s);
      }, 1500);
  }
  async function poll(s: Scope) {
    if (!current(s) || !operation) return;
    const result = await loadSetupOperation(s.org, s.project, operation.id, s.access);
    if (!current(s)) return;
    if (!result.ok) {
      rejected(result, s);
      return;
    }
    operation = result.value;
    if (operation.state === 'pending' || operation.state === 'running') {
      schedule(s);
      return;
    }
    await loadContent(s);
    if (!current(s)) return;
    success =
      operation?.state === 'succeeded'
        ? 'Provider observation finished. Review every remaining blocker.'
        : undefined;
  }
  async function loadContent(s: Scope) {
    const config = await loadProject(s.org, s.project, s.access);
    if (!current(s)) return;
    if (!config.ok) {
      rejected(config, s);
      return;
    }
    const result = await loadProjectSetup(s.org, s.project, s.access);
    if (!current(s)) return;
    if (!result.ok) {
      rejected(result, s);
      return;
    }
    if (config.value.project.revision !== result.value.webhook.revision) {
      failure = safeApiFailure({ error: { code: 'revision_conflict' } });
      return;
    }
    configuration = config.value;
    setup = result.value;
    operation = result.value.latest_operation ?? undefined;
    labels.set(page.url.pathname, config.value.project.display_name);
    schedule(s);
  }
  async function initialize() {
    generation += 1;
    reset();
    user = undefined;
    organizations = [];
    organization = undefined;
    reason = '';
    authorizedReason = '';
    loading = true;
    const s = capture();
    const identity = await loadCurrentUser().catch(() => undefined);
    if (!current(s)) return;
    if (!identity?.data) {
      failure = safeApiFailure(identity?.error);
      loading = false;
      return;
    }
    user = identity.data;
    if (administrative) {
      loading = false;
      return;
    }
    let cursor: string | undefined;
    do {
      const result = await loadCurrentOrganizations(cursor);
      if (!current(s)) return;
      if (!result.ok) {
        rejected(result, s);
        loading = false;
        return;
      }
      organizations = [
        ...organizations,
        ...result.value.items.filter((item) => !organizations.some((old) => old.id === item.id)),
      ];
      cursor = result.value.next_cursor ?? undefined;
    } while (cursor && !organizations.some((item) => item.id === s.org));
    const org = await loadOrganization(s.org);
    if (!current(s)) return;
    if (!org.ok) {
      rejected(org, s);
      loading = false;
      return;
    }
    organization = org.value;
    await loadContent(s);
    if (!current(s)) return;
    loading = false;
  }
  async function authorizeAdmin(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !reason.trim() || !user?.platform_administrator) return;
    generation += 1;
    reset();
    authorizedReason = reason.trim();
    loading = true;
    const s = capture();
    const org = await loadAdminOrganization(s.org, authorizedReason);
    if (!current(s)) return;
    if (!org.ok) {
      rejected(org, s);
      loading = false;
      return;
    }
    organization = org.value;
    await loadContent(s);
    if (!current(s)) return;
    loading = false;
  }
  async function refresh() {
    if (busy) return;
    generation += 1;
    stopPolling();
    failure = undefined;
    success = undefined;
    loading = true;
    const s = capture();
    await loadContent(s);
    if (!current(s)) return;
    loading = false;
  }
  async function verify() {
    if (busy || !configuration || !setup) return;
    const s = capture();
    pending = 'verify';
    failure = undefined;
    success = undefined;
    startKey ??= newIdempotencyKey();
    const result = await startProjectSetup(
      s.org,
      s.project,
      s.access,
      configuration.project.revision,
      startKey,
      () => current(s),
    );
    if (!current(s)) return;
    if (result.ok) {
      operation = result.value;
      startKey = undefined;
      schedule(s);
    } else rejected(result, s);
    pending = undefined;
  }
  async function saveSecret(event: SubmitEvent) {
    event.preventDefault();
    if (busy || !setup || !secret) return;
    const s = capture();
    const submitted = secret;
    secret = '';
    pending = 'secret';
    failure = undefined;
    success = undefined;
    const result = await replaceProjectWebhook(
      s.org,
      s.project,
      s.access,
      setup.webhook.revision,
      submitted,
      () => current(s),
    );
    if (!current(s)) return;
    if (result.ok) {
      await loadContent(s);
      if (!current(s)) return;
      success = 'Webhook secret replaced. Send a new signed delivery to verify this version.';
    } else rejected(result, s);
    pending = undefined;
  }
  const projectHref = $derived(
    administrative
      ? resolve('/admin/organizations/[organization_id]/projects/[project_id]', {
          organization_id: organizationId,
          project_id: projectId,
        })
      : resolve('/organizations/[organization_id]/projects/[project_id]', {
          organization_id: organizationId,
          project_id: projectId,
        }),
  );
  const settingsHref = $derived(
    administrative
      ? resolve('/admin/organizations/[organization_id]/projects/[project_id]/settings', {
          organization_id: organizationId,
          project_id: projectId,
        })
      : resolve('/organizations/[organization_id]/projects/[project_id]/settings', {
          organization_id: organizationId,
          project_id: projectId,
        }),
  );
  beforeNavigate(() => {
    generation += 1;
    reset();
    loading = true;
  });
  afterNavigate(() => {
    void initialize();
  });
  onDestroy(() => {
    generation += 1;
    stopPolling();
    secret = '';
  });
</script>

<svelte:head><title>Project setup · Linex</title></svelte:head>
<section class="grid min-w-0 gap-6" aria-labelledby="setup-heading">
  {#if administrative}<AdminContextBanner
      description="Setup administration requires a reason. Every protected read and change is audited."
      returnHref={resolve('/admin/organizations')}
      returnLabel="Platform administration"
    />{:else if organizations.length}<OrganizationSwitcher
      {organizations}
      currentId={organizationId}
      destination="projects"
    />{/if}
  <header class="grid gap-2">
    <h1 id="setup-heading" class="text-3xl font-semibold">Project setup</h1>
    <p class="text-muted-foreground break-words">
      {configuration?.project.display_name ?? 'Project'} · {projectId}<br
      />{organization?.display_name ?? 'Organization'} · {organizationId}
    </p>
  </header>
  <nav aria-label="Setup navigation" class="flex flex-wrap gap-2">
    <Button href={projectHref} variant="outline">Project configuration</Button><Button
      href={settingsHref}
      variant="outline">Settings and history</Button
    ><Button onclick={refresh} disabled={busy} variant="outline">Refresh setup status</Button>
  </nav>
  <ApiFeedback {failure} {success} onRefresh={refresh} />
  {#if loading}<LoadingCard label="Loading project setup" />
  {:else if administrative && !organization && user?.platform_administrator}
    <form onsubmit={authorizeAdmin}>
      <Card.Root
        ><Card.Header
          ><Card.Title><h2>Enter project administration</h2></Card.Title><Card.Description
            >A separate, scoped administration path.</Card.Description
          ></Card.Header
        ><Card.Content
          ><Field.Group
            ><Field.Field
              ><Field.Label for="setup-admin-reason">Administrative reason</Field.Label><Input
                id="setup-admin-reason"
                bind:value={reason}
                required
                maxlength={500}
              /></Field.Field
            ></Field.Group
          ></Card.Content
        ><Card.Footer
          ><Button type="submit" disabled={!reason.trim()}>Enter administration</Button
          ></Card.Footer
        ></Card.Root
      >
    </form>
  {:else if configuration && setup}
    <Alert.Root
      ><Alert.Title>Scheduling remains blocked</Alert.Title><Alert.Description
        >Codex health, authoritative machine availability and secret verification still block
        scheduling.</Alert.Description
      ></Alert.Root
    >
    <Card.Root
      ><Card.Header
        ><Card.Action
          ><Badge variant={configuration.mappings ? 'secondary' : 'outline'}
            >{configuration.mappings ? 'Saved' : 'Action needed'}</Badge
          ></Card.Action
        ><Card.Title><h2>1. Mappings and settings</h2></Card.Title><Card.Description
          >Use the project’s existing configuration and immutable settings.</Card.Description
        ></Card.Header
      ><Card.Content
        ><p>
          Save a Plane project, GitHub repository and settings revision before verifying providers.
          State mappings may be left empty for the first discovery.
        </p></Card.Content
      ><Card.Footer
        ><Button href={projectHref} variant="outline">Review provider mappings</Button><Button
          href={settingsHref}
          variant="outline">Review settings</Button
        ></Card.Footer
      ></Card.Root
    >
    <Card.Root
      ><Card.Header
        ><Card.Action
          ><Badge variant="outline"
            >{setup.observation_current ? 'Current observation' : 'Verification needed'}</Badge
          ></Card.Action
        ><Card.Title><h2>2. Verify Plane labels and states</h2></Card.Title><Card.Description
          >Linex reads every catalog page, attempts missing labels, then independently observes
          their identities.</Card.Description
        ></Card.Header
      ><Card.Content class="grid gap-4">
        {#if operation}<p role="status">
            Verification {operation.number}: {operation.state}{operation.error_code
              ? ` · ${operation.error_code}`
              : ''}{operation.retry_at ? ` · Retry after ${operation.retry_at}` : ''}
          </p>{/if}
        {#if running}<p class="text-muted-foreground">
            Verification is durable. Request recovery to resume eligible work; the server fences
            stale or revoked attempts and preserves uncertain label outcomes. Wait until any
            displayed retry time before trying again.
          </p>{/if}
        {#if setup.observed_at}<p class="text-muted-foreground">
            Observed {setup.observed_at}. Observations expire after five minutes and are invalidated
            by configuration or credential changes.
          </p>{/if}
        {#if setup.plane}
          <Item.Group
            >{#each setup.plane.labels as label (label.name)}<Item.Root
                role="listitem"
                variant="outline"
                ><Item.Content
                  ><Item.Title>{label.name}</Item.Title><Item.Description
                    >{label.observed_ids.length === 1
                      ? `Observed ID: ${label.observed_ids[0]}`
                      : label.observed_ids.length > 1
                        ? 'Ambiguous name: resolve duplicate labels in Plane and verify again.'
                        : 'Missing: readiness remains blocked.'}</Item.Description
                  ></Item.Content
                ><Item.Actions
                  ><Badge variant="outline"
                    >{label.observed_ids.length === 1 ? 'Observed' : 'Blocked'}</Badge
                  ></Item.Actions
                ></Item.Root
              >{/each}</Item.Group
          >
          {#if setup.plane.manual_labels.length}<Alert.Root
              ><Alert.Title>Manual label creation required</Alert.Title><Alert.Description
                ><p>
                  The selected credential could not create these labels. In the selected Plane
                  project’s Labels settings, create each exact name, then run verification again:
                </p>
                <ul class="list-disc pl-5">
                  {#each setup.plane.manual_labels as name (name)}<li>
                      <code>{name}</code>
                    </li>{/each}
                </ul>
                <p>
                  Label names must resolve to one external ID. Submitting a checklist does not
                  confirm they exist.
                </p></Alert.Description
              ></Alert.Root
            >{/if}
          {#if setup.plane.uncertain_labels.length}<Alert.Root
              ><Alert.Title>Creation outcome uncertain</Alert.Title><Alert.Description
                >Linex will read Plane again without repeating these creates: {setup.plane.uncertain_labels.join(
                  ', ',
                )}. Inspect Plane and resolve missing or duplicate labels before verifying again.</Alert.Description
              ></Alert.Root
            >{/if}
          <p>
            In Progress: {setup.plane.in_progress_valid
              ? 'valid Started state'
              : 'select a Started state in settings'}. Done: {setup.plane.done_valid
              ? 'valid Completed state'
              : 'select a Completed state in settings'}.
          </p>
          <details>
            <summary class="cursor-pointer font-medium">Discovered states and stable IDs</summary>
            <ul class="mt-3 grid gap-2">
              {#each setup.plane.states as state (state.id)}<li class="break-words">
                  {state.name} · {state.group} · <code>{state.id}</code>
                </li>{/each}
            </ul>
            <p class="text-muted-foreground mt-3">
              Copy the selected IDs to project settings, save, then verify the new settings
              revision.
            </p>
          </details>
        {/if}
      </Card.Content><Card.Footer
        ><Button onclick={verify} disabled={busy || !configuration.mappings}
          >{#if pending === 'verify' || running}<Spinner />{/if}{running
            ? 'Recover or continue verification'
            : 'Verify providers and reconcile labels'}</Button
        ></Card.Footer
      ></Card.Root
    >
    <Card.Root>
      <Card.Header
        ><Card.Title><h2>3. Verify GitHub repository and branch</h2></Card.Title><Card.Description
          >Provider verification checks the selected repository, exact target commit, required App
          grant and active rulesets.</Card.Description
        ></Card.Header
      >
      <Card.Content class="grid gap-3">
        {#if setup.github}
          <p class="break-words">
            Observed branch <code>{setup.github.reference}</code> at commit
            <code>{setup.github.commit}</code>.
          </p>
          {#if setup.github.archived || setup.github.disabled}<p>
              Repository is archived or disabled. Ask its administrator to restore it, then verify
              again.
            </p>{/if}
          {#if setup.github.missing_permissions.length}<p>
              Required GitHub App permissions are missing: {setup.github.missing_permissions.join(
                ', ',
              )}. An organization Owner must update the installation grant and verify it again.
            </p>{/if}
          {#if setup.github.ruleset_signatures_required}<Alert.Root variant="destructive"
              ><Alert.Title>Signed commits required</Alert.Title><Alert.Description
                >This branch is incompatible with v1. Select a compatible target branch in project
                settings, then verify again.</Alert.Description
              ></Alert.Root
            >{/if}
        {:else}<p>
            GitHub setup is unverified{setup.github_error
              ? ': ' + setup.github_error.replaceAll('_', ' ')
              : ''}. Check the selected repository, configured target branch and installation
            permissions, then run provider verification again.
          </p>{/if}
        <p class="text-muted-foreground">
          Classic branch-protection signature policy remains unknown with the approved App
          permissions. Execution must check compatibility before making changes.
        </p>
      </Card.Content>
    </Card.Root>
    <Card.Root
      ><Card.Header
        ><Card.Action
          ><Badge variant="outline"
            >{setup.webhook.last_authenticated_at
              ? 'Authenticated delivery observed'
              : 'Delivery not verified'}</Badge
          ></Card.Action
        ><Card.Title><h2>4. Configure the Plane webhook</h2></Card.Title><Card.Description
          >Manual creation in Plane. The secret is write-only and cannot be retrieved.</Card.Description
        ></Card.Header
      ><Card.Content class="grid gap-5">
        {#if setup.webhook.callback_url}<Field.Group
            ><Field.Field
              ><Field.Label for="plane-callback">Project callback URL</Field.Label><Input
                id="plane-callback"
                value={setup.webhook.callback_url}
                readonly
              /><Field.Description
                >Copy this URL into Plane. Knowledge of the URL alone never authenticates a
                delivery.</Field.Description
              ></Field.Field
            ></Field.Group
          >{:else}<p>
            Run provider verification or save the webhook secret to allocate this project’s callback
            URL.
          </p>{/if}
        <ol class="flex list-decimal flex-col gap-2 pl-5">
          <li>
            Open the selected Plane workspace’s Webhooks settings and create a webhook with this
            callback URL.
          </li>
          <li>
            Select work item and comment events (v2 <code>workitem.*</code> or legacy
            <code>issue</code>/<code>issue_comment</code>).
          </li>
          <li>Copy Plane’s one-time signing secret into the form below.</li>
          <li>
            Create or update a synthetic work item in the selected Plane project, then refresh this
            status.
          </li>
          {#if !setup.webhook.ingestion_available}
            <li>Disable the Plane webhook after testing until ingestion is available.</li>
          {/if}
        </ol>
        <Alert.Root>
          {#if setup.webhook.ingestion_available}
            <Alert.Title>Durable ingestion is available</Alert.Title>
            <Alert.Description>
              HTTP 200 confirms Linex stored the delivery for processing. Tasks are queued only when
              the work item is eligible and the project is ready to schedule.
            </Alert.Description>
          {:else}
            <Alert.Title>Delivery verification only</Alert.Title>
            <Alert.Description>
              Work deliveries receive HTTP 503 while ingestion is unavailable. Plane may retry and
              eventually disable the webhook. Linex retains only safe verification metadata.
            </Alert.Description>
          {/if}
        </Alert.Root>
        <p role="status">
          Secret: {setup.webhook.secret_number
            ? `version ${setup.webhook.secret_number}, replaced ${setup.webhook.replaced_at}`
            : 'not configured'}. Last authenticated delivery for this configuration: {setup.webhook
            .last_authenticated_at ?? 'none'}.
        </p>
        <form onsubmit={saveSecret} class="grid gap-4">
          <Field.Group
            ><Field.Field
              ><Field.Label for="plane-webhook-secret"
                >{setup.webhook.secret_number
                  ? 'Replacement webhook secret'
                  : 'One-time webhook secret'}</Field.Label
              ><Input
                id="plane-webhook-secret"
                type="password"
                autocomplete="off"
                bind:value={secret}
                required
                maxlength={4096}
                disabled={busy}
              /><Field.Description
                >Replacing the secret invalidates previous verification. The field is cleared before
                sending.</Field.Description
              ></Field.Field
            ></Field.Group
          ><Button class="w-fit" type="submit" disabled={busy || !secret}
            >{#if pending === 'secret'}<Spinner />{/if}Save webhook secret</Button
          >
        </form>
      </Card.Content></Card.Root
    >
    <Card.Root
      ><Card.Header
        ><Card.Title><h2>5. Remaining requirements</h2></Card.Title><Card.Description
          >The server decides readiness from current, persisted observations.</Card.Description
        ></Card.Header
      ><Card.Content
        ><ul class="list-disc pl-5">
          {#each configuration.readiness_blockers as blocker (blocker)}<li>
              {blocker.replaceAll('_', ' ')}
            </li>{/each}
        </ul></Card.Content
      ><Card.Footer
        ><Button href={projectHref} variant="outline">Review authoritative project status</Button
        ></Card.Footer
      ></Card.Root
    >
  {/if}
</section>
