<script lang="ts">
  import { flushSync } from 'svelte';
  import ChargeDialog from './ChargeDialog.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import { warningSymbol } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import { t } from './lib/i18n.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const warnings = $derived(connection.latest?.warnings ?? []);
  let list = $state<HTMLElement>();
  let trigger = $state<HTMLElement>();
  let open = $state(false);
  let detail: ReturnType<typeof ChargeDialog>;
  let selected = $state('');
  /** The page that holds the setting of a warning. */
  const fix: Record<string, string> = {
    mqtt_config_unreadable: 'mqtt', system_config_unreadable: 'electrical', extra_host_names_dropped: 'network',
  };
  const description = $derived(t('warning_detail.' + selected));

  function closeList(event: KeyboardEvent) {
    if (event.key !== 'Escape') return;
    open = false;
    trigger?.focus();
  }

  function closeOutside({ target }: PointerEvent) {
    if (!(target instanceof Element)) return;
    // The window of one alert opens over the list, which stays there behind it.
    if (!list?.contains(target) && !target.closest('dialog')) open = false;
  }

  function showWarning(code: string, trigger: HTMLElement) {
    flushSync(() => { selected = code; });
    detail.show(trigger);
  }
</script>

<svelte:window onpointerdown={closeOutside} />

{#if warnings.length}
  <details bind:this={list} bind:open>
    <summary bind:this={trigger} onkeydown={closeList}>
      <span aria-hidden="true">{warningSymbol}</span>
      {t('charge.warnings', { count: warnings.length })}
    </summary>
    {#if open}
    <ul>
      {#each warnings as code (code)}
        <li><button class="badge" type="button" aria-haspopup="dialog" onkeydown={closeList} onclick={event => showWarning(code, event.currentTarget)}>
          <span aria-hidden="true">{warningSymbol}</span> {t('warning.' + code)}
        </button></li>
      {/each}
    </ul>
    {/if}
  </details>
{/if}

<ChargeDialog bind:this={detail} title={t('warning.' + selected)} id="charge-warning-title">
  {#if description !== 'warning_detail.' + selected}
    <p>{description}</p>
  {/if}
  {#if selected === 'ap_password_default'}
    {#if connection.installer.unlocked}
      <InstallerActions {connection} {now} actions={['ap-password']} />
    {:else}
      <a href="#network">{t('installer.ap-password')}</a>
    {/if}
  {:else if selected === 'safety_check_disabled' || selected === 'temperature_limited'}
    <a href="#status">{t('status.health')}</a>
  {:else if fix[selected]}
    <a href={'#' + fix[selected]}>{t('nav.' + fix[selected])}</a>
  {/if}
</ChargeDialog>

<style>
  details { position: relative; }
  button, a, summary {
    box-sizing: border-box;
    min-height: var(--target);
    min-width: var(--target);
    padding: 4px 8px;
    border: 0;
    border-radius: var(--radius);
    background: var(--amber);
    color: var(--amberink);
    font: inherit;
    font-weight: 720;
    cursor: pointer;
  }
  summary { display: flex; align-items: center; gap: .35em; font-size: .75rem; white-space: nowrap; }
  .badge { text-align: start; }
  button:hover, a:hover, summary:hover { text-decoration: underline; }
  ul {
    position: absolute;
    z-index: 2;
    inset: calc(100% + 6px) 0 auto auto;
    width: min(23rem, calc(100vw - 36px));
    max-height: 65dvh;
    overflow: auto;
    display: grid;
    gap: 6px;
    list-style: none;
    box-sizing: border-box;
    margin: 0;
    padding: 8px;
    border: 1px solid var(--linestrong);
    border-radius: var(--radius);
    background: var(--paper);
  }
  @media (min-width: 900px) { ul { inset-inline: 0 auto; } }
  p { margin: 0 0 12px; }
  a { display: inline-flex; align-items: center; }
</style>
