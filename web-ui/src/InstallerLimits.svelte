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
    if (disabled || limits.reading || completed || value == null || value < 6000 || value > 80000 || (commissioning && !confirmed)) return;
    confirmed = false;
    await limits.save(value);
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
    <p id="installer-max-error" role="status">{t(invalid ? 'installer.invalid_max' : installerWriteError(limits.saveError))}</p>
  {/if}
  {#if completed}
    <button class="primary" type="button" {disabled} onclick={advance}>{t('setup.continue')}</button>
  {:else}
    <button class="primary" type="submit"
      disabled={disabled || limits.reading || value == null || commissioning && !confirmed}>{t(limits.saving ? 'auth.busy' : 'system.save')}</button>
  {/if}
</InstallerForm>

<style>
  .confirm { display: flex; align-items: center; gap: 8px; min-height: var(--target); }
</style>
