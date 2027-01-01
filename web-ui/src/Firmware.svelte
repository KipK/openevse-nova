<script lang="ts">
  import FirmwareUpdate from './FirmwareUpdate.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import SettingsFile from './SettingsFile.svelte';
  import { t } from './lib/i18n.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
</script>

<FirmwareUpdate {connection} {now} />
<SettingsFile {connection} {now} />
{#if !connection.firmware.active}
  <section class="card">
    <h2>{t('installer.actions')}</h2>
    <InstallerActions {connection} {now} actions={['restart', 'controller-restart', 'factory-reset']} />
  </section>
{/if}
