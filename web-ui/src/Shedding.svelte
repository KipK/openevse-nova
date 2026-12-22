<script lang="ts">
  import Installer from './Installer.svelte';
  import SheddingEditor from './SheddingEditor.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
</script>

{#if connection.installer.unlocked}
  <SheddingEditor {connection} {now} />
{:else}
  <Installer {connection} {now} />
{/if}
