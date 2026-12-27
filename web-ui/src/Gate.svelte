<script lang="ts">
  import { untrack, type Snippet } from 'svelte';
  import Installer from './Installer.svelte';
  import { provideAccess } from './lib/access';
  import { t } from './lib/i18n.svelte';
  import { openable, type SettingsPage } from './lib/pages';
  import type { createConnection } from './lib/connection.svelte';

  // The login in place of a page that asks for the password.
  let { connection, now, page, children }: {
    connection: ReturnType<typeof createConnection>; now: number; page: SettingsPage; children: Snippet;
  } = $props();
  const access = $derived(connection.installer);
  const open = $derived(connection.info?.open_pages?.includes(page) ?? false);
  // A 401 before `info` told that the page was closed elsewhere.
  let denials = untrack(() => connection.installer.denials);
  let denied = $state(false);
  $effect.pre(() => {
    if (access.denials === denials) return;
    denials = access.denials;
    denied = true;
  });
  $effect.pre(() => { if (!open || access.unlocked) denied = false; });
  const allowed = $derived(access.unlocked || (open && !denied));
  // Content reached without a password stays, hidden, when the page closes: nothing typed is lost.
  let kept = $state(false);
  $effect.pre(() => { if (allowed) kept = open; });
  provideAccess(() => allowed);
  // A modal window of a hidden page is not drawn, and would leave the login behind it inert.
  let content = $state<HTMLDivElement>();
  $effect(() => {
    if (!allowed) content?.querySelectorAll<HTMLDialogElement>('dialog[open]').forEach(dialog => dialog.close());
  });
</script>

<!-- An update ends the session itself: no login while it runs. -->
{#if !allowed && !connection.firmware.active}
  {#if kept}<p class="closed" role="status">{t('access.closed')}</p>{/if}
  {#if !connection.info && openable.includes(page)}
    <p role="status">{t('app.loading')}</p>
  {:else}
    <Installer {connection} {now} />
  {/if}
{/if}
{#if allowed || kept}
  <div bind:this={content} hidden={!allowed}>{@render children()}</div>
{/if}

<style>
  .closed { padding: 10px 12px; border-radius: var(--radius); background: var(--amber); color: var(--amberink); }
  div { display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; }
  div[hidden] { display: none; }
</style>
