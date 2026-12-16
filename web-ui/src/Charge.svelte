<script lang="ts">
  import { onMount } from 'svelte';
  import ChargeDetails from './ChargeDetails.svelte';
  import ChargeDialog from './ChargeDialog.svelte';
  import ChargeLimit, { type LimitDraft } from './ChargeLimit.svelte';
  import { formatDuration, mainAction } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import type { ControlState, createCommandRunner } from './lib/commands.svelte';
  import { getLang, t } from './lib/i18n.svelte';
  import { measurementView, type MeasurementView } from './lib/health';

  let { connection, runner }: {
    connection: ReturnType<typeof createConnection>;
    runner: ReturnType<typeof createCommandRunner>;
  } = $props();

  let width = $state<number | undefined>();
  const desktop = $derived((width ?? 0) >= 900);
  let detailsDialog: ReturnType<typeof ChargeDialog>;
  let limitDialog = $state<ReturnType<typeof ChargeDialog>>();
  let limitDraft = $state<LimitDraft>({ amps: 6, dirty: false, clampNotice: false, temporary: false, duration: 3600, processed: new WeakSet() });

  const modes = ['normal', 'off'] as const;
  const feedbackControls = ['mode', 'main'] as const;
  const symbols = { info: 'ⓘ', success: '✓', warning: '▲', fault: '⨯' };
  const browserSymbol = '⊘';
  const statusSymbols = {
    unknown: '○', disconnected: '○', connected: '●', charging: 'ϟ',
    paused: 'Ⅱ', disabled: '⊘', fault: symbols.fault,
  };
  let now = $state(Date.now());
  onMount(() => {
    const timer = setInterval(() => { now = Date.now(); }, 1000);
    return () => clearInterval(timer);
  });

  const snapshot = $derived(connection.latest);
  const health = $derived(connection.health);
  const action = $derived(mainAction(snapshot));
  const current = $derived(measurementView(health, health.currentHidden ? null : snapshot?.measurements.current_ma ?? null));
  const voltage = $derived(measurementView(health, snapshot?.measurements.voltage_mv ?? null));
  const energy = $derived(measurementView(health, snapshot?.measurements.session_energy_wh ?? null));
  const time = $derived(measurementView(health, snapshot?.measurements.charge_time_s ?? null));
  const elapsedMs = $derived(health.layer === 'charger'
    ? Math.max(0, now - (connection.latestAtMs ?? now)) : 0);
  const chargingElapsed = $derived(snapshot?.status.kind === 'charging' && time.show === 'live'
    ? Math.floor(elapsedMs / 1000) : 0);
  const resumeMs = $derived(snapshot?.mode === 'normal' && action?.command?.kind === 'stay-paused'
    ? snapshot.resume_in_ms : null);
  const number = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 2 }));
  const ampsNumber = $derived(new Intl.NumberFormat(getLang(), { maximumFractionDigits: 3 }));
  const timeOfDay = $derived(new Intl.DateTimeFormat(getLang(), { hour: 'numeric', minute: '2-digit', second: '2-digit' }));
  const missing = $derived(t('charge.missing'));

  const power = $derived(current.show === 'live' && voltage.show === 'live'
    ? number.format(current.value * voltage.value / 1e9) : null);
  const chosenMa = $derived(health.currentHidden ? null : snapshot?.limits.user_limit_ma ?? null);
  const gauge = $derived(health.layer === 'charger' && chosenMa && health.allowedMaxMa !== null
    ? Math.min(1, health.allowedMaxMa / chosenMa) : null);

  function amps(value: number | null) {
    return value === null ? missing : t('unit.amps', { value: ampsNumber.format(value / 1000) });
  }

  const statusKey = $derived(health.layer !== 'browser' && health.banner
    ? health.banner.key
    : !snapshot ? 'charge.status.waiting'
    : snapshot.mode === 'off' && snapshot.status.kind !== 'fault' && snapshot.status.kind !== 'charging'
      ? 'charge.status.off' : `charge.status.${snapshot.status.kind}`);

  const statusTone = $derived(health.layer === 'browser' ? 'old'
    : health.banner?.level ?? (snapshot?.status.kind === 'fault' ? 'fault' : undefined));
  const liveCharge = $derived(snapshot?.status.kind === 'charging' && power !== null && health.layer === 'charger');
  const statusSymbol = $derived(health.banner && health.layer !== 'browser'
    ? symbols[health.banner.level]
    : statusKey === 'charge.status.off' ? '■' : snapshot ? statusSymbols[snapshot.status.kind] : '○');

  const bindingKey = $derived(snapshot && health.layer === 'charger' ? `charge.binding.${snapshot.limits.binding}` : null);
  const gate = $derived(snapshot?.closed_gates.find(gate => gate !== 'mode_off'));
  const otherCount = $derived((snapshot?.closed_gates.filter(gate => gate !== 'mode_off').length ?? 0)
    + (snapshot?.warnings.length ?? 0));
  const bannerLevel = $derived.by(() => {
    if (snapshot?.status.kind === 'fault' || snapshot?.closed_gates.includes('controller_fault')) return 'fault';
    if (otherCount || snapshot?.limits.binding === 'cable') return 'warning';
    return snapshot?.mode === 'normal' && (snapshot.status.kind === 'connected' || snapshot.status.kind === 'disconnected'
      || snapshot.status.kind === 'charging') ? 'success' : 'info';
  });

  function feedback(control: ControlState): string {
    if (control.phase === 'pending') return t('command.pending');
    if (control.phase === 'not_confirmed') return t(control.key);
    if (control.phase !== 'failed') return '';
    const failure = control.failure;
    if (failure.code === 'too_soon' && failure.retrySeconds) {
      return t('command.retry_in', { duration: formatDuration(failure.retrySeconds) });
    }
    const gates = failure.gates.map(gate => {
      const key = `charge.gate.${gate}`;
      const label = t(key);
      return key === label ? t('charge.gate.unknown') : label;
    });
    const text = t(failure.key);
    if (text === failure.key) return t('command.error.generic');
    if (gates.length) return t('command.error.named_gates', { gates: gates.join(', ') });
    return text;
  }
