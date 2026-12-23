<script lang="ts">
  import type { ControlState } from './lib/commands.svelte';
  import { t } from './lib/i18n.svelte';

  // Over https a proxy may ask for a login again: only loading the page shows it. Without `control`, the
  // connection is lost; with it, the button shows when that command got no answer from Nova.
  let { control }: { control?: ControlState } = $props();
  const offered = $derived(location.protocol === 'https:' && (!control || control.phase === 'failed'
    && (control.failure.code === 'network_error' || control.failure.code === 'bad_response')));
</script>

{#if offered}
  <button type="button" onclick={() => location.reload()}>{t('install.reload')}</button>
{/if}

<style>
  button { grid-column: 1 / -1; justify-self: start; min-height: var(--target); padding: 4px 12px; border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); font: inherit; font-size: .86rem; font-weight: 740; cursor: pointer; }
</style>
