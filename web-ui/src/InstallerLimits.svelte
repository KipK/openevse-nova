<script lang="ts">
  import { untrack } from 'svelte';
  import { amount, wholeAmps } from './Amount.svelte';
  import InstallerForm, { saveButton } from './InstallerForm.svelte';
  import { createController } from './lib/controller.svelte';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { createLimits, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, shared, advance }: {
    connection: ReturnType<typeof createConnection>;
    /** The settings that the page already reads. */
    shared?: ReturnType<typeof createController>;
    advance?: () => void;
  } = $props();
  const controller = untrack(() => shared ?? createController(connection, ''));
  const limits = createLimits(untrack(() => connection));
  const disabled = $derived(!connection.health.installerActions || limits.saving || !limits.stored);
  const commissioning = $derived(limits.stored?.max_current_ma === null);
  const completed = $derived(!!advance && !commissioning && limits.stored?.saved === true);
  const down = $derived(connection.latest?.link === 'down' || connection.latest?.link === 'unsupported');
  const vehicle = $derived(connection.health.layer === 'charger' ? connection.latest?.vehicle_connected : null);
  const hardwareMax = $derived(connection.health.currentHidden ? null : connection.latest?.limits.controller_max_ma);
  // Up to what the charger can give. Never set, it starts at the lowest.
  const currents = $derived(wholeAmps(6000, controller.highest));
  const amps = (ma: number) => t('unit.amps', { value: formatNumber(ma / 1000) });
  const value = $derived(limits.value('max_current_ma') ?? currents[0]);
  const invalid = $derived(limits.saveError?.details.field === 'max_current_ma');
  const phases = $derived(limits.value('phases') ?? 1);
  const phasesInvalid = $derived(limits.saveError?.details.field === 'phases');
  const defaulted = $derived(limits.stored?.phases_defaulted === true);
  let phasesConfirmed = $state(false);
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
    limits.edit('max_current_ma', next);
  }

  async function submit(event: SubmitEvent) {
    event.preventDefault();
    if (disabled || limits.reading || completed
      || (commissioning && !confirmed) || (defaulted && !phasesConfirmed)) return;
    confirmed = false;
    phasesConfirmed = false;
    await limits.save(value, phases);
    if (!down && limits.saved && limits.stored?.saved && !limits.stored.apply_pending) advance?.();
  }
</script>

<InstallerForm onsubmit={submit}>
  {#if limits.stored}
    {@render amount(t('installer.max'), currents, 1000, value, amps, edit, disabled || completed)}
  {/if}
  {#if limits.changed('max_current_ma')}
    <p role="status">{t('system.changed_on_unit', {
      value: limits.stored?.max_current_ma == null ? t('charge.missing') : amps(limits.stored.max_current_ma),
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
    <p>{t('setup.controller_max', { current: hardwareMax == null ? t('charge.missing') : amps(hardwareMax) })}</p>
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
    <p role="status">{t(invalid ? 'installer.invalid_max' : phasesInvalid ? 'installer.invalid_phases' : installerWriteError(limits.saveError))}</p>
  {/if}
  {#if completed}
    <button class="primary" type="button" {disabled} onclick={advance}>{t('setup.continue')}</button>
  {:else}
    {@render saveButton(disabled || limits.reading || commissioning && !confirmed || defaulted && !phasesConfirmed, limits.saving)}
  {/if}
</InstallerForm>

<style>
  fieldset { margin: 0; padding: 0; border: 0; min-width: 0; }
  legend { padding: 0; margin-bottom: 5px; font-weight: 700; font-size: .93rem; }
  fieldset p { margin: 6px 0 0; color: var(--muted); font-size: .9rem; }
  .choice, .confirm { display: flex; align-items: center; gap: 8px; min-height: var(--target); }
</style>
