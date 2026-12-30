<script lang="ts">
  import { untrack } from 'svelte';
  import Help from './Help.svelte';
  import InstallerForm, { resourceLoading } from './InstallerForm.svelte';
  import type { createConnection } from './lib/connection.svelte';
  import { createEditor } from './lib/editor.svelte';
  import { t } from './lib/i18n.svelte';
  import { installerWriteError } from './lib/system.svelte';

  type Access = {
    required: boolean; remote_start: boolean; reader_ok: boolean; record_ok: boolean;
    scan: { waiting: boolean; left_s: number | null; result: string | null };
    badges: string[];
  };

  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const path = '/api/v1/installer/rfid';
  // No form to fill: every control writes at once, and shows what Nova answered. A form of `true` enables them.
  const editor = createEditor<Access, true>(untrack(() => connection), path, () => true, () => null, () => {},
    document => document.scan.waiting);
  const view = editor.view;
  const refusals = ['badge_required', 'invalid_body', 'list_full', 'name_taken', 'reader_unavailable', 'scan_running',
    'settings_unreadable'];
  let name = $state('');
  let asking = $state(false);
  // The result of an addition stays on the charger until its restart: only that of a wait seen here is told. Seen, not
  // asked: the answer to the request may be lost.
  let seen = $state(false);
  $effect(() => {
    if (view.doc?.scan.waiting) seen = true;
  });

  function flags(required: boolean, remote_start: boolean) {
    asking = false;
    void editor.send('PUT', path, { required, remote_start });
  }

  /** The box keeps what Nova holds until it answers. Remote start is asked about first. */
  function turn(box: HTMLInputElement, send: (on: boolean) => void) {
    const on = box.checked;
    box.checked = !on;
    send(on);
  }

  async function add(event: SubmitEvent) {
    event.preventDefault();
    seen = false;
    if (await editor.send('POST', `${path}/scan`, { name })) name = '';
  }
</script>

<section class="card">
  <h2>{t('badge.title')}</h2>
  {#if view.doc}
    {@const doc = view.doc}
    <InstallerForm onsubmit={add}>
      <p data-error={doc.reader_ok ? undefined : ''}>{t(doc.reader_ok ? 'badge.ready' : 'badge.error.reader_unavailable')}</p>
      {#if !doc.record_ok}
        <p data-error>{t('badge.error.settings_unreadable')}</p>
        <button type="button" disabled={editor.disabled} onclick={() => flags(false, false)}>{t('badge.off')}</button>
      {:else}
        <label class="check"><input type="checkbox" checked={doc.required}
          disabled={editor.disabled || !doc.required && (!doc.reader_ok || !doc.badges.length)}
          onchange={event => turn(event.currentTarget, on => flags(on, false))} />{t('badge.required')}</label>
        {#if !doc.required && !doc.badges.length}<small>{t('badge.first')}</small>{/if}
        <div class="with-help">
          <label class="check"><input type="checkbox" checked={doc.remote_start} disabled={editor.disabled || !doc.required}
            onchange={event => turn(event.currentTarget, on => on ? asking = true : flags(true, false))} />{t('badge.remote')}</label>
          <Help topic="badge" label={t('badge.title')} />
        </div>
        {#if asking && doc.required}
          <p data-notice role="alert">{t('badge.warning')}</p>
          <div class="buttons">
            <button class="primary" type="button" disabled={editor.disabled} onclick={() => flags(true, true)}>{t('badge.allow')}</button>
            <button type="button" onclick={() => asking = false}>{t('installer.cancel')}</button>
          </div>
        {/if}
        <ul>
          {#each doc.badges as badge (badge)}
            <li><span>{badge}</span> <button type="button" disabled={editor.disabled} aria-label={`${t('badge.remove')} ${badge}`}
              onclick={() => editor.send('POST', `${path}/remove`, { name: badge })}>{t('badge.remove')}</button></li>
          {/each}
        </ul>
        {#if doc.scan.waiting}
          <p data-notice role="timer">{t('badge.present', { left: doc.scan.left_s ?? 0 })}</p>
          <button type="button" disabled={editor.disabled} onclick={() => editor.send('POST', `${path}/cancel`, {})}>{t('installer.cancel')}</button>
        {:else}
          <label for="badge-name">{t('badge.name')}</label>
          <input id="badge-name" required maxlength="20" autocomplete="off" disabled={editor.disabled} bind:value={name} />
          <button class="primary" type="submit" disabled={editor.disabled || !doc.reader_ok}>{t('badge.add')}</button>
        {/if}
        <p role="status">{seen && doc.scan.result ? t('badge.result.' + doc.scan.result) : ''}</p>
      {/if}
      {#if view.saveError && view.saveError.code !== 'not_found'}
        <p data-error role="status">{t(refusals.includes(view.saveError.code)
          ? 'badge.error.' + view.saveError.code : installerWriteError(view.saveError))}</p>
      {/if}
      {#if view.readError}<p role="status">{t('system.read_failed')}</p>{/if}
    </InstallerForm>
  {:else}
    {@render resourceLoading(view.readError, editor.online, () => view.readError = false)}
  {/if}
</section>

<style>
  section { margin-bottom: var(--gap); }
  ul { display: grid; gap: 8px; margin: 0; padding: 0; list-style: none; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 10px; overflow-wrap: anywhere; }
</style>
