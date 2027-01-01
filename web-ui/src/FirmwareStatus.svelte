<script lang="ts">
  import { t, getLocale, formatNumber } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { published } from './lib/help';
  import type { ApiError } from './lib/api';
  import type { createConnection } from './lib/connection.svelte';

  // What the Firmware page says to everyone: the versions and how an update goes.
  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const update = $derived(connection.firmware);
  const remaining = $derived(update.remaining(now));
  const rolledBack = $derived(connection.health.layer !== 'browser' && connection.latest?.warnings.includes('last_update_failed'));
  const percent = $derived(new Intl.NumberFormat(getLocale(), { style: 'percent' }).format(update.progress));

  function phaseKey() {
    if (update.phase === 'asking') return 'auth.busy';
    if (update.phase === 'restarting' && update.foreign) return 'update.foreign_restarting';
    return 'update.' + update.phase;
  }

  // Grouped by what the user does: wait, check the charger's Internet, or try later.
  function downloadError(reason: string) {
    if (reason === 'not_published') return 'download_missing';
    return ['dns', 'tcp', 'timeout'].includes(reason) ? 'download_unreached' : 'download_failed';
  }

  function errorMessage(error: ApiError) {
    const failure = [
      'busy', 'charge_in_progress', 'too_many_clients', 'ota_unavailable', 'update_in_progress', 'image_not_confirmed',
      'confirmation_required', 'vehicle_connected', 'controller_state_unknown', 'invalid_image',
      'image_too_large', 'length_required', 'unsupported_media_type', 'invalid_body', 'pin_required',
      'storage_error', 'unauthorized', 'wrong_pin', 'pin_not_set', 'recovery_required', 'origin_rejected', 'clock_not_set',
    ].includes(error.code) ? error.code : 'unknown';
    const reason = String(error.details.reason ?? '');
    const key = error.code === 'download_failed' ? downloadError(reason) : failure;
    return t('update.error_' + key, { reason,
      bytes: typeof error.details.max_bytes === 'number' ? formatNumber(error.details.max_bytes) : t('charge.missing') });
  }
</script>

<section>
  {#if connection.info && update.phase !== 'restarting'}
    <p>{t('update.running_version', { version: published.test(connection.info.build) ? connection.info.build
      : [connection.info.firmware_version, connection.info.build].filter(Boolean).join(' · ') })}</p>
    {#if connection.info.controller}<p>{t('update.controller_version', { version: connection.info.controller.firmware })}</p>{/if}
  {/if}
  {#if rolledBack && !update.active}
    <p role="status">{t('warning.last_update_failed')}</p>
  {/if}
  {#if update.active}
    <p role="status">{t(phaseKey())}</p>
    {#if update.phase === 'uploading' || (update.phase === 'running' && update.progress)}
      <progress aria-label={t('update.' + update.phase)} value={update.progress} max="1"></progress>
      <p>{percent}</p>
    {/if}
  {:else if remaining}
    <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
  {:else if update.error}
    <p role="status">{errorMessage(update.error)}</p>
  {:else if update.outcome}
    <p role="status">{t('update.' + update.outcome)}</p>
  {/if}
</section>

<style>
  section { min-width: 0; padding: 14px 16px; margin-bottom: 14px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); }
  p { color: var(--muted); margin: 0; overflow-wrap: anywhere; }
  progress { width: 100%; accent-color: var(--lime); }
</style>
