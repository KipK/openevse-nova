<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { t, getLang } from './lib/i18n.svelte';
  import { createLimits, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, advance }: { connection: ReturnType<typeof createConnection>; advance?: () => void } = $props();
  const limits = createLimits(untrack(() => connection));
  const disabled = $derived(!connection.health.installerActions || limits.saving || !limits.stored);
  const commissioning = $derived(limits.stored?.max_current_ma === null);
  const completed = $derived(!!advance && !commissioning && limits.stored?.saved === true);
  const down = $derived(connection.latest?.link === 'down' || connection.latest?.link === 'unsupported');
  const vehicle = $derived(connection.health.layer === 'charger' ? connection.latest?.vehicle_connected : null);
  const hardwareMax = $derived(connection.health.currentHidden ? null : connection.latest?.limits.controller_max_ma);
  const value = $derived(limits.value('max_current_ma'));
  const invalid = $derived(limits.saveError?.details.field === 'max_current_ma');
  const phases = $derived(limits.value('phases') ?? 1);
  const phasesInvalid = $derived(limits.saveError?.details.field === 'phases');
  const defaulted = $derived(limits.stored?.phases_defaulted === true && !commissioning);
  let phasesConfirmed = $state(false);
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const warning = $derived(down ? 'installer.commission_link' : vehicle == null ? 'installer.commission_unknown' :
    vehicle ? 'installer.commission_connected' : 'installer.commission_warning');
  // I12: the tick confirms the warning shown when it was given. A new wording (vehicle plugged, link down) clears it,
  // and the user must confirm the new warning.
  let confirmed = $derived.by(() => {
    void warning;
    return false;
  });

  function edit(next: number) {
    confirmed = false;
    limits.edit('max_current_ma', Number.isNaN(next) ? null : Math.round(next * 1000));
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || limits.reading || completed || value == null || value < 6000 || value > 80000
      || (commissioning && !confirmed) || (defaulted && !phasesConfirmed)) return;
    confirmed = false;
    phasesConfirmed = false;
    await limits.save(value, phases);
    if (!down && limits.saved && limits.stored?.saved && !limits.stored.apply_pending) advance?.();
  }
</script>

<InstallerForm onsubmit={submit}>
  <label for="installer-max">{t('installer.max')}</label>
  <input id="installer-max" type="number" min="6" max="80" step="0.001" required {disabled} readonly={completed}
    value={value == null ? '' : value / 1000}
    aria-invalid={invalid} aria-describedby={invalid ? 'installer-max-error' : undefined}
    oninput={event => edit(event.currentTarget.valueAsNumber)} />
  {#if limits.changed('max_current_ma')}
    <p role="status">{t('system.changed_on_unit', {
      value: limits.stored?.max_current_ma == null ? t('charge.missing') : number.format(limits.stored.max_current_ma / 1000),
    })}</p>
    <button type="button" {disabled} onclick={() => { confirmed = false; limits.useStored('max_current_ma'); }}>
      {t('system.take_unit_value')}
    </button>
  {/if}

  <fieldset aria-describedby="installer-phases-note">
    <legend>{t('installer.phases')}</legend>
    {#each [1, 3] as const as count (count)}
      <label class="choice"><input type="radio" name="phases" value={count} {disabled} checked={phases === count}
        onchange={() => { phasesConfirmed = false; limits.edit('phases', count); }} />
        {t('installer.phases.' + count)}</label>
    {/each}
    <p id="installer-phases-note">{t('installer.phases_note')}</p>
  </fieldset>
  {#if defaulted}
    <p id="phases-defaulted" role="status">{t('installer.phases_defaulted')}</p>
    <label class="confirm"><input type="checkbox" required {disabled} bind:checked={phasesConfirmed}
      aria-describedby="phases-defaulted" />{t('installer.phases_confirm')}</label>
  {/if}

  {#if advance}
    <p>{t('setup.controller_max', { current: hardwareMax == null ? t('charge.missing') : t('unit.amps', { value: number.format(hardwareMax / 1000) }) })}</p>
  {/if}
  {#if commissioning}
    <p id="commission-warning" data-warning={vehicle === true ? 'vehicle' : undefined}>
      {t(warning)}
    </p>
    <label class="confirm"><input type="checkbox" required {disabled} bind:checked={confirmed} aria-describedby="commission-warning" />
      {t('installer.commission_confirm')}</label>
  {/if}

  {#if limits.readError}<p role="status">{t('system.read_failed')}</p>{/if}
  {#if limits.stored?.saved === false}
    <p role="status">{t('installer.unsaved')}</p>
  {:else if limits.stored?.apply_pending}
    <p role="status">{t('installer.apply_pending')}</p>
  {:else if limits.saved}
    <p role="status">{t(down ? 'installer.saved_link' : 'installer.saved')}</p>
  {/if}
  {#if limits.saveError && limits.saveError.code !== 'stored_apply_pending'}
    <p id="installer-max-error" role="status">{t(invalid ? 'installer.invalid_max' : phasesInvalid ? 'installer.invalid_phases' : installerWriteError(limits.saveError))}</p>
  {/if}
  {#if completed}
    <button class="primary" type="button" {disabled} onclick={advance}>{t('setup.continue')}</button>
  {:else}
    <button class="primary" type="submit"
      disabled={disabled || limits.reading || value == null || commissioning && !confirmed || defaulted && !phasesConfirmed}>{t(limits.saving ? 'auth.busy' : 'system.save')}</button>
  {/if}
</InstallerForm>

<style>
  fieldset { margin: 0; padding: 0; border: 0; min-width: 0; }
  legend { padding: 0; margin-bottom: 5px; font-weight: 700; font-size: .93rem; }
  fieldset p { margin: 6px 0 0; color: var(--muted); font-size: .9rem; }
  .choice, .confirm { display: flex; align-items: center; gap: 8px; min-height: var(--target); }
</style>
