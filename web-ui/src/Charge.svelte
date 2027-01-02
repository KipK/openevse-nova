<script lang="ts">
  import { untrack } from 'svelte';
  import Boost from './Boost.svelte';
  import { kwh } from './Amount.svelte';
  import ChargeDetails from './ChargeDetails.svelte';
  import ChargeDialog from './ChargeDialog.svelte';
  import ChargeLimit, { type LimitDraft } from './ChargeLimit.svelte';
  import Icon from './Icon.svelte';
  import Reload from './Reload.svelte';
  import { accessKey, countedLimit, faultText, formatDuration, hoursMinutes, isFault, limitKind, limitTarget, limitTexts, mainAction, needsBadge, progress, scene, stateTone, warningSymbol } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import type { ControlState, createCommandRunner } from './lib/commands.svelte';
  import { t, formatNumber } from './lib/i18n.svelte';
  import { energyView, measurementView, type MeasurementView } from './lib/health';
  import { createSchedule, scheduleBanner } from './lib/schedule.svelte';
  import { gateKey, sheddingBanner } from './lib/shedding';
  import { solarBanner } from './lib/solar';
  import { carAge, carText, isCarKind, isRange, rangeKind, type CarKind } from './lib/vehicle';

  let { connection, runner, now }: {
    connection: ReturnType<typeof createConnection>;
    runner: ReturnType<typeof createCommandRunner>;
    now: number;
  } = $props();

  let width = $state<number | undefined>();
  const desktop = $derived((width ?? 0) >= 900);
  let detailsDialog: ReturnType<typeof ChargeDialog>;
  let limitDialog = $state<ReturnType<typeof ChargeDialog>>();
  let limitDraft = $state<LimitDraft>({ amps: 6, dirty: false, clampNotice: false, kind: 'permanent', duration: 3600, by: null,
    targets: {}, processed: new WeakSet() });

  let boostDialog = $state<ReturnType<typeof ChargeDialog>>();
  let boostDraft = $state({ timed: true, duration: 7200 });
  // The goal is in the stored schedule, not in the state.
  const stored = createSchedule(untrack(() => connection), () => connection.latest?.mode === 'scheduled'
    && !!connection.latest.schedule?.goal_reached);

  const feedbackControls = ['mode', 'main', 'boost'] as const;
  const symbols = { info: 'ⓘ', success: '✓', warning: warningSymbol, fault: '⨯' };
  const statusSymbols = {
    unknown: '○', disconnected: '○', connected: '●', charging: 'ϟ',
    paused: 'Ⅱ', disabled: '⊘', fault: symbols.fault,
  };

  const snapshot = $derived(connection.latest);
  const health = $derived(connection.health);
  const action = $derived(mainAction(snapshot));
  // Solar and Scheduled are offered while their option is on, and while they are the mode in force.
  const modes = $derived([
    'normal' as const,
    ...(snapshot?.solar?.enabled || snapshot?.mode === 'solar' ? ['solar' as const] : []),
    ...(snapshot?.schedule?.enabled || snapshot?.mode === 'scheduled' ? ['scheduled' as const] : []),
    'off' as const,
  ]);
  // Boost passes over the sun and the hours: there is nothing to pass over in modes Normal and Off.
  const boost = $derived(snapshot?.boost);
  const boostable = $derived((snapshot?.mode === 'solar' || snapshot?.mode === 'scheduled')
    && snapshot.status.kind !== 'fault' && snapshot.status.kind !== 'disabled' && !needsBadge(snapshot));
  // Waiting for the sun or a slot: "Stay paused" by mistake would lose the charge, so Boost has the accent.
  const waiting = $derived(boostable && !boost && action?.command?.kind === 'stay-paused' && snapshot?.resume_in_ms === null);
  // The modes take their own line for two buttons, and for "Programmé", too long to share one with a button.
  const stacked = $derived(!!boost || boostable || modes.includes('scheduled'));
  const current = $derived(measurementView(health, health.currentHidden ? null : snapshot?.measurements.current_ma ?? null));
  const powerView = $derived(measurementView(health, health.currentHidden ? null : snapshot?.measurements.power_w ?? null));
  const energy = $derived(energyView(health, snapshot?.energy.session_wh));
  const time = $derived(energyView(health, snapshot?.energy.session_charge_time_s));
  const elapsedMs = $derived(health.layer === 'charger'
    ? Math.max(0, now - (connection.latestAtMs ?? now)) : 0);
  const chargingElapsed = $derived(snapshot?.status.kind === 'charging' && time.show === 'live' && health.layer === 'charger'
    ? Math.floor(elapsedMs / 1000) : 0);
  const resumeMs = $derived(snapshot?.mode !== 'off' && action?.command?.kind === 'stay-paused'
    ? snapshot?.resume_in_ms ?? null : null);
  const missing = $derived(t('charge.missing'));

  // The power is Nova's (`measurements.power_w`, over every phase); the UI never computes it from current and voltage.
  const power = $derived(powerView.show === 'none' ? null : formatNumber(powerView.value / 1000));
  const chosenMa = $derived(health.currentHidden ? null : snapshot?.limits.user_limit_ma ?? null);
  const noFigures = $derived(health.layer === 'controller' || health.layer === 'nova' || health.layer === 'syncing');
  const gauge = $derived(health.layer === 'charger' && chosenMa && health.allowedMaxMa !== null
    ? Math.min(1, health.allowedMaxMa / chosenMa) : null);

  export function showDetails(trigger: HTMLButtonElement) {
    detailsDialog.show(trigger);
  }

  function amps(value: number | null) {
    return value === null ? missing : t('unit.amps', { value: formatNumber(value / 1000) });
  }

  const statusKey = $derived(health.layer !== 'browser' && health.banner
    ? health.banner.key
    : !snapshot ? 'charge.status.waiting'
    : snapshot.mode === 'off' && snapshot.status.kind !== 'fault' && snapshot.status.kind !== 'charging'
      ? 'charge.status.off' : `charge.status.${snapshot.status.kind}`);

  const liveCharge = $derived(snapshot?.status.kind === 'charging' && powerView.show === 'live' && health.layer === 'charger');
  const statusSymbol = $derived(health.banner && health.layer !== 'browser'
    ? symbols[health.banner.level]
    : statusKey === 'charge.status.off' ? '■' : snapshot ? statusSymbols[snapshot.status.kind] : '○');

  const counted = $derived(countedLimit(snapshot?.session_limit));
  const limit = $derived(counted ? limitTexts(counted) : null);
  // The car's battery, or else its range, has a tile while a car is connected; a limit on one of them has it in any case.
  const carLimit = $derived.by(() => {
    const kind = limitKind(snapshot?.session_limit);
    return kind && isCarKind(kind) ? { kind, target: limitTarget(snapshot!.session_limit, kind)! } : null;
  });
  const car = $derived.by(() => {
    const vehicle = snapshot?.vehicle;
    const range = rangeKind(vehicle);
    const kind: CarKind | null = carLimit?.kind ?? (snapshot?.vehicle_connected !== true ? null
      : vehicle?.soc_pct != null ? 'soc_pct' : range && vehicle?.[range] != null ? range : null);
    if (!kind) return null;
    const value = vehicle?.[kind] ?? null;
    const age = vehicle && carAge(vehicle, kind, elapsedMs);
    const old = value !== null && (health.layer === 'browser' || age == null || age > 3600);
    return { kind, value, old };
  });
  // At or above the target: only a new value from the car can stop the charge.
  const waitsForCar = $derived(!!carLimit && snapshot?.session_limit?.reached === false && snapshot.vehicle_connected === true
    && car?.value != null && car.value >= carLimit.target);
  const shownTarget = $derived(carLimit ? carText(carLimit.kind, carLimit.target) : limit?.target ?? '');
  // A reached limit comes before every other reason, a fault apart. One still waiting for the car is said only when
  // neither shedding nor solar speaks: a missing meter value stays visible.
  const reached = $derived(health.layer === 'charger' && snapshot?.session_limit?.reached === true
    && snapshot.status.kind !== 'fault');
  // The current a hot controller applies: said before what else limits the charge, after a fault and a reached limit.
  const hotMa = $derived(snapshot && health.layer === 'charger' && !reached && !isFault(snapshot)
    ? snapshot.limits.temperature_ma : null);
  const hot = $derived(hotMa === null ? '' : `${t('charge.binding.temperature', { current: amps(hotMa) })} `);
  // A badge wait or a reader failure is said first; a reached limit stays beside it, since one tap ends both.
  const access = $derived(snapshot && health.layer === 'charger' && snapshot.mode !== 'off' && !isFault(snapshot)
    ? accessKey(snapshot) : null);
  const lead = $derived(hot + (access ? `${t(access)} ` : ''));
  const shedding = $derived(snapshot && health.layer === 'charger' && !reached && !access ? sheddingBanner(snapshot) : null);
  const solar = $derived(snapshot && health.layer === 'charger' && !reached && !access ? solarBanner(snapshot) : null);
  const scheduled = $derived(snapshot && health.layer === 'charger' && !reached && !access ? scheduleBanner(snapshot) : null);
  const goal = $derived(stored.stored?.goal_wh ? kwh(stored.stored.goal_wh) : '');
  const limitKey = $derived(reached ? (carLimit ? 'charge.limit.reached_at' : 'charge.limit.reached')
    : access || hot || shedding || solar ? null
    // The line never takes the place of what limits the current, or of a fault.
    : waitsForCar && !scheduled && snapshot?.limits.binding === 'user' && snapshot.status.kind !== 'fault' ? 'charge.limit.waiting_car'
    : counted?.reached === false && snapshot?.vehicle_connected === false ? 'charge.limit.unplugged' : null);
  const bindingKey = $derived(snapshot && health.layer === 'charger'
    ? limitKey ?? (scheduled?.key === 'schedule.banner.goal' && !goal ? 'schedule.banner.goal_any' : scheduled?.key) ?? shedding?.key ?? solar?.key ?? (hot || access || snapshot.vehicle_wake === 'short' ? null : `charge.binding.${snapshot.limits.binding}`) : null);
  const why = $derived.by(() => {
    const key = shedding?.why ?? solar?.why;
    return key ? t(key) : '';
  });
  // Heat, limit, shedding and solar sentences wrap.
  const sentence = $derived(!!lead || !!limitKey || !!scheduled || !!shedding || !!solar);
  const holdLeft = $derived(!shedding && solar?.holdMs !== undefined
    ? formatDuration(Math.ceil((solar.holdMs - elapsedMs) / 1000)) : '');
  // Where the banner says a reached limit in plain words, neither it nor the Start it hides is named.
  // The wait for a start is said even while load shedding leaves no room.
  const gate = $derived(snapshot?.closed_gates.find(gate => gate !== 'mode_off' && !(reached && (gate === 'session_limit' || gate === 'manual_start'))
    && !(gate === 'below_minimum' && snapshot.closed_gates.includes('manual_start'))));
  // A shedding or solar pause closes "below minimum": the banner already names it, so it is not an "other item".
  const otherGates = $derived(snapshot?.closed_gates.filter(gate => gate !== 'mode_off' && gate !== 'rfid' && gate !== 'manual_start'
    && solar?.key !== `charge.gate.${gate}` && !(gate === 'session_limit' && limitKey) && !(gate === 'schedule' && scheduled)
    && !(gate === 'below_minimum' && (snapshot.limits.binding === 'load_shedding' || snapshot.limits.binding === 'solar'))).length ?? 0);
  const otherCount = $derived(otherGates
    + (snapshot?.warnings.filter(code => !(hotMa !== null && code === 'temperature_limited')).length ?? 0));
  // A lasting notice, such as a default password, colours the banner but not the state block.
  const hindered = $derived(!!otherGates || !!access || hotMa !== null || snapshot?.limits.binding === 'cable' || !!shedding || !!solar?.warning || !!scheduled?.warning);
  const bannerLevel = $derived.by(() => {
    if (snapshot && isFault(snapshot)) return 'fault';
    if (hindered || otherCount) return 'warning';
    return snapshot && snapshot.mode !== 'off' && (snapshot.status.kind === 'connected' || snapshot.status.kind === 'disconnected'
      || snapshot.status.kind === 'charging') ? 'success' : 'info';
  });

  // The state block is a gauge, in the colour of the state, with a large icon behind the text.
  const live = $derived(health.layer === 'charger' ? snapshot : null);
  const filled = $derived(live && progress(live));
  // Nothing while it is not known, or where the title says it: "connected" and "disconnected".
  const plugged = $derived(statusKey.endsWith('connected') ? null : live?.vehicle_connected ?? null);
  const tone = $derived(health.layer === 'browser' ? 'old' : health.banner?.level ?? stateTone(snapshot!, hindered));

  function feedback(control: ControlState): string {
    if (control.phase === 'pending') return t('command.pending');
    if (control.phase === 'not_confirmed') return t(control.key);
    if (control.phase !== 'failed') return '';
    const failure = control.failure;
    if (failure.code === 'too_soon' && failure.retrySeconds) {
      return t('command.retry_in', { duration: formatDuration(failure.retrySeconds) });
    }
    const gates = failure.gates.map(gate => {
      const key = gateKey(gate, snapshot);
      const label = t(key);
      return key === label ? t('charge.gate.unknown') : label;
    });
    const text = t(failure.key);
    if (text === failure.key) return t('command.error.generic');
    if (gates.length) return t('command.error.named_gates', { gates: gates.join(', ') });
    return text;
  }
