<script lang="ts">
  import { formatDuration } from './lib/charge';
  import { t, formatNumber } from './lib/i18n.svelte';
  import type { MqttStatus } from './lib/mqtt';

  let { status, protocol, elapsedMs }: { status: MqttStatus; protocol: string; elapsedMs: number } = $props();
  const age = (ms: number) => t('mqtt.age', { duration: formatDuration((ms + elapsedMs) / 1000) });
</script>

<section aria-labelledby="mqtt-status-title">
  <h2 id="mqtt-status-title">{t('mqtt.status')}</h2>
  <dl>
    <dt>{t('mqtt.status')}</dt>
    <dd>
      {t('mqtt.state.' + status.state)}
      {#if status.connected_for_ms !== null}({age(status.connected_for_ms)}){/if}
      {#if status.commands_refused}<br />{t('mqtt.commands_refused')}{/if}
    </dd>
    {#if status.last_error}
      <dt>{t('mqtt.last_error')}</dt>
      <dd>
        {t('mqtt.error.' + status.last_error)}
        {#if status.last_error_age_ms !== null}({age(status.last_error_age_ms)}){/if}
        {#if status.last_error === 'protocol' && protocol === '5'}<br />{t('mqtt.try_311')}{/if}
      </dd>
    {/if}
    <dt>{t('mqtt.dropped')}</dt>
    <dd>{t('mqtt.dropped_counts', {
      retained: formatNumber(status.dropped.retained), unknown: formatNumber(status.dropped.unknown_topic), oversized: formatNumber(status.dropped.oversized) })}</dd>
  </dl>
</section>

<style>
  section { margin-top: 14px; padding: 14px 16px; border: 1px solid var(--line); background: var(--paper); border-radius: var(--radius); }
  h2 { margin: 0 0 8px; font-size: 1.06rem; }
  dl { display: grid; grid-template-columns: fit-content(45%) minmax(0, 1fr); gap: 6px 16px; margin: 0; }
  dt { color: var(--muted); }
  dd { margin: 0; font-weight: 650; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
</style>
