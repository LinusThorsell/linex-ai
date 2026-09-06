<script lang="ts">
  import { resolve } from '$app/paths';
  import { page } from '$app/state';
  import SessionSignOut from '$lib/components/SessionSignOut.svelte';

  let { children } = $props();
  const authenticatedWorkspace = $derived(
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

<div class="page-shell">
  <header class="masthead" aria-label="Linex">
    <a class="wordmark" href={resolve('/login')} aria-label="Linex sign in">linex<span>.</span></a>
    {#if authenticatedWorkspace}
      <SessionSignOut />
    {:else}
      <p>Managed agent workspace</p>
    {/if}
  </header>
  <main>{@render children()}</main>
  <footer>GitHub identity is used only to sign you in.</footer>
</div>

<style>
  :global(*) {
    box-sizing: border-box;
  }

  :global(html) {
    font-family:
      Inter,
      ui-sans-serif,
      system-ui,
      -apple-system,
      BlinkMacSystemFont,
      'Segoe UI',
      sans-serif;
    color: #17221d;
    background: #f4f2eb;
    font-synthesis: none;
  }

  :global(body) {
    min-width: 320px;
    min-height: 100vh;
    margin: 0;
    background:
      radial-gradient(circle at 12% 8%, rgb(201 229 205 / 55%), transparent 32rem),
      linear-gradient(145deg, #f7f5ef 0%, #efeee7 100%);
  }

  :global(button),
  :global(a) {
    font: inherit;
  }

  :global(:focus-visible) {
    outline: 3px solid #0c7a55;
    outline-offset: 3px;
  }

  .page-shell {
    display: grid;
    grid-template-rows: auto 1fr auto;
    min-height: 100vh;
  }

  .masthead {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 1rem;
    width: min(100% - 2rem, 72rem);
    margin: 0 auto;
    padding: 1.35rem 0;
  }

  .wordmark {
    color: #17221d;
    font-family: Georgia, 'Times New Roman', serif;
    font-size: 1.65rem;
    font-weight: 700;
    letter-spacing: -0.04em;
    text-decoration: none;
  }

  .wordmark span {
    color: #0c7a55;
  }

  .masthead p,
  footer {
    color: #57635d;
    font-size: 0.82rem;
    letter-spacing: 0.04em;
    text-transform: uppercase;
  }

  main {
    display: grid;
    align-items: center;
    width: min(100% - 2rem, 72rem);
    margin: 0 auto;
    padding: 2rem 0 4rem;
  }

  footer {
    width: min(100% - 2rem, 72rem);
    margin: 0 auto;
    padding: 1.25rem 0 2rem;
    border-top: 1px solid #d8dad2;
    text-transform: none;
  }

  :global(.panel) {
    width: min(100%, 38rem);
    padding: clamp(1.5rem, 5vw, 3.25rem);
    border: 1px solid rgb(23 34 29 / 13%);
    border-radius: 1.25rem;
    background: rgb(255 255 252 / 88%);
    box-shadow: 0 1.5rem 4rem rgb(36 50 42 / 10%);
    backdrop-filter: blur(10px);
  }

  :global(.eyebrow) {
    margin: 0 0 1rem;
    color: #0c7a55;
    font-size: 0.78rem;
    font-weight: 750;
    letter-spacing: 0.12em;
    text-transform: uppercase;
  }

  :global(h1) {
    max-width: 13ch;
    margin: 0;
    font-family: Georgia, 'Times New Roman', serif;
    font-size: clamp(2.25rem, 8vw, 4.5rem);
    font-weight: 500;
    letter-spacing: -0.055em;
    line-height: 0.98;
  }

  :global(.lede) {
    max-width: 46ch;
    margin: 1.35rem 0 0;
    color: #526058;
    font-size: 1.05rem;
    line-height: 1.65;
  }

  :global(.primary-action) {
    display: inline-flex;
    min-height: 3.25rem;
    align-items: center;
    justify-content: center;
    gap: 0.75rem;
    margin-top: 2rem;
    padding: 0.8rem 1.2rem;
    border: 0;
    border-radius: 0.7rem;
    color: #fff;
    background: #17221d;
    cursor: pointer;
    font-weight: 700;
    transition:
      transform 120ms ease,
      background 120ms ease;
  }

  :global(.primary-action:hover:not(:disabled)) {
    background: #274438;
    transform: translateY(-1px);
  }

  :global(.primary-action:disabled) {
    cursor: wait;
    opacity: 0.65;
  }

  :global(.status-card) {
    margin-top: 1.5rem;
    padding: 1rem;
    border-left: 4px solid #a84a37;
    border-radius: 0.4rem;
    color: #702d21;
    background: #fff0ec;
    line-height: 1.45;
  }

  :global(.request-id) {
    display: block;
    margin-top: 0.5rem;
    color: #655b57;
    font-family: ui-monospace, SFMono-Regular, Consolas, monospace;
    font-size: 0.78rem;
    overflow-wrap: anywhere;
  }

  @media (max-width: 38rem) {
    .masthead p {
      display: none;
    }

    main {
      align-items: start;
      padding-top: 1rem;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    :global(.primary-action) {
      transition: none;
    }
  }
</style>
