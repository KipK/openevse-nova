<script lang="ts">
  import { formatDuration, hoursMinutes, faultText } from './lib/charge';
  import { capSources, type createConnection } from './lib/connection.svelte';
  import { energyView, measurementView, voltageSource } from './lib/health';
  import { t, formatNumber, formatTime } from './lib/i18n.svelte';
  import { gateKey, pausedByShedding } from './lib/shedding';
  import { carAge, carText, rangeKind } from './lib/vehicle';

  let { connection, now, amps, chargingElapsed }: {
    connection: ReturnType<typeof createConnection>;
    now: number;
    amps: (value: number | null) => string;
    chargingElapsed: number;
  } = $props();

  const state = $derived(connection.latest);
  const health = $derived(connection.health);
  const hasCurrent = $derived(!health.currentHidden);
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
  function capText(cap: typeof capSources[number]) {
    const { caps, cable_at_least_ma: least } = state!.limits;
    if (caps[cap] == null) {
      if (cap === 'comms_loss') return 'OK';
      if (cap === 'cable' && least) return t('details.at_least', { current: amps(least) });
    }
    return amps(caps[cap] ?? null);
  }
  const measurements = [
    { field: 'current_ma', label: 'charge.current', format: (value: number) => amps(value) },
    { field: 'voltage_mv', label: 'details.voltage', format: (value: number) => t('unit.voltage', { value: Math.round(value / 1000) }) },
    { field: 'power_w', label: 'charge.power', format: (value: number) => t('unit.kw_value', { value: formatNumber(value / 1000) }) },
  ];
  // The values of the car that are there. Its ages and its remaining time go on without a new state.
  const car = $derived.by(() => {
    const vehicle = state?.vehicle;
    if (!vehicle) return [];
    const sinceMs = connection.elapsed(now);
    const rows: { label: string; value: string; updated?: string }[] = [];
    const range = rangeKind(vehicle);
    for (const kind of ['soc_pct', ...range ? [range] : []] as const) {
      const value = vehicle[kind];
      if (value == null) continue;
      const age = carAge(vehicle, kind, sinceMs);
      rows.push({
        label: kind === 'soc_pct' ? 'limit.soc' : 'limit.range', value: carText(kind, value),
        updated: age === null ? t('vehicle.age_unknown') : t('vehicle.updated', { duration: hoursMinutes(Math.max(60, age)) }),
      });
    }
    const left = vehicle.charge_time_left_s == null ? 0 : vehicle.charge_time_left_s - sinceMs / 1000;
    if (left > 0) rows.push({ label: 'details.car_time_left', value: hoursMinutes(Math.ceil(left / 60) * 60) });
    if (vehicle.charge_limit_pct != null) {
      rows.push({ label: 'details.car_limit', value: carText('soc_pct', vehicle.charge_limit_pct) });
    }
    return rows;
  });
  const session = [
    { label: 'charge.energy', value: () => state?.energy.session_wh, format: (value: number) => t('unit.energy', { value: formatNumber(value / 1000) }) },
    { label: 'charge.time', value: () => state?.energy.session_charge_time_s, format: (value: number) => formatDuration(value + chargingElapsed) },
  ];
</script>

{#if health.banner}
  <p>{t(health.banner.key)}</p>
{/if}
{#if health.greyedAsOfMs !== null}
  <p>{t('charge.as_of', { time: formatTime(health.greyedAsOfMs) })}</p>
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
        <dd>{state ? capText(cap) : missing}</dd>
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
  {#each car as item (item.label)}
    <div class:historical={health.layer === 'browser'}>
      <dt>{t(item.label)}</dt>
      <dd>{item.value}</dd>
      {#if item.updated}<dd class="source">{item.updated}</dd>{/if}
    </div>
  {/each}
  <div class:historical={health.layer === 'browser'}>
    <dt>{t('charge.status.connected')}</dt>
    <dd>{state?.vehicle_connected == null ? missing : t(state.vehicle_connected ? 'details.yes' : 'details.no')}</dd>
  </div>
  <div class:historical={health.layer === 'browser'}>
    <dt>{t('charge.level.fault')}</dt>
    <dd>{state?.status.fault_state == null ? missing : faultText(state.status.fault_state)}</dd>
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
