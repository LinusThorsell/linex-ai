<script lang="ts">
  import { goto } from '$app/navigation';
  import { resolve } from '$app/paths';
  import type { CurrentOrganizationResponse } from '$lib/api/generated/types.gen';
  import { Button } from '$lib/components/ui/button';
  import * as Field from '$lib/components/ui/field';
  import * as NativeSelect from '$lib/components/ui/native-select';

  let {
    organizations,
    currentId,
    destination = 'organization',
  }: {
    organizations: CurrentOrganizationResponse[];
    currentId?: string;
    destination?: 'organization' | 'plane' | 'github' | 'projects' | 'codex' | 'secrets';
  } = $props();

  function organizationOptionLabel(organization: CurrentOrganizationResponse): string {
    return `${organization.display_name} · ${organization.id.slice(-8)}`;
  }

  async function switchOrganization(event: Event) {
    const organizationId = (event.currentTarget as HTMLSelectElement).value;
    if (!organizationId || organizationId === currentId) return;
    const href =
      destination === 'projects'
        ? resolve('/organizations/[organization_id]/projects', { organization_id: organizationId })
        : destination === 'github'
          ? resolve('/organizations/[organization_id]/connections/github', {
              organization_id: organizationId,
            })
          : destination === 'plane'
            ? resolve('/organizations/[organization_id]/connections/plane', {
                organization_id: organizationId,
              })
            : destination === 'codex'
              ? resolve('/organizations/[organization_id]/credentials/codex', {
                  organization_id: organizationId,
                })
              : destination === 'secrets'
                ? resolve('/organizations/[organization_id]/secrets', {
                    organization_id: organizationId,
                  })
                : resolve('/organizations/[organization_id]', { organization_id: organizationId });
    await goto(href, {
      invalidateAll: true,
    });
  }
</script>

<div class="flex flex-wrap items-end gap-3">
  <Field.Field class="w-full min-w-56 sm:w-auto">
    <Field.Label for="organization-switcher">Organization</Field.Label>
    <NativeSelect.Root
      id="organization-switcher"
      class="w-full sm:w-72"
      value={currentId ?? ''}
      onchange={switchOrganization}
    >
      {#if !currentId}
        <NativeSelect.Option value="">Choose an organization</NativeSelect.Option>
      {/if}
      {#each organizations as organization (organization.id)}
        <NativeSelect.Option value={organization.id}
          >{organizationOptionLabel(organization)}</NativeSelect.Option
        >
      {/each}
    </NativeSelect.Root>
  </Field.Field>
  {#if organizations.length >= 100}
    <Button href={resolve('/organizations')} variant="link" size="sm">See all organizations</Button>
  {/if}
</div>
