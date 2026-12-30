<script lang="ts">
  import Backup from './Backup.svelte';
  import Gate from './Gate.svelte';
  import InstallerForm from './InstallerForm.svelte';
  import { t } from './lib/i18n.svelte';
  import type { createConnection } from './lib/connection.svelte';

  // The settings file always needs a session, and Firmware can be open without one: the login comes on request only.
  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  let asked = $state(false);
  /** A page that is never open. */
  const page = 'access';
</script>

{#if asked || connection.installer.unlocked}
  <Gate {connection} {now} {page}><Backup {connection} /></Gate>
{:else}
  <section class="card">
    <InstallerForm onsubmit={event => { event.preventDefault(); asked = true; }}>
      <h2>{t('backup.title')}</h2>
      <button type="submit">{t('auth.login')}</button>
    </InstallerForm>
  </section>
{/if}
