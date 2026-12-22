<script lang="ts">
  import { formatDuration } from './lib/charge';
  import { getLang, t } from './lib/i18n.svelte';
  import { unitKey, type MqttStatus, type Quantity } from './lib/mqtt';

  let { status, protocol, quantities, singlePhase }: {
    status: MqttStatus; protocol: string; quantities: Quantity[]; singlePhase: boolean;
  } = $props();
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const shown = $derived('grid_power_limit' in status.readings ? [...quantities, 'grid_power_limit' as const] : quantities);
  const age = (ms: number) => t('mqtt.age', { duration: formatDuration(ms / 1000) });
</script>

<section aria-labelledby="mqtt-status-title">
  <h3 id="mqtt-status-title">{t('mqtt.status')}</h3>
  <dl>
    <dt>{t('mqtt.status')}</dt>
    <dd>
      {t('mqtt.state.' + status.state)}
      {#if status.connected_for_ms !== null}({age(status.connected_for_ms)}){/if}
    </dd>
    {#if status.last_error}
      <dt>{t('mqtt.last_error')}</dt>
      <dd>
        {t('mqtt.error.' + status.last_error)}
        {#if status.last_error_age_ms !== null}({age(status.last_error_age_ms)}){/if}
        {#if status.last_error === 'protocol' && protocol === '5'}<br />{t('mqtt.try_311')}{/if}
      </dd>
    {/if}
    {#each shown as quantity (quantity)}
      {@const reading = status.readings[quantity]}
      <dt>{t(quantity === 'grid_current_l1' && singlePhase ? 'shedding.phase_current' : 'mqtt.' + quantity)}</dt>
      <dd>
        {#if !reading}
          {t('charge.missing')}
        {:else if reading.value_milli !== undefined}
          {t(quantity === 'grid_power_limit' ? 'unit.watts' : unitKey[quantity], { value: number.format(reading.value_milli / 1000) })} ({age(reading.age_ms)})
        {:else}
          {t('mqtt.reading.' + reading.error)} ({age(reading.age_ms)})
        {/if}
        {#if reading?.retained}<br /><small>{t('mqtt.retained_marker')}</small>{/if}
      </dd>
    {/each}
    <dt>{t('mqtt.dropped')}</dt>
    <dd>{t('mqtt.dropped_counts', {
      retained: number.format(status.dropped.retained), unknown: number.format(status.dropped.unknown_topic), oversized: number.format(status.dropped.oversized) })}</dd>
  </dl>
</section>

<style>
  section { margin-top: 14px; padding: 14px 16px; border: 1px solid var(--line); background: var(--paper); border-radius: var(--radius); }
  h3 { margin: 0 0 8px; font-size: 1.06rem; }
  dl { display: grid; grid-template-columns: fit-content(45%) minmax(0, 1fr); gap: 6px 16px; margin: 0; }
  dt { color: var(--muted); }
  dd { margin: 0; font-weight: 650; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
</style>
