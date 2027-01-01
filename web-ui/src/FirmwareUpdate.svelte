<script lang="ts">
  import Help from './Help.svelte';
  import InstallerForm, { selectField } from './InstallerForm.svelte';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { readDescriptor, type UpdateImage } from './lib/firmware.svelte';
  import { channelOf, channels, mayBeOlder, notesUrl, readLatest, type Channel, type Latest } from './lib/releases';
  import { pinFormat } from './lib/installer.svelte';
  import { sendCredential } from './lib/api';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const update = $derived(connection.firmware);
  const open = $derived(connection.info?.open_pages?.includes('firmware') ?? false);
  const enabled = $derived(connection.health.installerActions && (open || connection.installer.unlocked)
    && !update.active && !update.remaining(now));
  let chosen = $state.raw<{ file: File; descriptor: Awaited<ReturnType<typeof readDescriptor>> }>();
  let descriptorError = $state(false);
  let reading = $state(false);
  let invalidPin = $state(false);
  let selection = 0;
  let sent: typeof chosen;
  // The site's file once read, `busy` while it is asked, `failed` when it gave none.
  let found = $state.raw<Latest | 'busy' | 'failed'>();
  const build = $derived(connection.info?.build);
  // That of the running version until the user chooses one. Not stored.
  let picked = $state<Channel>();
  const channel = $derived(picked ?? channelOf(build ?? ''));
  // What the channel holds, when it is not what runs.
  const offered = $derived(typeof found === 'object' && build !== undefined && found[channel] !== build ? found[channel] : undefined);
  /** What the dialog asks to confirm. */
  let asked = $state.raw<UpdateImage>();
  let pin = $state<HTMLInputElement>();
  let dialog: HTMLDialogElement;

  $effect(() => {
    if (connection.installer.unlocked && update.error?.unauthorized) update.clearError();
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

  async function check() {
    update.clearError();
    found = 'busy';
    found = await readLatest().catch(() => 'failed');
  }

  function prepare(image: UpdateImage | undefined) {
    if (!enabled || !image) return;
    invalidPin = false;
    asked = image;
    dialog.showModal();
  }

  function confirm(event: SubmitEvent) {
    event.preventDefault();
    const image = asked;
    // An open page has no password field.
    if (!enabled || !image || !dialog.open || (!open && !pin)) return;
    invalidPin = !!pin && !pinFormat.test(pin.value);
    if (invalidPin) {
      pin!.focus();
      return;
    }
    const previous = build;
    const start = (password: string | null) => {
      dialog.close();
      return update.upload(image, password, previous);
    };
    if (open) void start(null);
    else void sendCredential(pin!, start);
    // Only a file is put back after a refusal.
    sent = typeof image === 'string' ? undefined : chosen;
    if (sent) chosen = undefined;
  }

  function clearPassword() { if (pin) pin.value = ''; }

  const foreign = $derived(typeof asked === 'object' && asked.foreign);

  function amps(value: number | null | undefined) {
    return value == null ? t('charge.missing') : t('unit.amps', { value: formatNumber(value / 1000) });
  }
</script>

{#if !update.active}
  <section class="card">
    <InstallerForm onsubmit={event => event.preventDefault()}>
      <div class="with-help">
        <h2>{t('update.online')}</h2>
        <Help topic="update" label={t('update.online')} />
      </div>
      <p>{t('update.online_hint')}</p>
      {@render selectField('update-channel', undefined, t('update.channel'), undefined, channel,
        channels.map(name => [name, t('update.' + name)]), build === undefined, false, name => { picked = name as Channel; })}
      <button type="button" disabled={build === undefined || found === 'busy'} onclick={check}>{t(found === 'busy' ? 'auth.busy' : 'update.check')}</button>
      {#if offered}
        <p role="status">{t('update.available', { version: offered })} <a href={notesUrl(offered)} target="_blank" rel="noopener noreferrer">{t('update.notes')}</a></p>
        {#if channelOf(offered) !== 'stable'}<p data-notice role="status">{t('update.test_version')}</p>{/if}
        {#if mayBeOlder(offered, build!)}<p data-notice role="status">{t('update.may_be_older')}</p>{/if}
        <button class="primary" type="button" disabled={!enabled} onclick={() => prepare(offered)}>{t('update.install_version', { version: offered })}</button>
      {:else if found === 'failed'}
        <p data-notice role="status">{t('update.check_failed')}</p>
      {:else if typeof found === 'object'}
        <p role="status">{t('update.up_to_date')}</p>
      {/if}
    </InstallerForm>
  </section>
  <section class="card">
    <InstallerForm onsubmit={event => {
      event.preventDefault();
      prepare(chosen && { file: chosen.file, foreign: chosen.descriptor.foreign });
    }}>
      <h2>{t('update.manual')}</h2>
      <p>{t('update.manual_hint')}</p>
      <label for="update-file">{t('update.file')}</label>
      <input id="update-file" type="file" accept=".bin,application/octet-stream" disabled={!enabled} onchange={select} />
      {#if reading}
        <p role="status">{t('update.reading')}</p>
      {:else if descriptorError}
        <p role="status">{t('update.descriptor_error')}</p>
      {:else if chosen}
        <p>{t('update.image', { project: chosen.descriptor.project || t('charge.missing'), version: chosen.descriptor.version || t('charge.missing') })}</p>
      {/if}
      <button type="submit" disabled={!enabled || !chosen}>{t('update.review')}</button>
    </InstallerForm>
  </section>
{/if}

<dialog bind:this={dialog} aria-labelledby="update-confirm-title" onclose={clearPassword}>
  <InstallerForm onsubmit={confirm}>
    <h2 id="update-confirm-title">{t(foreign ? 'update.foreign_title' : 'update.confirm_title')}</h2>
    {#if foreign}
      <dl>
        <div><dt>{t('details.cap.controller_max')}</dt><dd>{amps(connection.health.currentHidden ? null : connection.latest?.limits.controller_max_ma)}</dd></div>
        <div><dt>{t('installer.limits')}</dt><dd>{amps(connection.latest?.limits.installer_max_ma || null)}</dd></div>
      </dl>
      <p>{t('update.foreign_warning')}</p>
    {:else}
      {#if typeof asked === 'string'}<p>{t('update.available', { version: asked })}</p>{/if}
      <p>{t('update.confirm_warning')}</p>
    {/if}
    {#if !open}
      <label for="update-pin">{t('auth.pin')}</label>
      <input id="update-pin" type="password" autocomplete="current-password" bind:this={pin} disabled={!enabled}
        aria-invalid={invalidPin} aria-describedby={invalidPin ? 'update-pin-error' : undefined}
        autocapitalize="none" spellcheck="false" oninput={() => { invalidPin = false; }} />
      {#if invalidPin}<p id="update-pin-error" role="status">{t('auth.format')}</p>{/if}
    {/if}
    <div class="buttons">
      <button type="button" onclick={() => { clearPassword(); dialog.close(); }}>{t('installer.cancel')}</button>
      <button class="primary" type="submit" disabled={!enabled || !asked}>{t('update.install')}</button>
    </div>
  </InstallerForm>
</dialog>

<style>
  dialog { min-width: 0; padding: 14px 16px; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); color: var(--ink); }
  dialog { max-width: min(460px, calc(100vw - 48px)); }
  dialog::backdrop { background: color-mix(in srgb, var(--ink) 45%, transparent); }
  h2 { margin: 0; }
  dialog h2 { font-size: 1.25rem; }
  dl { display: flex; flex-wrap: wrap; gap: 12px; margin: 0; }
  dl div { flex: 1 1 140px; }
  dt { color: var(--muted); }
  dd { margin: 4px 0 0; font-weight: 720; }
</style>
