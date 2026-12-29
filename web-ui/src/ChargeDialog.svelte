<script lang="ts">
  import type { Snippet } from 'svelte';
  import { t } from './lib/i18n.svelte';

  let { title, id, children }: { title: string; id: string; children: Snippet } = $props();
  let dialog: HTMLDialogElement;
  let open = $state(false);
  let opener: HTMLElement | null = null;

  export function show(from: HTMLElement) {
    opener = from;
    open = true;
    dialog.showModal();
  }
  export function isOpen() { return open; }
  export function close() { dialog.close(); }

  function restoreFocus() {
    open = false;
    opener?.focus();
  }

  // The dimmed page. A drag released there (text; a slider in WebKit) also clicks the dialog, so the press counts too.
  let pressedOutside = false;
  function outside(event: MouseEvent) {
    const box = dialog.getBoundingClientRect();
    return event.target === dialog
      && (event.clientX < box.left || event.clientX > box.right || event.clientY < box.top || event.clientY > box.bottom);
  }

  function trapFocus(event: KeyboardEvent) {
    if (event.key !== 'Tab') return;
    const controls = [...dialog.querySelectorAll<HTMLElement>('a[href], button:enabled, input:enabled, select:enabled')];
    const first = controls[0];
    const last = controls.at(-1);
    if (event.shiftKey && document.activeElement === first && last) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && document.activeElement === last && first) {
      event.preventDefault();
      first.focus();
    }
  }
</script>

<dialog bind:this={dialog} aria-labelledby={id} onclose={restoreFocus} onkeydown={trapFocus}
  onpointerdown={event => pressedOutside = outside(event)} onclick={event => pressedOutside && outside(event) && dialog.close()}>
  <header>
    <h2 {id}>{title}</h2>
    <button type="button" onclick={() => dialog.close()}>{t('charge.close')}</button>
  </header>
  <div class="body">
    {#if open}{@render children()}{/if}
  </div>
</dialog>

<style>
  dialog {
    position: fixed;
    inset: auto 0 0;
    box-sizing: border-box;
    width: 100%;
    max-width: none;
    max-height: 85dvh;
    margin: 0;
    padding: 0;
    border: 1px solid var(--linestrong);
    border-radius: var(--radius) var(--radius) 0 0;
    background: var(--paper);
    color: var(--ink);
    /* Not those of the line that holds the "?". */
    font-weight: 400;
    text-align: start;
    overflow-wrap: break-word;
  }
  dialog::backdrop { background: color-mix(in srgb, var(--ink) 45%, transparent); }
  header {
    position: sticky;
    top: 0;
    z-index: 1;
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gap);
    padding: 12px 16px;
    background: var(--paper);
    border-bottom: 1px solid var(--line);
  }
  h2 { margin: 0; font-size: 1.3rem; }
  button {
    min-height: var(--target);
    padding: 4px 12px;
    border: 1px solid var(--linestrong);
    border-radius: var(--radius);
    background: var(--paper);
    color: var(--ink);
    font: inherit;
    cursor: pointer;
  }
  .body { padding: 14px 16px max(16px, env(safe-area-inset-bottom)); }
  @media (min-width: 900px) {
    dialog {
      inset: 0 0 0 auto;
      width: min(29rem, 100%);
      max-height: 100dvh;
      height: 100%;
      border-radius: 0;
    }
  }
</style>
