<script module lang="ts">
  import { t } from './lib/i18n.svelte';
  export { saveButton };
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  let { children, onsubmit, novalidate = false }: {
    children: Snippet; onsubmit: (event: SubmitEvent & { currentTarget: HTMLFormElement }) => void; novalidate?: boolean;
  } = $props();
</script>

{#snippet saveButton(disabled: boolean, saving: boolean, description?: string)}
  <button class="primary" type="submit" {disabled} aria-describedby={description}>{t(saving ? 'auth.busy' : 'system.save')}</button>
{/snippet}

<form class="installer-form" method="post" {novalidate} {onsubmit}>
  {@render children()}
</form>

<style>
  form { display: grid; gap: 10px; align-items: start; }
  form :global(p), form :global(small) { margin: 0; color: var(--muted); overflow-wrap: anywhere; }
  form :global(p[data-warning]) { color: var(--ink); font-weight: 720; }
  form :global(p[data-warning="vehicle"]), form :global(p[data-notice]) { padding: 10px 12px; border-radius: var(--radius); background: var(--amber); color: var(--amberink); }
  form :global(p[data-error]) { padding: 10px 12px; border-radius: var(--radius); background: var(--red); color: var(--redink); }
  form :global([aria-invalid="true"]) { outline: 2px solid var(--redink); }
  form :global(label) { font-weight: 700; }
  /* A label or a heading with its help button. */
  form :global(.with-help) { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  form :global(.check) { display: flex; align-items: center; gap: 10px; min-height: var(--target); }
  form :global(.check input) { width: 22px; height: 22px; }
  form :global(select), form :global(input:not([type=checkbox]):not([type=radio])), form :global(textarea), form :global(button) {
    box-sizing: border-box; border: 1px solid var(--linestrong); border-radius: var(--radius);
    background: var(--paper); color: var(--ink); min-height: var(--target); padding: 6px 12px; font: inherit;
  }
  form :global(select), form :global(input:not([type=checkbox]):not([type=radio])), form :global(textarea) { width: 100%; font-size: 16px; }
  form :global(textarea) { resize: vertical; }
  form :global(button) { font-weight: 740; cursor: pointer; justify-self: start; }
  form :global(button.primary) { background: var(--lime); color: var(--limeink); }
  form :global(button:disabled), form :global(input:disabled), form :global(textarea:disabled) { background: var(--bg); color: var(--muted); cursor: default; }
</style>
