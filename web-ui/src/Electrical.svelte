<script lang="ts">
  import { untrack } from 'svelte';
  import ControllerRows from './ControllerRows.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import InstallerLimits from './InstallerLimits.svelte';
  import SystemForm from './SystemForm.svelte';
  import { createController } from './lib/controller.svelte';
  import { t } from './lib/i18n.svelte';
  import { createSystem } from './lib/system.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const voltage = createSystem(untrack(() => connection), undefined, 'voltage');
  // The hardware maximum also bounds the circuit.
  const controller = createController(untrack(() => connection), '');
</script>

{#snippet title(owner: 'nova' | 'controller')}
  <h2 id={'electrical-' + owner}>{t('electrical.' + owner)}</h2>
  <p>{t(`electrical.${owner}_hint`)}</p>
{/snippet}

<section aria-labelledby="electrical-nova">
  {@render title('nova')}
  <div class="card">
    <InstallerLimits {connection} shared={controller} />
    <SystemForm {connection} system={voltage} fields={['nominal_voltage_mv']} />
    <InstallerActions {connection} {now} actions={['restart']} />
  </div>
</section>
<section aria-labelledby="electrical-controller">
  {@render title('controller')}
  <ControllerRows {connection} shared={controller} rows={['max_current_ma', 'hardware_max_current_ma', 'service_level', 'cable_detection']} />
</section>

<style>
  section, .card { display: grid; grid-template-columns: minmax(0, 1fr); gap: 14px; }
  section + section { margin-top: 18px; }
  h2 { margin: 0; font-size: 1.3rem; }
  p { margin: -10px 0 0; color: var(--muted); }
</style>
