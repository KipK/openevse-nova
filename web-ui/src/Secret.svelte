<script lang="ts">
  import { t } from './lib/i18n.svelte';
  import type { FullAutoFill } from 'svelte/elements';

  // A password field with its button. The caller draws the `<label for={id}>`, with the same text as `label`.
  let { id, label, autocomplete, disabled, required = false, invalid, 'aria-describedby': describedby, oninput, element = $bindable() }: {
    id: string; label: string; autocomplete: FullAutoFill; disabled: boolean; required?: boolean; invalid: boolean;
    'aria-describedby'?: string; oninput?: (event: Event & { currentTarget: HTMLInputElement }) => void; element?: HTMLInputElement;
  } = $props();
  // Hidden again each time the field is disabled, and when its form is submitted.
  let visible = $derived.by(() => (void disabled, false));
  const action = $derived(t(visible ? 'auth.hide' : 'auth.show'));

  function hideOnSubmit(input: HTMLInputElement) {
    const form = input.form;
    const hide = () => visible = false;
    form?.addEventListener('submit', hide);
    return () => form?.removeEventListener('submit', hide);
  }
</script>

<div class="entry">
  <input {id} type={visible ? 'text' : 'password'} {required} {disabled} {autocomplete} {oninput}
    autocapitalize="none" autocorrect="off" spellcheck="false" aria-invalid={invalid} aria-describedby={describedby}
    bind:this={element} {@attach hideOnSubmit} />
  <button type="button" {disabled} aria-controls={id} aria-label={t('auth.toggle', { action, label })}
    onclick={() => visible = !visible}>{action}</button>
</div>

<style>
  .entry { position: relative; }
  .entry button { position: absolute; inset: 0 0 0 auto; border: 0; background: transparent; font-size: .84rem; }
  /* Room for the button, over the padding that the forms give their inputs. */
  input { padding-right: 5.5rem !important; }
</style>
