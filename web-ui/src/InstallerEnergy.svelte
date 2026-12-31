<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { pageAccess } from './lib/access';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { installerError, installerWriteError } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  type Meter = { total_wh: number; import_allowed: boolean; controller_total_wh: number | null; import_wh: number | null };

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const path = '/api/v1/installer/energy';
  const allowed = pageAccess(untrack(() => connection));
  let meter = $state.raw<Meter>();
  let reading = $state(false);
  let busy = $state(false);
  let confirming = $state<'import' | 'reset'>();
  let notice = $state('');
  let failure = $state('');
  // session_changing can be a false refusal (a late $GU leaves little time for a fresh status reading) and a busy
  // read slot frees itself within 5 s: both are retried from the same confirmation, never a final refusal.
  let retryable = $state(false);
  const disabled = $derived(!connection.health.installerActions || busy);
  const kwh = (wh: number) => t('unit.energy', { value: formatNumber(wh / 1000) });
  const canImport = $derived(meter?.import_allowed === true && meter.controller_total_wh !== null && meter.import_wh !== null);

  async function read() {
    reading = true;
    try {
      meter = await connection.api.installer<Meter>('GET', path);
      if (failure === 'system.read_failed') failure = '';
    } catch (error) {
      if (installerError(error).code !== 'not_sent') failure = 'system.read_failed';
    } finally {
      reading = false;
    }
  }

  async function send(action: 'import' | 'reset') {
    const current = meter;
    if (disabled || !current || (action === 'import' && !canImport)) return;
    busy = true;
    notice = failure = '';
    retryable = false;
    try {
      await connection.api.installer('POST', `${path}/${action}`,
        action === 'import' ? { controller_total_wh: current.controller_total_wh } : { confirm: 'energy-reset' });
      confirming = undefined;
      notice = 'energy.done';
    } catch (error) {
      const { code } = installerError(error);
      if (code === 'controller_total_changed') notice = 'energy.changed';
      else if (code === 'session_changing' || code === 'busy') {
        retryable = true;
        failure = code === 'busy' ? 'energy.busy' : 'energy.session_changing';
      } else {
        confirming = undefined;
        failure = code === 'image_not_confirmed' ? 'installer.image_not_confirmed' : code === 'import_not_allowed' ? 'energy.import_done' : code === 'link_not_ready' ? 'energy.link_not_ready'
          : code === 'save_pending' ? 'energy.save_pending' : installerWriteError(installerError(error));
      }
    }
    await read();
    busy = false;
  }

  async function enter(action: 'import' | 'reset') {
    notice = failure = '';
    retryable = false;
    confirming = action;
    // A fresh preview: the controller total is read again when the confirmation opens.
    if (action === 'import') await read();
  }

  function focusPanel(panel: HTMLElement) {
    panel.focus();
  }

  $effect(() => {
    if (untrack(() => meter) === undefined && connection.health.installerActions && allowed()) void read();
  });
</script>

<InstallerForm onsubmit={event => event.preventDefault()}>
  {#if meter}
    <p class="total"><span>{t('energy.total')}</span> <strong>{kwh(meter.total_wh)}</strong></p>
    {#if confirming === 'import' && canImport}
      <div class="panel" role="group" aria-label={t('energy.import')} tabindex="-1" {@attach focusPanel}>
      <p>{t('energy.controller_total')} <strong>{kwh(meter.controller_total_wh!)}</strong></p>
      <p>{t('energy.new_total')} <strong>{kwh(meter.import_wh!)}</strong></p>
      <p>{t('energy.import_note')}</p>
      <button class="primary" type="button" {disabled} onclick={() => send('import')}>{t(retryable ? 'energy.retry' : 'energy.import_confirm')}</button>
      <button type="button" {disabled} onclick={() => { confirming = undefined; notice = failure = ''; retryable = false; }}>{t('installer.cancel')}</button>
      </div>
    {:else if confirming === 'reset'}
      <div class="panel" role="group" aria-label={t('energy.reset')} tabindex="-1" {@attach focusPanel}>
      <p data-warning>{t('energy.reset_warning')}</p>
      <button class="danger" type="button" {disabled} onclick={() => send('reset')}>{t(retryable ? 'energy.retry' : 'energy.reset_confirm')}</button>
      <button type="button" {disabled} onclick={() => { confirming = undefined; notice = failure = ''; retryable = false; }}>{t('installer.cancel')}</button>
      </div>
    {:else}
      {#if !meter.import_allowed}
        <p>{t('energy.import_done')}</p>
      {:else if canImport}
        <p>{t('energy.controller_total')} <strong>{kwh(meter.controller_total_wh!)}</strong></p>
        <button type="button" {disabled} onclick={() => enter('import')}>{t('energy.import')}</button>
      {:else}
        <p>{t('energy.import_unreadable')}</p>
        <button type="button" disabled={disabled || reading} onclick={read}>{t('energy.reread')}</button>
      {/if}
      <button type="button" {disabled} onclick={() => enter('reset')}>{t('energy.reset')}</button>
    {/if}
  {:else if !failure}
    <p role="status">{t('app.loading')}</p>
  {/if}
  {#if notice}<p role="status">{t(notice)}</p>{/if}
  {#if failure}<p role="status">{t(failure)}</p>{/if}
  {#if !meter && failure}
    <button type="button" disabled={disabled || reading} onclick={read}>{t('setup.try_again')}</button>
  {/if}
</InstallerForm>

<style>
  .panel { display: grid; gap: 10px; }
  .panel:focus { outline: none; }
  .danger { background: var(--red) !important; color: var(--redink) !important; border-color: var(--redink) !important; }
  .total { display: flex; justify-content: space-between; gap: 10px; }
</style>
