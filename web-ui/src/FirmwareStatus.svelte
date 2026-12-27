<script lang="ts">
  import { t, getLang, formatNumber } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import type { ApiError } from './lib/api';
  import type { createConnection } from './lib/connection.svelte';

  // What the Firmware page says to everyone: the versions and how an update goes.
  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const update = $derived(connection.firmware);
  const remaining = $derived(update.remaining(now));
  const rolledBack = $derived(connection.health.layer !== 'browser' && connection.latest?.warnings.includes('last_update_failed'));
  const percent = $derived(new Intl.NumberFormat(getLang(), { style: 'percent' }).format(update.progress));

  function errorMessage(error: ApiError) {
    const failure = [
      'busy', 'charge_in_progress', 'too_many_clients', 'ota_unavailable', 'update_in_progress', 'image_not_confirmed',
      'confirmation_required', 'vehicle_connected', 'controller_state_unknown', 'invalid_image',
      'image_too_large', 'length_required', 'unsupported_media_type', 'invalid_body', 'pin_required',
      'storage_error', 'unauthorized', 'wrong_pin', 'pin_not_set', 'recovery_required', 'origin_rejected',
    ].includes(error.code) ? error.code : 'unknown';
    return t('update.error_' + failure, { reason: String(error.details.reason ?? ''),
      bytes: typeof error.details.max_bytes === 'number' ? formatNumber(error.details.max_bytes) : t('charge.missing') });
  }
</script>

<section>
  {#if connection.info && update.phase !== 'restarting'}
    <p>{t('update.running_version', { version: [connection.info.firmware_version, connection.info.build].filter(Boolean).join(' · ') })}</p>
    {#if connection.info.controller}<p>{t('update.controller_version', { version: connection.info.controller.firmware })}</p>{/if}
  {/if}
  {#if rolledBack && !update.active}
    <p role="status">{t('warning.last_update_failed')}</p>
  {/if}
  {#if update.active}
    <p role="status">{t(update.phase === 'restarting' && update.foreign ? 'update.foreign_restarting' : 'update.' + update.phase)}</p>
    {#if update.phase === 'uploading'}
      <progress aria-label={t('update.uploading')} value={update.progress} max="1"></progress>
      <p>{percent}</p>
    {/if}
  {:else if remaining}
    <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
  {:else if update.error}
    <p role="status">{errorMessage(update.error)}</p>
  {/if}
</section>

<style>
  section { min-width: 0; padding: 14px 16px; margin-bottom: 14px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); }
  p { color: var(--muted); margin: 0; overflow-wrap: anywhere; }
  progress { width: 100%; accent-color: var(--lime); }
</style>
