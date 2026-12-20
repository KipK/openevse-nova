<script lang="ts">
  import Installer from './Installer.svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { t, getLang } from './lib/i18n.svelte';
  import { readDescriptor } from './lib/firmware.svelte';
  import { pinFormat } from './lib/installer.svelte';
  import { sendCredential, type ApiError } from './lib/api';
  import { formatDuration } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const update = $derived(connection.firmware);
  const remaining = $derived(update.remaining(now));
  const enabled = $derived(connection.health.installerActions && connection.installer.unlocked && !update.active && !remaining);
  const rolledBack = $derived(connection.health.layer !== 'browser' && connection.latest?.warnings.includes('last_update_failed'));
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const percent = $derived(new Intl.NumberFormat(getLang(), { style: 'percent' }).format(update.progress));
  let chosen = $state.raw<{ file: File; descriptor: Awaited<ReturnType<typeof readDescriptor>> }>();
  let descriptorError = $state(false);
  let reading = $state(false);
  let invalidPin = $state(false);
  let selection = 0;
  let sent: typeof chosen;
  let pin = $state<HTMLInputElement>();
  let dialog: HTMLDialogElement;

  $effect(() => {
    if (connection.installer.unlocked && update.error?.status === 401) update.clearError();
  });

  // A refusal for a running charge keeps the image selected: the user retries by hand, nothing is re-sent.
  $effect(() => {
    if (update.error?.code === 'charge_in_progress' && sent && !chosen) chosen = sent;
  });

  async function select(event: Event & { currentTarget: HTMLInputElement }) {
    update.clearError();
    const file = event.currentTarget.files?.[0];
    const current = ++selection;
    chosen = sent = undefined;
    descriptorError = false;
    reading = !!file;
    if (!file) return;
    try {
      const descriptor = await readDescriptor(file);
      if (current === selection) chosen = { file, descriptor };
    } catch {
      if (current === selection) descriptorError = true;
    } finally {
      if (current === selection) reading = false;
    }
  }

  function prepare(event: SubmitEvent) {
    event.preventDefault();
    if (!enabled || !chosen || !pin) return;
    invalidPin = !pinFormat.test(pin.value);
    if (invalidPin) {
      pin.focus();
      return;
    }
    dialog.showModal();
  }

  function confirm() {
    if (!enabled || !chosen || !dialog.open || !pin || !pinFormat.test(pin.value)) return;
    const { file, descriptor } = chosen;
    const build = connection.info?.build;
    void sendCredential(pin, value => {
      dialog.close();
      return update.upload(file, value, descriptor.foreign, build);
    });
    sent = chosen;
    chosen = undefined;
  }

  function clearPassword() { if (pin) pin.value = ''; }

  function amps(value: number | null | undefined) {
    return value == null ? t('charge.missing') : t('unit.amps', { value: number.format(value / 1000) });
  }

  function errorMessage(error: ApiError) {
    const failure = [
      'busy', 'charge_in_progress', 'too_many_clients', 'ota_unavailable', 'update_in_progress', 'image_not_confirmed',
      'confirmation_required', 'vehicle_connected', 'controller_state_unknown', 'invalid_image',
      'image_too_large', 'length_required', 'unsupported_media_type', 'invalid_body', 'pin_required',
      'storage_error', 'unauthorized', 'wrong_pin', 'pin_not_set', 'recovery_required', 'origin_rejected',
    ].includes(error.code) ? error.code : 'unknown';
    return t('update.error_' + failure, { reason: String(error.details.reason ?? ''),
      bytes: typeof error.details.max_bytes === 'number' ? number.format(error.details.max_bytes) : t('charge.missing') });
  }
</script>

<section>
  {#if connection.info && update.phase !== 'restarting'}
    <p>{t('update.running_version', { version: [connection.info.firmware_version, connection.info.build].filter(Boolean).join(' · ') })}</p>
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
  {:else}
    {#if remaining}
      <p role="timer">{t('auth.wait', { duration: formatDuration(remaining) })}</p>
    {:else if update.error}
      <p role="status">{errorMessage(update.error)}</p>
    {/if}
    {#if connection.installer.unlocked}
      <InstallerForm onsubmit={prepare}>
        <label for="update-file">{t('update.file')}</label>
        <input id="update-file" type="file" accept=".bin,application/octet-stream" disabled={!enabled} onchange={select} />
        {#if reading}
          <p role="status">{t('update.reading')}</p>
        {:else if descriptorError}
          <p role="status">{t('update.descriptor_error')}</p>
        {:else if chosen}
          <p>{t('update.image', { project: chosen.descriptor.project || t('charge.missing'), version: chosen.descriptor.version || t('charge.missing') })}</p>
        {/if}
        <label for="update-pin">{t('auth.pin')}</label>
        <input id="update-pin" type="password" autocomplete="current-password" bind:this={pin} disabled={!enabled}
          aria-invalid={invalidPin} aria-describedby={invalidPin ? 'update-pin-error' : undefined}
          autocapitalize="none" spellcheck="false" oninput={() => { invalidPin = false; }} />
        {#if invalidPin}<p id="update-pin-error" role="status">{t('auth.format')}</p>{/if}
        <button class="primary" type="submit" disabled={!enabled || !chosen}>{t('update.review')}</button>
      </InstallerForm>
    {/if}
  {/if}
</section>

{#if !connection.installer.unlocked && !update.active}
  <Installer {connection} {now} />
{/if}

<dialog bind:this={dialog} aria-labelledby="update-confirm-title" onclose={clearPassword}>
  <h2 id="update-confirm-title">{t(chosen?.descriptor.foreign ? 'update.foreign_title' : 'update.confirm_title')}</h2>
  {#if chosen?.descriptor.foreign}
    <dl>
      <div><dt>{t('update.controller_max')}</dt><dd>{amps(connection.health.currentHidden ? null : connection.latest?.limits.controller_max_ma)}</dd></div>
      <div><dt>{t('installer.limits')}</dt><dd>{amps(connection.latest?.limits.installer_max_ma || null)}</dd></div>
    </dl>
    <p>{t('update.foreign_warning')}</p>
  {:else}
    <p>{t('update.confirm_warning')}</p>
  {/if}
  <div class="buttons">
    <button type="button" onclick={() => { clearPassword(); dialog.close(); }}>{t('installer.cancel')}</button>
    <button class="primary" type="button" disabled={!enabled || !chosen} onclick={confirm}>{t('update.install')}</button>
  </div>
</dialog>

<style>
  section, dialog { min-width: 0; padding: 14px 16px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); color: var(--ink); }
  dialog { max-width: min(460px, calc(100vw - 48px)); }
  dialog::backdrop { background: color-mix(in srgb, var(--ink) 45%, transparent); }
  p { color: var(--muted); margin: 0 0 12px; overflow-wrap: anywhere; }
  h2 { margin: 0 0 12px; font-size: 1.25rem; }
  dl, .buttons { display: flex; flex-wrap: wrap; gap: 12px; }
  dl div { flex: 1 1 140px; }
  dt { color: var(--muted); }
  dd { margin: 4px 0 0; font-weight: 720; }
  button { min-height: var(--target); border: 1px solid var(--linestrong); border-radius: var(--radius); background: var(--paper); color: var(--ink); padding: 6px 12px; font: inherit; font-weight: 740; cursor: pointer; }
  button.primary { background: var(--lime); color: var(--limeink); }
  button:disabled { background: var(--bg); color: var(--muted); cursor: default; }
  progress { width: 100%; accent-color: var(--lime); }
</style>
