<script lang="ts">
  import FirmwareUpdate from './FirmwareUpdate.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
</script>

<FirmwareUpdate {connection} {now} />
{#if !connection.firmware.active}
  <InstallerActions {connection} {now} actions={['controller-restart', 'restart', 'factory-reset']} />
{/if}
