<script lang="ts">
  import { formatDuration } from './lib/charge';
  import { capSources, type createConnection } from './lib/connection.svelte';
  import { energyView, measurementView, voltageSource } from './lib/health';
  import { getLang, t } from './lib/i18n.svelte';
  import { gateKey, pausedByShedding } from './lib/shedding';

  let { connection, now, amps, chargingElapsed }: {
    connection: ReturnType<typeof createConnection>;
    now: number;
    amps: (value: number | null) => string;
    chargingElapsed: number;
  } = $props();

  const state = $derived(connection.latest);
  const health = $derived(connection.health);
  const hasCurrent = $derived(!health.currentHidden);
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const timeOfDay = $derived(new Intl.DateTimeFormat(getLang(), { hour: 'numeric', minute: '2-digit', second: '2-digit' }));
  const voltageLabel = $derived.by(() => {
    const source = voltageSource(state?.measurements);
    if (source === 'nominal') return t('details.voltage_configured');
    if (source !== 'measured') return null;
    const seconds = (state?.measurements.voltage_mv?.age_ms ?? 0) / 1000;
    if (seconds < 60) return t('details.voltage_measured_now');
    return seconds < 3600 ? t('details.voltage_measured_min', { minutes: Math.floor(seconds / 60) })
      : t('details.voltage_measured_hours', { hours: Math.floor(seconds / 3600) });
  });
  const missing = $derived(t('charge.missing'));
  const measurements = [
    { field: 'current_ma', label: 'charge.current', format: (value: number) => amps(value) },
    { field: 'voltage_mv', label: 'details.voltage', format: (value: number) => t('unit.voltage', { value: Math.round(value / 1000) }) },
    { field: 'power_w', label: 'charge.power', format: (value: number) => t('unit.kw_value', { value: number.format(value / 1000) }) },
  ];
  const session = [
    { label: 'charge.energy', value: () => state?.energy.session_wh, format: (value: number) => t('unit.energy', { value: number.format(value / 1000) }) },
    { label: 'charge.time', value: () => state?.energy.session_charge_time_s, format: (value: number) => formatDuration(value + chargingElapsed) },
  ];
</script>

{#if health.banner}
  <p>{t(health.banner.key)}</p>
{/if}
{#if health.greyedAsOfMs !== null}
  <p>{t('charge.as_of', { time: timeOfDay.format(health.greyedAsOfMs) })}</p>
{/if}

<h3>{t('details.caps')}</h3>
<dl class:historical={health.layer === 'browser'}>
  <div>
    <dt>{t('charge.allowed')}</dt>
    <dd>{amps(health.allowedMaxMa)}</dd>
  </div>
  {#each capSources as cap (cap)}
    <div class:binding={health.layer === 'charger' && cap === state?.limits.binding}>
      <dt>{t(cap === 'load_shedding' && state && pausedByShedding(state) ? 'shedding.room_left' : `details.cap.${cap}`)}</dt>
      {#if hasCurrent}
        <dd>{amps(state?.limits.caps[cap] ?? null)}</dd>
      {:else}
        <dd aria-hidden="true"></dd>
      {/if}
    </div>
  {/each}
  <div>
    <dt>{t('charge.chosen')}</dt>
    <dd>{amps(hasCurrent ? state?.limits.user_limit_ma ?? null : null)}</dd>
  </div>
</dl>

<h3>{t('details.gates')}</h3>
{#if state?.closed_gates.length}
  <ul class:historical={health.layer !== 'charger'}>
    {#each state.closed_gates as gate (gate)}
      <li>{t(gateKey(gate, state))}</li>
    {/each}
  </ul>
{:else}
  <p>{state ? t('details.no_gates') : missing}</p>
{/if}

<h3>{t('details.readings')}</h3>
<dl>
  {#each measurements as measurement (measurement.field)}
    {@const raw = (measurement.field === 'current_ma' || measurement.field === 'power_w') && !hasCurrent ? null : state?.measurements[measurement.field] ?? null}
    {@const result = measurementView(health, raw)}
    <div class:historical={result.show === 'greyed'}>
      <dt>{t(measurement.label)}</dt>
      <dd>{result.show === 'none' ? missing : measurement.format(result.value)}</dd>
      {#if measurement.field === 'voltage_mv' && result.show !== 'none' && voltageLabel}
        <dd class="source">{voltageLabel}</dd>
      {/if}
      {#if result.show === 'greyed' && health.layer !== 'browser'}
        <dd class="source">{t('charge.age', { duration: formatDuration((result.ageMs + connection.elapsed(now)) / 1000) })}</dd>
      {/if}
    </div>
  {/each}
  {#each session as item (item.label)}
    {@const result = energyView(health, item.value())}
    <div class:historical={result.show === 'greyed'}>
      <dt>{t(item.label)}</dt>
      <dd>{result.show === 'none' ? missing : item.format(result.value)}</dd>
    </div>
  {/each}
  <div class:historical={health.layer === 'browser'}>
    <dt>{t('details.vehicle')}</dt>
    <dd>{state?.vehicle_connected == null ? missing : t(state.vehicle_connected ? 'details.yes' : 'details.no')}</dd>
  </div>
  <div class:historical={health.layer === 'browser'}>
    <dt>{t('details.fault')}</dt>
    <dd>{state?.status.fault_state == null ? missing : number.format(state.status.fault_state)}</dd>
  </div>
</dl>

<style>
  h3 { margin: 14px 0 5px; font-size: 1rem; }
  p, dl { margin: 0; }
  dl > div {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    gap: 1px 8px;
    padding: 5px 0;
    border-bottom: 1px solid var(--line);
  }
  .binding { font-weight: 750; }
  dd { margin: 0; font-variant-numeric: tabular-nums; }
  .source { grid-column: 1 / -1; color: var(--muted); font-size: .79rem; }
  .historical { color: var(--muted); }
  div.historical > dd:not(.source) { text-decoration: underline dashed; text-underline-offset: .15em; }
  ul { margin: 0; padding-inline-start: 1.2em; }
</style>