</script>

{#snippet fact(label: string, value: string, view: MeasurementView)}
  <div class="tile" class:old={view.show === 'greyed'}>
    <dt>{t(label)}</dt>
    <dd>{value}</dd>
    {#if view.show === 'greyed' && health.layer !== 'browser'}
      <dd class="age">{t('charge.age', { duration: formatDuration(view.ageMs / 1000) })}</dd>
    {/if}
  </div>
{/snippet}

<svelte:window bind:innerWidth={width} />

<main>
  <header class="masthead">
    <strong><span class="brand-mark" aria-hidden="true">{t('app.mark')}</span>{t('app.name')}</strong>
    {#if health.layer !== 'browser'}
      <span class="online">{t('charge.online')}</span>
    {:else}
      <span>{t('charge.local')}</span>
    {/if}
  </header>

  {#if health.layer === 'browser' && (health.banner || health.greyedAsOfMs !== null)}
    <div class="browser-strip" aria-live="polite">
      <strong><span class="browser-symbol" aria-hidden="true">{browserSymbol}</span>{t(health.banner?.key ?? 'charge.status.waiting')}</strong>
      {#if health.greyedAsOfMs !== null}
        <small>{t('charge.as_of', { time: timeOfDay.format(health.greyedAsOfMs) })}</small>
      {/if}
      {#if connection.retryAtMs !== null}
        <small aria-live="off">{t('charge.retry_in', { duration: formatDuration(Math.ceil((connection.retryAtMs - now) / 1000)) })}</small>
      {/if}
    </div>
  {/if}

  <div class="page-title">
    <h1>{t('charge.title')}</h1>
    <button class="panel-trigger" type="button" aria-haspopup="dialog" onclick={event => detailsDialog.show(event.currentTarget)}>{t('charge.details')}</button>
  </div>
  <div class="charge-columns">
    <div class="summary">
  <section class="hero" aria-label={t('charge.status.label')}>
    <div class={['status-card', statusTone, liveCharge && 'live-charge']}>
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
          <p>{t('charge.fault_code', { code: number.format(snapshot.status.fault_state) })}</p>
        {:else if snapshot?.status.paused_by === 'gate' && resumeMs === null && gate}
          <p>{t(`charge.gate.${gate}`)}</p>
        {:else if snapshot?.status.kind === 'paused' && snapshot.status.paused_by && snapshot.mode === 'normal' && resumeMs === null}
          <p>{t(`charge.paused.${snapshot.status.paused_by}`)}</p>
        {:else if gate && health.layer === 'charger'}
          <p>{t(`charge.gate.${gate}`)}</p>
        {/if}
      </div>
      {#if resumeMs !== null && (health.layer === 'charger' || health.layer === 'browser')}
        <p class="resume">{t('charge.resumes_in', { duration: formatDuration(Math.ceil((resumeMs - elapsedMs) / 1000)) })}</p>
      {/if}
      {#if liveCharge}
        <svg class="flow" aria-hidden="true" viewBox="0 0 300 30" preserveAspectRatio="xMinYMid meet" fill="none" stroke="currentColor"
          stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="M3 5v8h14V5M7 1v4m6-4v4m-3 8v5q0 5 5 5h48q6 0 10-6l7-10 8 16 9-16 9 16 9-16 9 16 9-16 6 10q4 6 10 6h146m-7-7 7 7-7 7" />
        </svg>
      {/if}
      <dl class="power tile">
        <dt>{t('charge.power')}</dt>
        <dd>
          {#if power !== null}
            <span class="approx">{t('charge.approx')}</span> {power} <span class="power-unit">{t('unit.kw')}</span>
          {:else}
            {missing}
          {/if}
        </dd>
      </dl>
    </div>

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
  </section>

  {#if bindingKey}
    <div class={['banner', bannerLevel]} aria-live="polite">
      <span class="banner-symbol" role="img" aria-label={t(`charge.level.${bannerLevel}`)}>{symbols[bannerLevel]}</span>
      <strong>{t(bindingKey, { current: amps(health.allowedMaxMa) })}</strong>
      {#if otherCount}
        <span class="banner-count">
          <span aria-hidden="true">{t('charge.more', { count: number.format(otherCount) })}</span>
          <span class="sr-only">{t('charge.more_aria', { count: otherCount })}</span>
        </span>
      {/if}
    </div>
  {/if}

  <dl class="facts">
    {@render fact('charge.current', amps(current.show === 'none' ? null : current.value), current)}
    {@render fact('charge.energy', energy.show === 'none' ? missing : t('unit.energy', { value: number.format(energy.value / 1000) }), energy)}
    {@render fact('charge.time', time.show === 'none' ? missing : formatDuration(time.value + chargingElapsed), time)}
  </dl>

  <div class="controls">
    <div>
      <div class="mode-label" id="charge-mode-label">{t('charge.mode')}</div>
      <div class="modes" role="group" aria-labelledby="charge-mode-label">
        {#each modes as mode (mode)}
          {@const command = { kind: 'mode' as const, mode }}
          <button type="button" aria-pressed={snapshot?.mode === mode} class={{ unavailable: !health.chargeCommands }} disabled={!runner.enabled(command) || snapshot?.mode === mode}
            onclick={() => runner.run(command)}>{t(`charge.mode.${mode}`)}</button>
        {/each}
      </div>
    </div>
    {#if action}
      {@const command = action.command}
      {#if command}
        <button class="main-action" type="button" disabled={!runner.enabled(command)} onclick={() => runner.run(command)}>
          {t(action.key)}
        </button>
      {:else}
        <strong class="stopping">{t(action.key)}</strong>
      {/if}
    {/if}
    {#each feedbackControls as control (control)}
      {@const status = runner.states[control]}
      {#if feedback(status)}
        <p class="feedback" role="status">{feedback(status)}</p>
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
      {/if}
      <ChargeDialog bind:this={limitDialog} title={t('limit.title')} id="mobile-limit-title">
        <ChargeLimit {connection} {runner} {amps} {feedback} bind:draft={limitDraft} />
      </ChargeDialog>
    {/if}
  </div>
  <ChargeDialog bind:this={detailsDialog} title={t('charge.details')} id="charge-details-title">
    <ChargeDetails {connection} {amps} {chargingElapsed} />
  </ChargeDialog>
</main>

<style>
  main {
    box-sizing: border-box;
    max-width: 1200px;
    margin-inline: auto;
    padding: 14px clamp(14px, 3.5vw, 42px) 18px;
  }
  .masthead {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--gap);
    border-bottom: 1px solid var(--line);
    padding-block: 4px 11px;
  }
  .masthead strong { display: flex; align-items: center; gap: 8px; font-weight: 850; letter-spacing: -.04em; }
  .masthead .brand-mark {
    display: grid;
    place-items: center;
    width: 30px;
    height: 30px;
    background: var(--lime);
    color: var(--limeink);
    border-radius: 7px;
    font-size: 1.25rem;
    font-weight: 900;
    letter-spacing: -.08em;
  }
  .masthead span, dt, .allowed span, .mode-label, .chosen span {
    font-size: .73rem;
    font-weight: 750;
    letter-spacing: .075em;
    text-transform: uppercase;
  }
  .masthead span, dt, .mode-label { color: var(--muted); }
  .masthead .online { color: var(--greenink); background: var(--green); padding: 3px 8px; border-radius: var(--radius); }
  .online::before { content: ''; display: inline-block; width: .43em; height: .43em; margin-inline-end: .48em; border-radius: 50%; background: currentColor; vertical-align: .13em; }
  h1 { font-size: clamp(1.7rem, 3.5vw, 3rem); line-height: 1; letter-spacing: -.06em; margin: 15px 0 12px; }
  .hero { display: grid; background: var(--line); gap: 1px; border: 1px solid var(--line); border-radius: var(--radius); overflow: hidden; }
  .status-card { padding: clamp(14px, 3vw, 36px); background: var(--paper); }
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
  .fault, .browser-strip { background: var(--red); color: var(--redink); }
  .info { background: var(--blue); color: var(--blueink); }
  .success { background: var(--green); color: var(--greenink); }
  .old { color: var(--muted); }
  .resume { font-size: .9rem; font-weight: 700; font-variant-numeric: tabular-nums; }
  .banner, .browser-strip {
    display: flex;
    align-items: baseline;
    gap: 9px;
    margin-top: 8px;
    padding: 7px 12px;
    font-size: .88rem;
    border-radius: var(--radius);
  }
  .banner strong { min-width: 0; overflow: hidden; white-space: nowrap; text-overflow: ellipsis; }
  .banner-count, .browser-strip small { margin-inline-start: auto; white-space: nowrap; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
  .browser-symbol { margin-inline-end: .38em; }
  .browser-strip { flex-wrap: wrap; row-gap: 2px; }
  .facts {
    margin: 9px 0;
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: 1px;
    border: 1px solid var(--line);
    background: var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  .tile { min-width: 0; padding: 6px 12px; background: var(--paper); }
  .power.tile { margin: 8px 0 0; padding: 0; background: transparent; }
  .power dt { color: inherit; }
  .power dd { font-size: 1.25rem; line-height: .96; }
  .live-charge h2 { max-width: none; font-size: .82rem; letter-spacing: .1em; text-transform: uppercase; }
  .charge-bolt { width: 1.15rem; height: 1.15rem; margin-inline-end: .28rem; vertical-align: -.2rem; }
  .live-charge .power { display: flex; flex-direction: column-reverse; gap: 3px; }
  .live-charge .power dd { font-size: clamp(2.8rem, 6vw, 4.55rem); font-weight: 880; letter-spacing: -.065em; }
  .approx, .power-unit { font-size: .8em; letter-spacing: -.02em; }
  .live-charge :is(.approx, .power-unit) { font-size: .43em; }
  .flow { display: block; width: min(100%, 22rem); height: 30px; margin-block-start: 10px; }
  dd { margin: 1px 0 0; font-size: clamp(1.2rem, 3vw, 2rem); font-weight: 780; letter-spacing: -.045em; font-variant-numeric: tabular-nums; }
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
  .controls:has(.modes button:nth-child(3)) { grid-template-columns: minmax(0, 1fr); }
  .controls:has(.modes button:nth-child(3)) .main-action { max-width: none; }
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
  .modes button { border: 0; border-radius: calc(var(--radius) - 3px); overflow-wrap: anywhere; }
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
  button.main-action:not(:disabled) { background: var(--lime); color: var(--limeink); }
  button.unavailable[aria-pressed='true'] { background: var(--bg); color: var(--muted); text-decoration: underline; text-underline-offset: .25em; }
  .main-action, .stopping { max-width: 10em; }
  .stopping { align-content: center; }
  .feedback { grid-column: 1 / -1; margin: 0; font-size: .85rem; }
  .page-title { display: flex; align-items: center; justify-content: space-between; gap: var(--gap); }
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

  @media (min-width: 700px) {
    main { padding-top: 26px; }
    h1 { margin-block: 24px 16px; }
    .hero { grid-template-columns: 1.12fr 1fr; min-height: 215px; }
    .allowed { gap: 12px; }
    .maximum { flex-direction: column; align-items: flex-start; gap: 8px; }
    .tile { padding: 12px 16px; }
    .controls { padding: 10px 14px; }
    .main-action, .stopping { max-width: none; min-width: 10rem; }
  }
  @media (min-width: 900px) {
    .charge-columns { display: grid; grid-template-columns: minmax(0, 1fr) minmax(19rem, 27%); gap: var(--gap); align-items: start; }
  }
  @media (min-width: 900px) and (max-height: 840px) {
    main { padding-block: 15px 10px; }
    h1 { margin-block: 16px 12px; }
    .hero { min-height: 200px; }
    .status-card { padding-block: 20px; }
    .status-card:not(.live-charge) h2 { font-size: clamp(2rem, 3.5vw, 3.1rem); }
    .tile { padding-block: 8px; }
    .controls { padding-block: 7px; }
  }
  @media (max-width: 699px) and (min-height: 830px) {
    main { padding-top: 21px; }
    h1 { margin-block: 22px 15px; }
    .status-card { padding: 21px 17px; min-height: 104px; }
    .status-card:not(.live-charge) h2 { font-size: clamp(1.75rem, 7vw, 2.45rem); }
    .live-charge .power dd { font-size: clamp(3.8rem, 15vw, 4.35rem); }
    .live-charge .flow { margin-top: 15px; }
    .allowed { padding: 17px; }
    .maximum strong { font-size: clamp(3.2rem, 13vw, 4.5rem); }
    .banner, .facts { margin-top: 12px; }
    .facts { margin-bottom: 12px; }
    .tile { padding: 10px 12px; }
    .facts dt { min-height: 2lh; }
    .controls { grid-template-columns: minmax(0, 1fr); gap: 8px; padding: 10px; }
    .main-action, .stopping { max-width: none; }
    .stopping { text-align: center; }
  }
  @media (max-width: 699px) and (max-height: 829px) {
    main { padding-top: 8px; padding-bottom: 6px; }
    h1 { margin-block: 9px; }
    .status-card { padding-block: 9px; }
    .live-charge .power dd { font-size: 2.8rem; }
    .flow { height: 22px; margin-top: 5px; }
    .tile { padding: 4px 7px; }
    .facts dt { min-height: 2lh; }
  }
</style>
