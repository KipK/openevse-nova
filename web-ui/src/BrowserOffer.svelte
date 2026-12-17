<script lang="ts">
  import { t } from './lib/i18n.svelte';
  import { AP_ADDRESS, browserEscape } from './lib/portal';

  let { hostname }: { hostname: string | undefined } = $props();
  const escape = $derived(browserEscape(navigator.userAgent, hostname));
</script>

{#if escape}
  <div class="offer">
    <a class="primary" href={escape.href}>{t('setup.open_browser')}</a>
    {#if escape.kind === 'apple'}
      <small>{t('setup.browser_hint', { address: 'http://' + AP_ADDRESS })}</small>
    {/if}
  </div>
{/if}

<style>
  .offer { display: grid; gap: 6px; justify-items: start; }
  a { display: inline-flex; align-items: center; box-sizing: border-box; border: 1px solid var(--linestrong); border-radius: var(--radius); min-height: var(--target); padding: 6px 12px; font-weight: 740; text-decoration: none; background: var(--lime); color: var(--limeink); }
  small { color: var(--muted); }
</style>
