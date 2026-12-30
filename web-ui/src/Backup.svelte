<script lang="ts">
  import { onDestroy } from 'svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { compare, readUnit, sections, toFile, write, type Change } from './lib/backup';
  import { t } from './lib/i18n.svelte';
  import { installerError, installerWriteError, uncertain } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  // The settings as a file, and back. The file lives in this component only, which goes with the page and with the session.
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  let text = '';
  /** The changes shown, that Restore sends. */
  let changes = $state.raw<Change[]>([]);
  let busy = $state(false);
  let message = $state('');
  let gone = false;
  onDestroy(() => { gone = true; });
  const disabled = $derived(!connection.health.installerActions || busy);

  /** One task at a time, that gives the message to show. What it throws is a read that failed. */
  async function run(task: () => Promise<string>) {
    // A second press can come before the button is drawn as disabled.
    if (busy) return;
    busy = true;
    message = t('auth.busy');
    message = await task().catch(() => t('system.read_failed'));
    busy = false;
  }

  const download = () => run(async () => {
    const unit = await readUnit(connection.api);
    if (unit.lost) throw unit;
    const link = document.createElement('a');
    link.href = URL.createObjectURL(new Blob([toFile(unit)]));
    link.download = `${connection.info?.hostname ?? 'nova'}-${new Date().toISOString().slice(0, 10)}.json`;
    if (!gone) link.click();
    setTimeout(() => URL.revokeObjectURL(link.href), 60_000);
    return '';
  });

  /** Compares the file with the charger again. Gives the message that says why there is nothing to restore, or ''. */
  async function list() {
    const found = compare(text, await readUnit(connection.api));
    if (typeof found === 'string') {
      changes = [];
      return t(found);
    }
    changes = found;
    return found.length ? '' : t('backup.same');
  }

  const choose = (event: Event & { currentTarget: HTMLInputElement }) => {
    const input = event.currentTarget;
    const [file] = input.files!;
    // The same file can be chosen again.
    input.value = '';
    void run(async () => {
      changes = [];
      text = await file.text();
      return list();
    });
  };

  const restore = (event: SubmitEvent) => {
    event.preventDefault();
    void run(send);
  };

  function stop(change: Change, why: string) {
    changes = [];
    return t('backup.stopped', { page: t(sections[change.name]), why });
  }

  async function send() {
    const shown = JSON.stringify(changes);
    const nothing = await list();
    if (nothing) return nothing;
    if (JSON.stringify(changes) !== shown) return t('backup.changed');
    for (const [index, change] of changes.entries()) {
      if (gone) break;
      if (connection.latest?.mode !== 'off') {
        const why = t('backup.off_first');
        return index ? stop(change, why) : why;
      }
      try {
        await write(connection.api, change);
      } catch (reason) {
        const error = installerError(reason);
        const why = t(uncertain(error) ? 'installer.action_unknown' : installerWriteError(error), { count: Number(error.details.over_bytes) || 0 });
        return stop(change, `${why} ${error.details.field ?? ''}`);
      }
    }
    changes = [];
    return t('backup.done');
  }
</script>

<section class="card">
  <InstallerForm onsubmit={restore}>
    <h2>{t('backup.title')}</h2>
    <p>{t('backup.without')}</p>
    <button type="button" {disabled} onclick={download}>{t('backup.download')}</button>
    <label for="backup-file">{t('backup.file')}</label>
    <input id="backup-file" type="file" accept=".json" {disabled} onchange={choose} />
    {#each changes as { name, fields } (name)}
      <p>
        <strong>{t(sections[name])}</strong>
        {#each fields as [field, from, to] (field)}<small>{field}: {from} → {to}</small>{/each}
        {#if name === 'shedding' && fields.some(([field, , to]) => field === 'enabled' && to === 'false')}{t('backup.shedding_off')}{/if}
      </p>
    {/each}
    {#if changes.length}<button class="primary" type="submit" {disabled}>{t('backup.restore')}</button>{/if}
    {#if message}<p data-notice role="status">{message}</p>{/if}
  </InstallerForm>
</section>

<style>
  small { display: block; }
</style>
