<script lang="ts">
  import { formatDuration } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import { getLang, t } from './lib/i18n.svelte';
  import { inputNames, isHeld, needsInstaller, pausedByShedding, reasonName } from './lib/shedding';

  let { connection, now, singlePhase }: {
    connection: ReturnType<typeof createConnection>; now: number; singlePhase: boolean;
  } = $props();
  const snapshot = $derived(connection.latest);
  const shedding = $derived(snapshot?.shedding);
  const health = $derived(connection.health);
  const cap = $derived(health.currentHidden ? null : snapshot?.limits.caps.load_shedding ?? null);
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  // The age is as of the message: it goes on growing until the next one.
  const elapsedMs = $derived(health.layer === 'browser' ? 0 : Math.max(0, now - (connection.latestAtMs ?? now)));
  const paused = $derived(!health.currentHidden && !!snapshot && pausedByShedding(snapshot));
  const action = $derived.by(() => {
    if (!snapshot || !shedding || shedding.state === 'off') return null;
    // No promise of a resume while only the user can restart the charge.
    if (paused && isHeld(snapshot) && !needsInstaller.includes(shedding.reason ?? '')) return 'shedding.held';
    if (shedding.state === 'active') return paused ? 'shedding.paused_house' : null;
    if (shedding.fallback !== 'min') return `shedding.stop.${reasonName(shedding.reason)}`;
    return paused ? 'shedding.min_paused' : 'shedding.min_slowed';
  });
</script>

{#if shedding}
  <section aria-labelledby="shedding-status-title" class:historical={health.layer !== 'charger'}>
    <h3 id="shedding-status-title">{t('shedding.status')}</h3>
    <p><strong>{t('shedding.state.' + shedding.state)}</strong></p>
    {#if shedding.state === 'fallback'}
      <p>{t('shedding.because', { why: t('shedding.why.' + reasonName(shedding.reason)) })}</p>
    {/if}
    {#if action}<p>{t(action)}</p>{/if}
    {#if shedding.state !== 'off'}
      <dl>
        <dt>{t(paused ? 'shedding.room_left' : 'shedding.cap')}</dt>
        <dd>{cap === null ? t('charge.missing') : t('unit.amps', { value: number.format(cap / 1000) })}</dd>
        {#if shedding.power_limit_w !== null}
          <dt>{t('shedding.power_in_use')}</dt>
          <dd>{t('unit.watts', { value: number.format(shedding.power_limit_w) })}</dd>
        {/if}
        {#each inputNames as name (name)}
          {@const input = shedding.inputs[name]}
          {#if input}
            <dt>{t(name === 'grid_current_l1' && singlePhase ? 'shedding.phase_current' : 'mqtt.' + name)}</dt>
            <dd>
              {#if input.value_milli !== null && input.age_ms !== null}
                {t(name === 'grid_power' ? 'unit.watts' : 'unit.amps', { value: number.format(input.value_milli / 1000) })}
                ({t('mqtt.age', { duration: formatDuration((input.age_ms + elapsedMs) / 1000) })})
              {:else}
                {t('charge.missing')}
              {/if}
              <br /><small>{t('shedding.input.' + input.status)}</small>
              {#if input.retained}<br /><small>{t('shedding.saved_value')}</small>{/if}
            </dd>
          {/if}
        {/each}
      </dl>
    {/if}
  </section>
{/if}

<style>
  section { margin-bottom: 14px; padding: 14px 16px; border: 1px solid var(--line); background: var(--paper); border-radius: var(--radius); }
  h3 { margin: 0 0 8px; font-size: 1.06rem; }
  p { margin: 6px 0 0; }
  dl { display: grid; grid-template-columns: fit-content(45%) minmax(0, 1fr); gap: 6px 16px; margin: 10px 0 0; }
  dt, small { color: var(--muted); }
  dd { margin: 0; font-weight: 650; overflow-wrap: anywhere; font-variant-numeric: tabular-nums; }
  .historical { color: var(--muted); }
</style>
