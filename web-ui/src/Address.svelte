<script lang="ts">
  import { t } from './lib/i18n.svelte';
  import { copyText } from './lib/portal';

  let { value, label }: { value: string; label: string } = $props();
  let notice = $state('');

  async function copy() {
    notice = t((await copyText(value)) ? 'setup.copied' : 'setup.copy_failed');
  }
</script>

<div class="address">
  <span>{label}</span>
  <div>
    <strong>{value}</strong>
    <button type="button" onclick={copy}>{t('setup.copy')}</button>
  </div>
  <small role="status">{notice}</small>
</div>

<style>
  .address { display: grid; gap: 4px; min-width: 0; }
  span, small { color: var(--muted); }
  div { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  strong { font-size: 1.12rem; overflow-wrap: anywhere; user-select: all; }
  button { border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit; font-weight: 740; cursor: pointer; }
</style>
