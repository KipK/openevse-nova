<script lang="ts">
  import { untrack } from 'svelte';
  import ControllerRows from './ControllerRows.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import InstallerLimits from './InstallerLimits.svelte';
  import SystemForm from './SystemForm.svelte';
  import { createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const voltage = createSystem(untrack(() => connection), undefined, 'voltage');
</script>

<InstallerLimits {connection} />
<SystemForm {connection} system={voltage} fields={['nominal_voltage_mv']} />
<InstallerActions {connection} {now} actions={['restart']} />
<ControllerRows {connection} rows={['max_current_ma', 'hardware_max_current_ma', 'service_level', 'cable_detection']} />
