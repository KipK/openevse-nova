<script lang="ts">
  import Installer from './Installer.svelte';
  import MqttEditor from './MqttEditor.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
</script>

{#if connection.installer.unlocked}
  <MqttEditor {connection} />
{:else}
  <Installer {connection} {now} />
{/if}
