<script lang="ts">
  import Building2Icon from '@lucide/svelte/icons/building-2';
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import {
    BreadcrumbLabelState,
    setBreadcrumbLabelState,
  } from '$lib/components/breadcrumb-context';
  import SessionSignOut from '$lib/components/SessionSignOut.svelte';
  import * as Breadcrumb from '$lib/components/ui/breadcrumb';
  import { Button } from '$lib/components/ui/button';
  import { Separator } from '$lib/components/ui/separator';
  import './layout.css';

  let { children } = $props();
  type BreadcrumbEntry = { label: string; href?: string };

  const breadcrumbLabels = new BreadcrumbLabelState();
  setBreadcrumbLabelState(breadcrumbLabels);

  function breadcrumbsFor(pathname: string): BreadcrumbEntry[] {
    if (pathname === '/login') return [{ label: 'Sign in' }];
    if (pathname === '/auth/complete') {
      return [{ label: 'Sign in', href: resolve('/login') }, { label: 'Completing sign in' }];
    }
    if (pathname === '/no-access') return [{ label: 'No organization access' }];
    if (pathname === '/organizations') return [{ label: 'Your organizations' }];
    if (pathname === '/admin/organizations') {
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        { label: 'Platform administration' },
      ];
    }

    const adminOrganization = pathname.match(/^\/admin\/organizations\/([^/]+)$/);
    if (adminOrganization) {
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        { label: 'Platform administration', href: resolve('/admin/organizations') },
        { label: breadcrumbLabels.get(pathname) ?? 'Organization' },
      ];
    }

    if (pathname === '/connections/github/complete')
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        { label: 'GitHub installation verification' },
      ];
    const projectRoute = pathname.match(
      /^\/(admin\/)?organizations\/([^/]+)\/projects(?:\/([^/]+))?(\/settings)?$/,
    );
    if (projectRoute)
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        ...(projectRoute[1]
          ? [{ label: 'Platform administration', href: resolve('/admin/organizations') }]
          : []),
        {
          label: breadcrumbLabels.get(pathname) ?? 'Organization',
          href: projectRoute[1]
            ? resolve('/admin/organizations/[organization_id]', {
                organization_id: projectRoute[2],
              })
            : resolve('/organizations/[organization_id]', { organization_id: projectRoute[2] }),
        },
        {
          label: 'Projects',
          ...(projectRoute[3]
            ? {
                href: projectRoute[1]
                  ? resolve('/admin/organizations/[organization_id]/projects', {
                      organization_id: projectRoute[2],
                    })
                  : resolve('/organizations/[organization_id]/projects', {
                      organization_id: projectRoute[2],
                    }),
              }
            : {}),
        },
        ...(projectRoute[3]
          ? [
              {
                label: `Project · ${projectRoute[3].slice(-8)}`,
                ...(projectRoute[4]
                  ? {
                      href: projectRoute[1]
                        ? resolve('/admin/organizations/[organization_id]/projects/[project_id]', {
                            organization_id: projectRoute[2],
                            project_id: projectRoute[3],
                          })
                        : resolve('/organizations/[organization_id]/projects/[project_id]', {
                            organization_id: projectRoute[2],
                            project_id: projectRoute[3],
                          }),
                    }
                  : {}),
              },
            ]
          : []),
        ...(projectRoute[4] ? [{ label: 'Settings' }] : []),
      ];
    const managedIntegration = pathname.match(
      /^\/(admin\/)?organizations\/([^/]+)\/(connections\/github|credentials\/codex|secrets)$/,
    );
    if (managedIntegration)
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        ...(managedIntegration[1]
          ? [{ label: 'Platform administration', href: resolve('/admin/organizations') }]
          : []),
        {
          label: breadcrumbLabels.get(pathname) ?? 'Organization',
          href: managedIntegration[1]
            ? resolve('/admin/organizations/[organization_id]', {
                organization_id: managedIntegration[2],
              })
            : resolve('/organizations/[organization_id]', {
                organization_id: managedIntegration[2],
              }),
        },
        {
          label:
            managedIntegration[3] === 'credentials/codex'
              ? 'Codex credentials'
              : managedIntegration[3] === 'secrets'
                ? 'Secrets'
                : 'GitHub connections',
        },
      ];
    const planeConnections = pathname.match(/^\/organizations\/([^/]+)\/connections\/plane$/);
    if (planeConnections) {
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        {
          label: breadcrumbLabels.get(pathname) ?? 'Organization',
          href: resolve('/organizations/[organization_id]', {
            organization_id: planeConnections[1],
          }),
        },
        { label: 'Plane connections' },
      ];
    }

    const organization = pathname.match(/^\/organizations\/([^/]+)$/);
    if (organization) {
      return [
        { label: 'Your organizations', href: resolve('/organizations') },
        { label: breadcrumbLabels.get(pathname) ?? 'Organization' },
      ];
    }

    return [];
  }

  const breadcrumbs = $derived(breadcrumbsFor(page.url.pathname));
  const authenticatedWorkspace = $derived(
    page.url.pathname === '/connections/github/complete' ||
      page.url.pathname === '/organizations' ||
      page.url.pathname.startsWith('/organizations/') ||
      page.url.pathname === '/admin/organizations' ||
      page.url.pathname.startsWith('/admin/organizations/'),
  );
</script>

<svelte:head>
  <meta
    name="description"
    content="Linex turns approved issues into isolated, reviewable engineering work."
  />
</svelte:head>

<div class="grid min-h-screen grid-rows-[auto_1fr_auto]">
  <header class="bg-background/95 border-b" aria-label="Linex">
    <div class="mx-auto flex w-full max-w-7xl items-center justify-between gap-4 px-4 py-3 sm:px-6">
      <Button
        href={resolve('/login')}
        variant="ghost"
        class="-ml-2 text-base font-semibold"
        aria-label="Linex sign in"
      >
        <Building2Icon data-icon="inline-start" aria-hidden="true" />
        Linex
      </Button>

      {#if authenticatedWorkspace}
        <SessionSignOut />
      {:else}
        <p class="text-muted-foreground hidden text-sm sm:block">Managed agent workspace</p>
      {/if}
    </div>
  </header>

  <main class="mx-auto flex w-full max-w-7xl items-start px-4 py-8 sm:px-6 sm:py-12">
    <div class="flex w-full flex-col gap-6">
      {#if breadcrumbs.length > 0}
        <Breadcrumb.Root>
          <Breadcrumb.List>
            {#each breadcrumbs as breadcrumb, index (`${breadcrumb.href ?? 'current'}:${breadcrumb.label}`)}
              {#if index > 0}<Breadcrumb.Separator />{/if}
              <Breadcrumb.Item>
                {#if breadcrumb.href}
                  <Breadcrumb.Link href={breadcrumb.href}>{breadcrumb.label}</Breadcrumb.Link>
                {:else}
                  <Breadcrumb.Page>{breadcrumb.label}</Breadcrumb.Page>
                {/if}
              </Breadcrumb.Item>
            {/each}
          </Breadcrumb.List>
        </Breadcrumb.Root>
      {/if}
      {@render children()}
    </div>
  </main>

  <footer class="mx-auto w-full max-w-7xl px-4 pb-6 sm:px-6">
    <Separator class="mb-5" />
    <p class="text-muted-foreground text-sm">GitHub identity is used only to sign you in.</p>
  </footer>
</div>
