<script lang="ts">
  import InstallerLimits from './InstallerLimits.svelte';
  import InstallerSystem from './InstallerSystem.svelte';
  import InstallerActions from './InstallerActions.svelte';
  import InstallerEnergy from './InstallerEnergy.svelte';
  import { t } from './lib/i18n.svelte';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  let section = $state<'limits' | 'system' | 'energy' | 'actions'>();
  const sections = ['limits', 'system', 'energy', 'actions'] as const;
</script>

<div class="resources">
  {#each sections as item (item)}
    <section>
      <h2><button type="button" aria-expanded={section === item} aria-controls={'installer-' + item}
        onclick={() => section = section === item ? undefined : item}>{t('installer.' + item)}<span aria-hidden="true">{section === item ? '−' : '+'}</span></button></h2>
      <div id={'installer-' + item} hidden={section !== item}>
        {#if section === item}
          {#if item === 'limits'}
            <InstallerLimits {connection} />
          {:else if item === 'system'}
            <InstallerSystem {connection} {now} />
          {:else if item === 'energy'}
            <InstallerEnergy {connection} />
          {:else}
            <InstallerActions {connection} {now} />
          {/if}
        {/if}
      </div>
    </section>
  {/each}
</div>

<style>
  .resources { display: grid; gap: 12px; margin-block: 14px; }
  section { background: var(--paper); border: 1px solid var(--line); border-radius: var(--radius); min-width: 0; }
  h2 { margin: 0; }
  button { display: flex; justify-content: space-between; align-items: center; min-height: var(--target); width: 100%; padding: 8px 16px; border: 0; background: transparent; color: var(--ink); font: inherit; font-size: 1.06rem; text-align: start; cursor: pointer; }
  button span { color: var(--muted); }
  section > div { padding: 12px 16px 16px; border-top: 1px solid var(--line); }
</style>
