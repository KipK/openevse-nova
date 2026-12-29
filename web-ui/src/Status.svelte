<script lang="ts">
  import Help from './Help.svelte';
  import Icon from './Icon.svelte';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { formatDuration } from './lib/charge';
  import { controllerTooOld, energyView, measurementView } from './lib/health';
  import type { createConnection } from './lib/connection.svelte';

  let { connection, now }: { connection: ReturnType<typeof createConnection>; now: number } = $props();
  const state = $derived(connection.latest);
  const info = $derived(connection.info);
  const station = $derived(info?.network?.station);
  const ap = $derived(info?.network?.access_point);
  const health = $derived(connection.health);
  const offline = $derived(health.layer === 'browser');
  const link = $derived(health.layer === 'nova' ? undefined : state?.link);
  const missing = $derived(t('charge.missing'));
  const safety = $derived(info?.controller?.health);
  const controller = $derived(info?.controller?.firmware);
  const tooOld = $derived(controllerTooOld(controller));
  const counts = ['gfci', 'ground', 'stuck_relay'] as const;
  const checks = ['diode', 'vent', 'ground', 'stuck_relay', 'gfi_self_test', 'temperature', 'over_current', 'boot_lock'] as const;
</script>

{#snippet reading(kind: 'charge' | 'temperature', divisor: number)}
  {@const view = kind === 'charge' ? energyView(health, state?.energy.total_wh) : measurementView(health, state?.measurements.temperature_ddegc ?? null)}
  <div class:old={view.show === 'greyed'} class:accent={kind === 'charge' && view.show === 'live'}>
    <dt><Icon name={kind} />{t(kind === 'charge' ? 'status.energy' : 'status.temperature')}</dt>
    <dd>{view.show === 'none' ? missing : t(kind === 'charge' ? 'unit.energy' : 'status.temp', { value: formatNumber(view.value / divisor) })}</dd>
    {#if view.show === 'greyed' && !offline}
      <dd class="age">{t('charge.age', { duration: formatDuration((view.ageMs + connection.elapsed(now)) / 1000) })}</dd>
    {/if}
  </div>
{/snippet}

{#snippet row(label: string, value: string | undefined, good = false, alert = false)}
  <div class:alert><dt>{t('status.' + label)}</dt><dd><span class:good={good && !offline}>{value || missing}</span></dd></div>
{/snippet}

{#if !offline && health.banner}
  <p role="status" class:fault={health.banner.level === 'fault'}>
    <span aria-hidden="true">{health.banner.level === 'fault' ? '⨯' : 'ⓘ'}</span>
    {t(health.banner.key)}
    {#if health.layer === 'controller'}{t('health.controller_explanation')}{/if}
  </p>
{/if}
<div class:old={offline}>
  <dl class="readings">
    {@render reading('temperature', 10)}
    {@render reading('charge', 1000)}
  </dl>
  <dl class="rows summary">
    {@render row('link', link ? t('status.' + link) : missing, link === 'up')}
    {@render row('clock', state ? t('status.' + state.clock.state) : missing, state?.clock.state === 'synced')}
    <div class:alert={!offline && (tooOld || state?.warnings.length)}>
      <dt>{t('status.alerts')}</dt>
      <dd>
        {#if tooOld}
          <div class="with-help">
            {t('status.old_controller', { version: controller! })}
            <Help topic="old_controller" label={t('status.controller')} />
          </div>
        {/if}
        {#if !state}
          {missing}
        {:else if !state.warnings.length}
          {#if !tooOld}{t('status.none')}{/if}
        {:else}
          {#each state.warnings as warning (warning)}
            <div>{t('warning.' + warning)}</div>
          {/each}
        {/if}
      </dd>
    </div>
  </dl>
  <div class="columns">
    <section>
      <h2><Icon name="status" />{t('status.health')}</h2>
      {#if safety && health.layer !== 'charger'}<p>{t('status.last_values')}</p>{/if}
      <dl class="rows">
        {#each counts as name (name)}
          {@const count = safety?.fault_counts?.[name]}
          {@render row('count.' + name, count == null ? t('status.not_reported') : formatNumber(count))}
        {/each}
        {#each checks as name (name)}
          {@const on = safety?.safety_checks[name]}
          <!-- A charger behind its own residual current device does without the GFCI self-test. -->
          {@render row('check.' + name, t(on == null ? 'status.not_reported' : on ? 'status.on' : 'status.off'), false,
            on === false && name !== 'gfi_self_test')}
        {/each}
      </dl>
    </section>
    <section>
      <h2><Icon name="network" />{t('status.network')}</h2>
      <dl class="rows">
        {@render row('ssid', station?.ssid ?? (info ? t('status.inactive') : missing))}
        {#if station}
          {@render row('ip', station.ipv4)}
          {@render row('signal', t('status.dbm', { value: formatNumber(station.rssi_dbm) }))}
        {/if}
        {@render row('ap', ap?.ssid ?? (info ? t('status.inactive') : missing))}
        {#if ap}
          {@render row('clients', formatNumber(ap.clients))}
        {/if}
      </dl>
    </section>
    <section>
      <h2><Icon name="device" />{t('status.device')}</h2>
      <dl class="rows">
        {@render row('hostname', info?.hostname)}
        {@render row('id', info?.device_id)}
        {@render row('version', info?.firmware_version)}
        {@render row('build', info?.build)}
        {@render row('controller', controller)}
      </dl>
    </section>
  </div>
</div>

<style>
  dl { margin: 0; border: 1px solid var(--line); border-radius: var(--radius); background: var(--paper); overflow: hidden; font-variant-numeric: tabular-nums; }
  dd { margin: 0; font-weight: 720; overflow-wrap: anywhere; }
  .readings { display: grid; grid-template-columns: 1fr 1.24fr; }
  .readings div { padding: clamp(12px, 2.2vw, 28px); }
  .readings div + div { border-left: 1px solid var(--line); }
  .readings dt, h2 { display: flex; align-items: center; gap: 7px; }
  .readings dt { text-transform: uppercase; font-size: .73rem; font-weight: 750; letter-spacing: .06em; }
  .readings dd { font-size: clamp(1.33rem, 5.5vw, 3.1rem); line-height: 1.15; font-weight: 850; letter-spacing: -.05em; margin-top: 8px; }
  .readings .age { font-size: .8rem; letter-spacing: normal; font-weight: 500; }
  .accent { background: var(--lime); color: var(--limeink); }
  .summary { margin-top: 12px; }
  .rows > div { display: flex; justify-content: space-between; align-items: baseline; gap: 10px; padding: 8px 14px; font-size: .91rem; }
  .rows > div + div { border-top: 1px solid var(--line); }
  .rows dt { color: var(--muted); }
  .rows dd { text-align: right; min-width: 0; }
  .good { color: var(--greenink); background: var(--green); padding: 3px 8px; border-radius: var(--radius); font-size: .87rem; }
  .old { color: var(--muted); }
  .readings .old dd:first-of-type { text-decoration: underline dashed; text-underline-offset: .15em; }
  .fault { background: var(--red); color: var(--redink); }
  p { padding: 10px 14px; border-radius: var(--radius); background: var(--blue); color: var(--blueink); }
  .alert { background: var(--amber); color: var(--amberink); }
  .rows .alert dt { color: inherit; }
  h2 { font-size: 1.17rem; margin: 18px 0 8px; letter-spacing: -.025em; }
  @media (min-width: 700px) {
    .columns { display: grid; gap: 16px; grid-template-columns: repeat(2, minmax(0, 1fr)); }
    .rows > div { padding-inline: 20px; font-size: .98rem; }
    .summary { display: grid; grid-template-columns: repeat(3, 1fr); }
    .summary > div { display: block; padding-block: 15px; }
    .summary > div + div { border-top: 0; border-left: 1px solid var(--line); }
    .summary dd { text-align: left; margin-top: 6px; }
  }
</style>
