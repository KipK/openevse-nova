<script lang="ts">
  import { untrack } from 'svelte';
  import SystemForm from './SystemForm.svelte';
  import { createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  // The status LEDs of the Wi-Fi board (page `display` of the API).
  let { connection }: { connection: ReturnType<typeof createConnection> } = $props();
  const light = createSystem(untrack(() => connection), undefined, 'led');
</script>

<SystemForm {connection} system={light} fields={['brightness_pct', 'rest_brightness_pct', 'rest_delay_s']} />
