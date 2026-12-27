<script lang="ts">
  import { untrack } from 'svelte';
  import InstallerActions from './InstallerActions.svelte';
  import SystemForm from './SystemForm.svelte';
  import WifiEditor from './WifiEditor.svelte';
  import { createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const system = createSystem(untrack(() => connection));
</script>

<WifiEditor {connection} resource={system} />
<SystemForm {connection} {system} fields={['hostname', 'sntp_server']} />
<InstallerActions {connection} {now} actions={['ap-password', 'restart']} />
