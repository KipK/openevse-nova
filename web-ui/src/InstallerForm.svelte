<script module lang="ts">
  import Help from './Help.svelte';
  import type { ApiError } from './lib/api';
  import type { Topic } from './lib/help';
  import { t } from './lib/i18n.svelte';
  import { installerWriteError } from './lib/system.svelte';
  export { saveButton, numberField, selectField, optionSwitch, unitValue, resourceEnd, resourceLoading };
</script>

<script lang="ts">
  import type { Snippet } from 'svelte';
  let { children, onsubmit, novalidate = false }: {
    children: Snippet; onsubmit: (event: SubmitEvent & { currentTarget: HTMLFormElement }) => void; novalidate?: boolean;
  } = $props();
</script>

{#snippet saveButton(disabled: boolean, saving: boolean, description?: string, name?: string)}
  <button class="primary" type="submit" {disabled} aria-describedby={description} aria-label={name}>{t(saving ? 'auth.busy' : 'system.save')}</button>
{/snippet}

<!-- The rows of a settings form: a label with its "?", the control, one short line. -->
{#snippet numberField(id: string, topic: Topic | undefined, label: string, hint: string, value: number | null | undefined,
  disabled: boolean, invalid: boolean, edit: (value: number | null) => void, step: number = 1)}
  <div class="with-help">
    <label for={id}>{label}</label>
    {#if topic}<Help {topic} {label} />{/if}
  </div>
  <input {id} type="number" {step} min="0" inputmode="decimal" {disabled} value={value ?? ''} aria-invalid={invalid}
    aria-describedby={invalid ? `${id}-hint ${id}-error` : id + '-hint'}
    oninput={event => edit(Number.isNaN(event.currentTarget.valueAsNumber) ? null : event.currentTarget.valueAsNumber)} />
  <small id={id + '-hint'}>{hint}</small>
{/snippet}

{#snippet selectField(id: string, topic: Topic | undefined, label: string, hint: string | undefined, value: string | undefined,
  options: [string, string][], disabled: boolean, invalid: boolean, edit: (value: string) => void)}
  <div class="with-help">
    <label for={id}>{label}</label>
    {#if topic}<Help {topic} {label} />{/if}
  </div>
  <select {id} {value} {disabled} aria-invalid={invalid}
    aria-describedby={[hint && id + '-hint', invalid && id + '-error'].filter(Boolean).join(' ') || undefined}
    onchange={event => edit(event.currentTarget.value)}>
    {#each options as [option, name] (option)}<option value={option}>{name}</option>{/each}
  </select>
  {#if hint}<small id={id + '-hint'}>{hint}</small>{/if}
{/snippet}

{#snippet optionSwitch(id: string, topic: Topic, label: string, hint: string, checked: boolean, disabled: boolean,
  invalid: boolean, turn: (on: boolean) => void)}
  <div class="with-help">
    <label class="check"><input {id} type="checkbox" {checked} {disabled} aria-invalid={invalid}
      aria-describedby={invalid ? `${id}-hint ${id}-error` : id + '-hint'}
      onchange={event => turn(event.currentTarget.checked)} />{label}</label>
    <Help {topic} {label} />
  </div>
  <small id={id + '-hint'}>{hint}</small>
{/snippet}

<!-- Under a control: the value that changed on the charger while it was being edited, and the refusal of the typed one. -->
{#snippet unitValue(id: string, label: string, changed: string | undefined, disabled: boolean, take: () => void,
  error: string | undefined)}
  {#if changed !== undefined}
    <p role="status">{t('system.changed_on_unit', { value: changed })}</p>
    <button type="button" {disabled} onclick={take}
      aria-label={t('shedding.take_unit_value', { field: label })}>{t('system.take_unit_value')}</button>
  {/if}
  {#if error}<p id={id + '-error'} data-error role="status">{error}</p>{/if}
{/snippet}

<!-- The end of a form over a resource. `placed`: a field says the refusal. -->
{#snippet resourceEnd(settings: { readError?: ApiError; saveError?: ApiError; saved: boolean; saving: boolean },
  placed: boolean, disabled: boolean, description?: string, name?: string)}
  {#if settings.readError}<p role="status">{t('system.read_failed')}</p>{/if}
  {#if settings.saveError?.code === 'image_not_confirmed'}
    <p data-error role="status">{t('installer.image_not_confirmed')}</p>
  {:else if settings.saveError && !placed && !['limits_not_set', 'solar_mode_active', 'schedule_mode_active'].includes(settings.saveError.code)}
    <p data-error role="status">{t(installerWriteError(settings.saveError))}</p>
  {/if}
  {#if settings.saved}<p role="status">{t('shedding.saved')}</p>{/if}
  {@render saveButton(disabled, settings.saving, description, name)}
{/snippet}

<!-- In place of the form until its resource is read. -->
{#snippet resourceLoading(failed: boolean, online: boolean, retry: () => void)}
  {#if failed}
    <p role="status">{t('system.read_failed')}</p>
    <button type="button" disabled={!online} onclick={retry}>{t('setup.try_again')}</button>
  {:else}
    <p role="status">{t('app.loading')}</p>
  {/if}
{/snippet}

<form class="installer-form" method="post" {novalidate} {onsubmit}>
  {@render children()}
</form>

<style>
  form { display: grid; gap: 10px; align-items: start; }
  form :global(.buttons) { display: flex; flex-wrap: wrap; gap: 8px; }
  form :global(p), form :global(small) { margin: 0; color: var(--muted); overflow-wrap: anywhere; }
  form :global(p[data-warning]) { color: var(--ink); font-weight: 720; }
  form :global(p[data-warning="vehicle"]), form :global(p[data-notice]) { padding: 10px 12px; border-radius: var(--radius); background: var(--amber); color: var(--amberink); }
  form :global(p[data-error]) { padding: 10px 12px; border-radius: var(--radius); background: var(--red); color: var(--redink); }
  form :global([aria-invalid="true"]) { outline: 2px solid var(--redink); }
  form :global(label) { font-weight: 700; }
  /* A label or a heading with its help button. */
  form :global(.with-help) { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  form :global(.check) { display: flex; align-items: center; gap: 10px; min-height: var(--target); }
  form :global(.check input) { flex: none; width: 22px; height: 22px; }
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