</script>

{#snippet fact(label: string, value: string, view: MeasurementView, of?: string, old = view.show === 'greyed')}
  <div class="tile" class:old>
    <dt>{label}</dt>
    <dd>{value}{#if of}{' '}<small>{of}</small>{/if}</dd>
    {#if view.show === 'greyed' && health.layer !== 'browser'}
      <dd class="age">{t('charge.age', { duration: formatDuration((view.ageMs + connection.elapsed(now)) / 1000) })}</dd>
    {/if}
  </div>
{/snippet}

<svelte:window bind:innerWidth={width} />

  <div class="charge-columns">
    <div class="summary">
  <section class={['hero', noFigures && 'bare']} aria-label={t('charge.status.label')}>
    <div class={['status-card', tone, liveCharge && 'live-charge', filled && 'partial']}>
      {#if filled}
        <div class="fill" style:width={`${filled.percent}%`}></div>
        {#if filled.mark !== null}<div class="fill mark" style:width={`${filled.mark}%`}></div>{/if}
      {/if}
      <div class="scene"><Icon name={scene(live)} /></div>
      {#if plugged !== null}<span class="plug">{t(`charge.plugged.${plugged}`)}</span>{/if}
      <div aria-live="polite">
        <h2>
          {#if liveCharge}
            <svg class="charge-bolt" aria-hidden="true" viewBox="0 0 16 16" fill="none" stroke="currentColor"
              stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
              <path d="M9.5 1 3 9h4l-.5 6L13 7H9z" />
            </svg>
          {:else}
            <span class="status-symbol" aria-hidden="true">{statusSymbol}</span>
          {/if}
          {t(statusKey)}
        </h2>
        {#if health.layer === 'controller'}
          <p>{t('health.controller_explanation')}</p>
        {:else if (health.layer === 'charger' || health.layer === 'browser') && snapshot?.status.kind === 'fault' && snapshot.status.fault_state !== null}
          <p>{faultText(snapshot.status.fault_state)}</p>
        {:else if live?.vehicle_wake}
          <p>{t('vehicle.' + live.vehicle_wake)}</p>
        {:else if scheduled && snapshot?.status.paused_by === 'gate'}
          <!-- The banner says why. -->
        {:else if snapshot?.status.paused_by === 'gate' && resumeMs === null && gate}
          <p class={{ repeated: sentence && gate === 'below_minimum' }}>{t(gateKey(gate, snapshot))}</p>
        {:else if bindingKey === `charge.paused.${snapshot?.status.paused_by}`}
          <!-- In mode Solar the banner says so. -->
        {:else if reached && snapshot?.status.paused_by === 'gate'}
          <!-- The banner says why. -->
        {:else if snapshot?.status.kind === 'paused' && snapshot.status.paused_by && snapshot.mode !== 'off' && resumeMs === null}
          <p>{t(snapshot.status.paused_by === 'gate' ? 'charge.gate.unknown' : `charge.paused.${snapshot.status.paused_by}`)}</p>
        {:else if gate && health.layer === 'charger'}
          <p>{t(gateKey(gate, snapshot))}</p>
        {/if}
      </div>
      {#if resumeMs !== null && (health.layer === 'charger' || health.layer === 'browser')}
        <p class="resume">{t('charge.resumes_in', { duration: formatDuration(Math.ceil((resumeMs - elapsedMs) / 1000)) })}</p>
      {/if}
      {#if !noFigures}
      <dl class={['power', 'tile', powerView.show === 'greyed' && 'old']}>
        <!-- "kW" says it on screen. -->
        <dt class="sr-only">{t('charge.power')}</dt>
        <dd>
          {#if power !== null}
            {power} <span class="power-unit">{t('unit.kw')}</span>
          {:else}
            {missing}
          {/if}
          {#if current.show !== 'none'}<small>{amps(current.value)}</small>{/if}
        </dd>
        {#if powerView.show === 'greyed' && health.layer !== 'browser'}
          <dd class="age">{t('charge.age', { duration: formatDuration((powerView.ageMs + connection.elapsed(now)) / 1000) })}</dd>
        {/if}
      </dl>
      {/if}
    </div>

    {#if !noFigures}
    <div class={['allowed', health.allowedMaxTone, health.layer === 'browser' && health.allowedMaxTone === 'neutral' && 'old']}>
      <div class="maximum">
        <span>{t('charge.allowed')}</span>
        <strong>{amps(health.allowedMaxMa)}</strong>
      </div>
      {#if gauge !== null}
        <div class="gauge" aria-hidden="true"><div style:width={`${gauge * 100}%`}></div></div>
      {/if}
      <div class="chosen">
        <span>{t('charge.chosen')}</span>
        <strong>{amps(chosenMa)}</strong>
      </div>
    </div>
    {/if}
  </section>

  {#if lead || bindingKey}
    <!-- A countdown is not read out every second: a text without it is read in its place. -->
    <div class={['banner', bannerLevel]} aria-live="polite">
      <span class="banner-symbol" role="img" aria-label={t(`charge.level.${bannerLevel}`)}>{symbols[bannerLevel]}</span>
      <!-- Before the text: the styles count on the text being last, or just before the count. -->
      {#if holdLeft}<span class="sr-only">{lead}{t(`${bindingKey}.said`, { why })}</span>{/if}
      <strong class={{ wrap: sentence }} aria-hidden={holdLeft ? 'true' : undefined}>{lead}{bindingKey && t(bindingKey, { current: amps(health.allowedMaxMa),
        why, time: holdLeft, when: scheduled?.when ?? '', value: scheduled ? goal : shownTarget })}</strong>
      {#if otherCount}
        <span class="banner-count">
          <span aria-hidden="true">{t('charge.more', { count: formatNumber(otherCount) })}</span>
          <span class="sr-only">{t('charge.more_aria', { count: otherCount })}</span>
        </span>
      {/if}
    </div>
  {/if}

  <dl class="facts">
    {#if car}
      <!-- An old value of the car is greyed, without its age: the details say it, and the screen keeps its height. -->
      {@render fact(t(isRange(car.kind) ? 'limit.range' : 'limit.soc'),
        !carLimit ? carText(car.kind, car.value!) : car.value === null ? '–' : formatNumber(car.value), { show: 'none' },
        carLimit ? `/ ${shownTarget}` : undefined, car.old)}
    {/if}
    <!-- A session limit takes the place of the figure it counts, so that the screen keeps its height. -->
    {#if limit && !limit.time}
      {@render fact(t('charge.limit.left', { left: limit.left }), limit.used, energy, t('charge.limit.of', { target: limit.target }))}
    {:else}
      {@render fact(t('charge.energy'), energy.show === 'none' ? missing : kwh(energy.value), energy)}
    {/if}
    {#if limit?.time}
      {@render fact(t('charge.limit.left', { left: limit.left }), limit.used, time, t('charge.limit.of', { target: limit.target }))}
    {:else}
      {@render fact(t('charge.time'), time.show === 'none' ? missing : formatDuration(time.value + chargingElapsed), time)}
    {/if}
  </dl>

  <div class={['controls', stacked && 'stacked']}>
    <div>
      <div class="mode-label" id="charge-mode-label">{t('charge.mode')}</div>
      <!-- The Off of lost settings is stored only once asked for. -->
      <div class="modes" role="group" aria-labelledby="charge-mode-label">
        {#each modes as mode (mode)}
          {@const command = { kind: 'mode' as const, mode }}
          <button type="button" aria-pressed={snapshot?.mode === mode} class={{ unavailable: !health.chargeCommands }} disabled={!runner.enabled(command) || snapshot?.mode === mode && !(mode === 'off' && snapshot.warnings.includes('user_settings_lost'))}
            onclick={() => runner.run(command)}>{t(`charge.mode.${mode}`)}</button>
        {/each}
      </div>
    </div>
    <!-- Beside the modes, or under them with Boost and the main action side by side. -->
    <div class="actions">
      {#if action}
        {@const command = action.command}
        {#if command}
          <button class={['main-action', waiting && 'plain']} type="button" disabled={!runner.enabled(command)} onclick={() => runner.run(command)}>
            {t(action.key)}
          </button>
        {:else}
          <strong class="stopping">{t(action.key)}</strong>
        {/if}
      {/if}
      {#if boost}
        {@const command = { kind: 'stop-boost' as const }}
        <button type="button" disabled={!runner.enabled(command)} onclick={() => runner.run(command)}>
          {t('boost.stop')}
          <small>{boost.left_s === null ? t('boost.until_unplug') : t('boost.left', { time: hoursMinutes(Math.ceil((boost.left_s - elapsedMs / 1000) / 60) * 60) })}</small>
        </button>
      {:else if boostable}
        <button class={{ accent: waiting }} type="button" aria-haspopup="dialog" disabled={!health.chargeCommands}
          onclick={event => boostDialog?.show(event.currentTarget)}>{t('boost.name')}</button>
      {/if}
    </div>
    {#each feedbackControls as control (control)}
      {@const status = runner.states[control]}
      {#if feedback(status)}
        <p class="feedback" role="status">{feedback(status)}</p>
        <Reload control={status} />
      {/if}
    {/each}
  </div>

    </div>
    {#if desktop}
      <aside class="limit-column" aria-labelledby="desktop-limit-title">
        <h2 id="desktop-limit-title">{t('limit.title')}</h2>
        <ChargeLimit {connection} {runner} {amps} {feedback} bind:draft={limitDraft} />
      </aside>
    {:else}
      <button class="panel-trigger mobile-limit" type="button" aria-haspopup="dialog" disabled={!health.chargeCommands}
        onclick={event => limitDialog?.show(event.currentTarget)}>{t('limit.title')}</button>
      {#if !limitDialog?.isOpen() && feedback(runner.states.limit)}
        <p class="feedback" role="status">{feedback(runner.states.limit)}</p>
        <Reload control={runner.states.limit} />
      {/if}
      <ChargeDialog bind:this={limitDialog} title={t('limit.title')} id="mobile-limit-title">
        <ChargeLimit {connection} {runner} {amps} {feedback} bind:draft={limitDraft} />
      </ChargeDialog>
    {/if}
  </div>
  <ChargeDialog bind:this={boostDialog} title={t('boost.name')} id="boost-title">
    <Boost {runner} reached={snapshot?.session_limit?.reached === true} bind:draft={boostDraft}
      close={() => boostDialog?.close()} />
  </ChargeDialog>
  <ChargeDialog bind:this={detailsDialog} title={t('charge.details')} id="charge-details-title">
    <ChargeDetails {connection} {now} {amps} {chargingElapsed} />
  </ChargeDialog>

<style>
  dt, .allowed span, .mode-label, .chosen span {
    font-size: .73rem;
    font-weight: 750;
    letter-spacing: .075em;
    text-transform: uppercase;
  }
  dt, .mode-label { color: var(--muted); }
  .hero { display: grid; background: var(--line); gap: 1px; border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  .hero.bare { grid-template-columns: minmax(0, 1fr); }
  .status-card { position: relative; isolation: isolate; padding: clamp(14px, 3vw, 36px); background-color: var(--tone); }
  .status-card.accent { --tone: var(--lime); --rest: var(--limerest); }
  .status-card.info { --tone: var(--blue); }
  .status-card.warning { --tone: var(--amber); }
  .status-card.fault { --tone: var(--red); }
  .status-card.idle, .status-card.old { --tone: var(--bg); }
  .status-card.partial { background-color: var(--rest, color-mix(in srgb, var(--tone) 38%, var(--paper))); }
  .fill { box-sizing: border-box; position: absolute; inset-block: 0; inset-inline-start: 0; z-index: -1; background: var(--tone); }
  .fill.mark { background: none; border-inline-end: 2px dashed; opacity: .7; }
  .scene { position: absolute; z-index: -1; inset-block: 34% 0; inset-inline-end: 10px; aspect-ratio: 1; overflow: hidden; opacity: .2; }
  .scene :global(svg) { display: block; width: 100%; height: 100%; }
  /* Text that crosses the icon keeps 4.5:1. */
  .old .scene { opacity: .1; }
  :global([data-theme='dark']) .accent .scene { opacity: .1; }
  .bare .scene { inset-block-start: 55%; }
  .plug { float: inline-end; padding: 0 8px; border: 1px solid; border-radius: 9px; font-size: .8rem; }
  .status-symbol { display: inline-block; font-size: .62em; vertical-align: .16em; margin-inline-end: .15em; }
  h2 {
    max-width: 18ch;
    margin: 4px 0 0;
    font-size: clamp(1.5rem, 4vw, 3.65rem);
    font-weight: 850;
    line-height: 1.02;
    letter-spacing: -.06em;
    overflow-wrap: anywhere;
  }
  p { margin: 7px 0 0; }
  .allowed {
    display: grid;
    align-content: center;
    gap: 6px;
    padding: 10px clamp(14px, 3vw, 36px);
    background: var(--paper);
  }
  .maximum { display: flex; justify-content: space-between; align-items: baseline; gap: 10px; }
  .maximum strong {
    font-size: clamp(2.4rem, 7.5vw, 6.7rem);
    line-height: .95;
    font-weight: 900;
    letter-spacing: -.075em;
    font-variant-numeric: tabular-nums;
  }
  .gauge { height: 6px; border-radius: 2px; overflow: hidden; background: color-mix(in srgb, currentColor 32%, transparent); }
  .gauge > div { background: currentColor; height: 100%; }
  .chosen { display: flex; align-items: baseline; gap: 10px; }
  .accent { background: var(--lime); color: var(--limeink); }
  .amber, .warning { background: var(--amber); color: var(--amberink); }
  .fault { background: var(--red); color: var(--redink); }
  .info { background: var(--blue); color: var(--blueink); }
  .success { background: var(--green); color: var(--greenink); }
  .old { color: var(--muted); }
  .resume { font-size: .9rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  .banner {
    display: flex;
    align-items: baseline;
    gap: 9px;
    margin-top: 8px;
    padding: 7px 12px;
    font-size: .88rem;
    border-radius: var(--radius);
  }
  .banner strong { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .banner strong.wrap { white-space: normal; }
  /* The text keeps the width it has beside a count, so a warning never changes the height of the page. */
  .wrap + .banner-count { min-width: 2.2em; text-align: end; }
  .banner strong.wrap:last-child { margin-inline-end: calc(2.2em + 9px); }
  .banner-count { margin-inline-start: auto; white-space: nowrap; }
  .facts {
    margin: 9px 0;
    display: grid;
    grid-auto-flow: column;
    grid-auto-columns: minmax(0, 1fr);
    gap: 1px;
    border: 1px solid var(--line);
    background: var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .tile { min-width: 0; padding: 6px 12px; background: var(--paper); }
  .power.tile { margin: 8px 0 0; padding: 0; background: transparent; }
  .power dt, .status-card:not(.old) .power.old { color: inherit; }
  .power dd { font-size: 1.25rem; line-height: .96; }
  .live-charge h2 { max-width: none; font-size: .82rem; letter-spacing: .1em; text-transform: uppercase; }
  .charge-bolt { width: 1.15rem; height: 1.15rem; margin-inline-end: .28rem; vertical-align: -.2rem; }
  .live-charge .power dd { font-size: clamp(2.8rem, 6vw, 4.55rem); font-weight: 880; letter-spacing: -.065em; }
  .power-unit { font-size: .8em; letter-spacing: -.02em; }
  .power small { margin-inline-start: .4em; }
  .live-charge :is(.power-unit, .power small) { font-size: .43em; }
  /* Beside the power on the shortest screens, which it would make scroll. */
  @media (min-height: 661px) { .live-charge .power small { display: block; margin: 0; line-height: 1.2; } }
  dd { margin: 1px 0 0; font-size: clamp(1.2rem, 3vw, 2rem); font-weight: 780; letter-spacing: -.045em; font-variant-numeric: tabular-nums; }
  /* A limit's figure is longer: the columns follow their content. */
  .facts:has(small) { grid-auto-columns: auto; }
  .facts:has(small) .tile { min-width: auto; }
  .facts:has(small) dd:not(.age) { white-space: nowrap; }
  dd small { font-size: .65em; font-weight: 600; letter-spacing: normal; }
  /* "15.04 kWh" has to fit a third of the narrowest phones. */
  @media (max-width: 374px) { .facts dd:not(.age) { font-size: 1.1rem; } }
  .age { font-size: .75rem; font-weight: 500; letter-spacing: normal; }
  .tile.old dd:not(.age) { text-decoration: underline dashed; text-underline-offset: .15em; }
  .controls {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto;
    align-items: end;
    gap: 4px 9px;
    padding: 8px 10px;
    background: var(--paper);
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }
  /* Three modes: the action beside them is narrower, so that the screen does not grow. */
  .controls:not(.stacked):has(.modes button:nth-child(3)) :is(.main-action, .stopping) { max-width: 7.6em; padding-inline: 4px; }
  .controls.stacked { grid-template-columns: minmax(0, 1fr); }
  /* Stacked modes: each column follows its word. */
  .stacked .modes { max-width: none; grid-auto-columns: auto; }
  .actions { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 4px; }
  .actions:empty { display: none; }
  .actions button { border-radius: var(--radius); }
  .stacked .actions > * { max-width: none; }
  .actions small { display: block; font-weight: 600; font-variant-numeric: tabular-nums; }
  .modes button:nth-child(n) { padding-inline: 4px; }
  .mode-label { margin-bottom: 4px; }
  .modes {
    display: grid;
    isolation: isolate;
    grid-auto-flow: column;
    grid-auto-columns: minmax(var(--target), 1fr);
    max-width: 27rem;
    padding: 2px;
    border: 1px solid var(--linestrong);
    border-radius: var(--radius);
  }
  .modes button { min-width: var(--target); border: 0; border-radius: calc(var(--radius) - 3px); }
  button, .stopping {
    box-sizing: border-box;
    min-height: var(--target);
    padding: 4px 8px;
    font: inherit;
    font-size: .86rem;
    line-height: 1.15;
    font-weight: 740;
    color: var(--ink);
  }
  button { border: 1px solid var(--linestrong); background: var(--paper); cursor: pointer; }
  button:focus-visible { z-index: 1; }
  button:disabled { cursor: default; color: var(--muted); }
  button[aria-pressed='true'] { background: var(--ink); color: var(--paper); }
  button.main-action { border-radius: var(--radius); }
  button:is(.main-action:not(.plain), .accent):not(:disabled) { background: var(--lime); color: var(--limeink); }
  button.unavailable[aria-pressed='true'] { background: var(--bg); color: var(--muted); text-decoration: underline; text-underline-offset: .25em; }
  .main-action, .stopping { max-width: 10em; }
  .stopping { align-content: center; }
  .feedback { grid-column: 1 / -1; margin: 0; font-size: .85rem; }
  .panel-trigger { border-radius: var(--radius); }
  .mobile-limit { margin-top: 6px; width: 100%; }
  .limit-column {
    min-width: 0;
    padding: 12px;
    background: var(--paper);
    border: 1px solid var(--line);
    border-radius: var(--radius);
  }
  .limit-column h2 { font-size: 1.15rem; margin: 0 0 10px; letter-spacing: normal; }
  .summary { min-width: 0; }

  /* The narrowest phones: each mode keeps its line, the action goes under them. */
  @media (max-width: 359px) {
    .controls:has(.modes button:nth-child(3)) { grid-template-columns: minmax(0, 1fr); }
    .controls:has(.modes button:nth-child(3)) :is(.main-action, .stopping) { max-width: none; }
    .stacked .modes:has(button:nth-child(4)) { grid-auto-flow: row; grid-template-columns: 1fr 1fr; }
  }

  @media (min-width: 700px) {
    .hero { grid-template-columns: 1.12fr 1fr; min-height: 215px; }
    .allowed { gap: 12px; }
    .maximum { flex-direction: column; align-items: flex-start; gap: 8px; }
    .tile { padding: 12px 16px; }
    .controls { padding: 10px 14px; }
    .main-action, .stopping { max-width: none; min-width: 10rem; }
  }
  @media (min-width: 900px) {
    .charge-columns { display: grid; grid-template-columns: minmax(0, 1fr) minmax(21.5rem, 30%); gap: var(--gap); align-items: start; }
  }
  @media (min-width: 900px) and (max-width: 1199px) {
    .hero, .controls { grid-template-columns: minmax(0, 1fr); }
    .maximum { flex-direction: row; align-items: baseline; }
    .status-card, .allowed, .tile { padding-inline: 10px; }
    .facts dd { font-size: 1.15rem; }
    .live-charge .power dd { font-size: 2.75rem; }
  }
  @media (min-width: 900px) and (max-height: 840px) {
    .hero { min-height: 200px; }
    .status-card { padding-block: 20px; }
    .status-card:not(.live-charge) h2 { font-size: clamp(2rem, 3.5vw, 3.1rem); }
    .tile { padding-block: 8px; }
    .controls { padding-block: 7px; }
  }
  @media (max-width: 699px) and (min-height: 830px) {
    .status-card { padding: 21px 17px; min-height: 104px; }
    .status-card:not(.live-charge) h2 { font-size: clamp(1.75rem, 7vw, 2.45rem); }
    .live-charge .power dd { font-size: clamp(3.8rem, 15vw, 4.35rem); }
    .allowed { padding: 17px; }
    .maximum strong { font-size: clamp(3.2rem, 13vw, 4.5rem); }
    .banner, .facts { margin-top: 12px; }
    .facts { margin-bottom: 12px; }
    .tile { padding: 10px 12px; }
    .facts .tile { padding-inline: 8px; }
    .facts dt { min-height: 2lh; }
    .controls { grid-template-columns: minmax(0, 1fr); gap: 8px; padding: 10px; }
    .main-action, .stopping { max-width: none; }
    .stopping { text-align: center; }
  }
  @media (max-width: 699px) and (min-height: 830px) and (max-height: 870px) {
    .status-card { padding-block: 14px; }
    .allowed { padding-block: 10px; }
    .tile { padding-block: 8px; }
  }
  @media (max-width: 699px) and (max-height: 829px) {
    .allowed { padding-block: 6px; gap: 3px; }
    .facts { margin-block: 6px; }
    .controls { padding-block: 5px; }
    /* The row of the actions takes the place of the words "Mode" (the group keeps its name). */
    .summary:has(.stacked) :is(.status-card, .controls) { padding-block: 5px; }
    .summary:has(.stacked) :is(.facts, .banner) { margin-block: 4px; }
    .stacked .modes { padding: 0; }
    .stacked .mode-label { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
    .status-card { padding-block: 9px; }
    .live-charge .power dd { font-size: 2.8rem; }
    .tile { padding: 4px 7px; }
    .facts dt { min-height: 2lh; }
  }
  @media (max-width: 699px) and (max-height: 870px) {
    /* The load shedding and solar sentences wrap: the banner is denser and the status card does not say the same thing above it. */
    .banner:has(.wrap) { padding-block: 4px; font-size: .82rem; line-height: 1.2; }
    .repeated { display: none; }
  }
</style>
