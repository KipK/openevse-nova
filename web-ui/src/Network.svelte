<script lang="ts">
  import { untrack } from 'svelte';
  import Installer from './Installer.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import SystemForm from './SystemForm.svelte';
  import WifiEditor from './WifiEditor.svelte';
  import { pageAccess } from './lib/access';
  import { t } from './lib/i18n.svelte';
  import { createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const system = createSystem(untrack(() => connection));
  // The names say which web sites Nova trusts: they need the password on an open page too.
  const names = createSystem(untrack(() => connection), () => true, 'host-names');
  const allowed = pageAccess(untrack(() => connection));
</script>

<WifiEditor {connection} resource={system} />
<SystemForm {connection} {system} fields={['hostname', 'sntp_server']} />
{#if connection.installer.unlocked}
  <section class="card">
    <SystemForm {connection} system={names} fields={['extra_host_names']} />
  </section>
{:else if allowed()}
  <Installer {connection} {now} title={t('installer.extra_host_names')} />
{/if}
<InstallerActions {connection} {now} actions={['ap-password', 'restart']} />
