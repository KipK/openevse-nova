<script module lang="ts">
  export interface LimitDraft {
    amps: number;
    dirty: boolean;
    clampNotice: boolean;
    kind: 'permanent' | 'temporary' | 'session';
    duration: number;
    /** This charge: each is null until the user chooses it; the limit in force, or a default, shows until then. */
    byEnergy: boolean | null;
    seconds: number | null;
    wh: number | null;
    processed: WeakSet<ControlState>;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import Help from './Help.svelte';
  import Reload from './Reload.svelte';
  import { formatDuration, hoursMinutes, limitTarget } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import type { Command, ControlState, createCommandRunner } from './lib/commands.svelte';
  import { formatNumber, t } from './lib/i18n.svelte';

  let { connection, runner, amps, feedback, draft = $bindable() }: {
    connection: ReturnType<typeof createConnection>;
    runner: ReturnType<typeof createCommandRunner>;
    amps: (value: number | null) => string;
    feedback: (control: ControlState) => string;
    draft: LimitDraft;
  } = $props();

  const min = 6;
  const durations = [60, 300, 900, 1800, 3600, 7200, 14400, 28800, 43200, 86400];
  const clear: Command = { kind: 'clear-temporary-limit' };
  const remove: Command = { kind: 'clear-session-limit' };
  const snapshot = $derived(connection.latest);
  const health = $derived(connection.health);
  const visible = $derived(!health.currentHidden);
  const max = $derived(Math.floor((snapshot?.limits.installer_max_ma ?? 0) / 1000));
  const hasRange = $derived(max >= min);
  const clockSet = $derived(snapshot?.clock.state === 'synced');
  const control = $derived(runner.states.limit);
  const canEdit = $derived(health.chargeCommands && hasRange && control.phase !== 'pending');
  const choice = $derived(draft.kind === 'temporary' ? snapshot?.limits.temporary?.limit_ma ?? snapshot?.limits.permanent_ma
    : snapshot?.limits.permanent_ma);
  // This charge: 30 min or 1 kWh a press, inside the bounds of the API.
  const byEnergy = $derived(draft.byEnergy ?? limitTarget(snapshot?.session_limit, true) !== null);
  const step = $derived(byEnergy ? 1000 : 1800);
  const most = $derived(byEnergy ? 200_000 : 86_400);
  const target = $derived((byEnergy ? draft.wh : draft.seconds) ?? limitTarget(snapshot?.session_limit, byEnergy)
    ?? (byEnergy ? 10_000 : 7200));
  const command: Command = $derived(draft.kind === 'session' ? { kind: 'session-limit', byEnergy, target }
    : draft.kind === 'temporary' ? { kind: 'temporary-limit', limitMa: draft.amps * 1000, durationS: draft.duration }
    : { kind: 'permanent-limit', limitMa: draft.amps * 1000 });

  function bounded(ampsValue: number) {
    return Math.max(min, Math.min(ampsValue, max));
  }

  $effect(() => {
    const current = control;
    const sourceMa = choice;
    if (!hasRange) return;
    const upper = max;
    untrack(() => {
      const freshResult = !draft.processed.has(current);
      draft.processed.add(current);
      // Each half of the dialog forgets its own edit only: a confirmed session command leaves the amps alone.
      const session = current.phase === 'confirmed'
        && (current.command.kind === 'session-limit' || current.command.kind === 'clear-session-limit');
      if (freshResult && session) draft.byEnergy = draft.seconds = draft.wh = null;
      const confirmed = freshResult && current.phase === 'confirmed' && !session;
      if (freshResult && current.phase === 'failed' && current.failure.resetDraft) {
        const resetMa = current.failure.draftMa ?? sourceMa;
        if (resetMa != null) draft.amps = bounded(Math.floor(resetMa / 1000));
        draft.dirty = false;
        draft.clampNotice = false;
      } else if (confirmed || !draft.dirty) {
        draft.dirty = false;
        if (confirmed) draft.clampNotice = false;
        if (sourceMa != null) draft.amps = bounded(Math.floor(sourceMa / 1000));
      } else if (draft.amps > upper) {
        draft.amps = upper;
        draft.clampNotice = true;
      }
    });
  });

  function edit(value: number) {
    draft.amps = bounded(value);
    draft.dirty = true;
    draft.clampNotice = false;
  }

  function editTarget(by: number) {
    // To the next or previous step, also from a value set elsewhere.
    const steps = by > 0 ? Math.floor(target / step) + 1 : Math.ceil(target / step) - 1;
    const next = Math.max(step, Math.min(steps * step, most));
    // The kind stays the one shown, even if the limit it came from goes.
    draft.byEnergy = byEnergy;
    if (byEnergy) draft.wh = next;
    else draft.seconds = next;
  }

  function select(kind: LimitDraft['kind']) {
    draft.kind = kind;
    if (!draft.dirty && choice != null) draft.amps = bounded(Math.floor(choice / 1000));
  }

  function mark(value: number) {
    return max === min ? 100 : (bounded(value / 1000) - min) * 100 / (max - min);
  }
</script>

{#snippet stepper(value: string, lowest: boolean, highest: boolean, press: (by: number) => void)}
  <div class="stepper">
    <button type="button" aria-label={t('limit.decrease')} disabled={!canEdit || lowest} onclick={() => press(-1)}>{t('limit.minus')}</button>
    <strong aria-live={draft.kind === 'session' ? 'polite' : undefined}>{value}</strong>
    <button type="button" aria-label={t('limit.increase')} disabled={!canEdit || highest} onclick={() => press(1)}>{t('limit.plus')}</button>
  </div>
{/snippet}

<div class="limit" class:historical={health.layer === 'browser'}>
  {#if visible && hasRange}
    <div class="choices" role="group" aria-label={t('limit.kind')}>
      <button type="button" aria-pressed={draft.kind === 'permanent'} disabled={!canEdit} onclick={() => select('permanent')}>{t('limit.permanent')}</button>
      <button type="button" aria-pressed={draft.kind === 'temporary'} disabled={!canEdit || !clockSet} onclick={() => select('temporary')}>{t('limit.temporary')}</button>
      <button type="button" aria-pressed={draft.kind === 'session'} disabled={!canEdit} onclick={() => select('session')}>{t('limit.session')}</button>
    </div>
    {#if draft.kind === 'session'}
      <div class="with-help">
        <p class="note">{t(snapshot?.vehicle_connected === false ? 'charge.limit.unplugged' : 'limit.from_now')}</p>
        <Help topic="session_limit" label={t('limit.session')} />
      </div>
      <div class="choices" role="group" aria-label={t('limit.session')}>
        <button type="button" aria-pressed={!byEnergy} disabled={!canEdit} onclick={() => draft.byEnergy = false}>{t('limit.duration')}</button>
        <button type="button" aria-pressed={byEnergy} disabled={!canEdit} onclick={() => draft.byEnergy = true}>{t('limit.energy')}</button>
      </div>
      {@render stepper(byEnergy ? t('unit.energy', { value: formatNumber(target / 1000) }) : hoursMinutes(target),
        target <= step, target >= most, editTarget)}
    {:else}
      {#if !clockSet}
        <p class="note">{t('command.error.clock_not_set')}</p>
      {/if}
      {@render stepper(amps(draft.amps * 1000), draft.amps <= min, draft.amps >= max, by => edit(draft.amps + by))}
      <label class="track">
        <span class="sr-only">{t('limit.adjust')}</span>
        <input type="range" min={min} max={max} value={draft.amps} aria-valuetext={amps(draft.amps * 1000)}
          disabled={!canEdit || max === min} oninput={event => edit(event.currentTarget.valueAsNumber)} />
      </label>
      <div class="marks">
        {#if health.allowedMaxMa && health.layer === 'charger'}
          <span class="allowed-mark" aria-hidden="true" style:left={`${mark(health.allowedMaxMa)}%`}></span>
        {/if}
        <span class="installer-mark" aria-hidden="true"></span>
      </div>
      <div class="legend">
        <span>{amps(min * 1000)}</span>
        {#if health.allowedMaxMa && health.layer === 'charger'}
          <span>{t('limit.allowed_mark', { current: amps(health.allowedMaxMa) })}</span>
        {/if}
        <span>{t('limit.installer_mark', { current: amps(max * 1000) })}</span>
      </div>
      {#if draft.kind === 'temporary'}
        <label class="duration">
          <span>{t('limit.duration')}</span>
          <select bind:value={draft.duration} disabled={!canEdit || !clockSet}>
            {#each durations as seconds (seconds)}
              <option value={seconds}>{formatDuration(seconds)}</option>
            {/each}
          </select>
        </label>
      {/if}
    {/if}
    <button class="apply" type="button" disabled={!canEdit || draft.kind === 'temporary' && !clockSet || !runner.enabled(command)}
      onclick={() => runner.run(command)}>{t(draft.kind === 'session' ? 'limit.set' : 'limit.apply')}</button>
  {:else}
    <p>{t(visible ? 'limit.not_configured' : 'limit.unavailable')}</p>
  {/if}
  {#if draft.kind === 'session' && snapshot?.session_limit}
    <button type="button" disabled={!runner.enabled(remove)} onclick={() => runner.run(remove)}>{t('limit.remove_session')}</button>
  {/if}
  {#if snapshot?.limits.temporary}
    <button type="button" disabled={!runner.enabled(clear)} onclick={() => runner.run(clear)}>{t('limit.clear_temporary')}</button>
  {/if}
  {#if draft.clampNotice && visible && hasRange}
    <p class="note" role="status">{t('limit.clamped')}</p>
  {/if}
  {#if control.phase === 'failed' && control.failure.bounds && (visible || control.failure.bounds.unit === 's')}
    {@const bounds = control.failure.bounds}
    <p class="note" role="status">{t(bounds.unit === 's' ? 'limit.duration_bounds' : 'limit.current_bounds', {
      min: bounds.unit === 's' ? formatDuration(bounds.min) : amps(bounds.min),
      max: bounds.unit === 's' ? formatDuration(bounds.max) : amps(bounds.max),
    })}</p>
  {:else if feedback(control)}
    <p class="note" role="status">{feedback(control)}</p>
    <Reload {control} />
  {/if}
</div>

<style>
  .limit { display: grid; gap: 8px; }
  .choices { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); gap: 4px; }
  .stepper { display: grid; grid-template-columns: var(--target) 1fr var(--target); gap: 4px; align-items: center; text-align: center; }
  .with-help { display: flex; align-items: center; justify-content: space-between; gap: 10px; }
  .stepper strong { font-size: 1.85rem; font-variant-numeric: tabular-nums; }
  button, select {
    min-height: var(--target);
    padding: 4px 6px;
    border: 1px solid var(--linestrong);
    border-radius: var(--radius);
    color: var(--ink);
    background: var(--paper);
    font: inherit;
    font-size: .86rem;
  }
  button:not(:disabled), select:not(:disabled) { cursor: pointer; }
  button:disabled, select:disabled { color: var(--muted); }
  button[aria-pressed='true']:not(:disabled) { background: var(--ink); color: var(--paper); }
  button.apply:not(:disabled) { background: var(--lime); color: var(--limeink); font-weight: 750; }
  .track { display: flex; padding-inline: 8px; }
  input { width: 100%; margin: 0; min-height: var(--target); accent-color: var(--ink); }
  .marks { position: relative; margin: -20px 16px 0; height: 7px; pointer-events: none; }
  .marks span { position: absolute; width: 2px; height: 100%; background: var(--linestrong); }
  .marks .allowed-mark { width: 3px; height: 7px; background: var(--ink); }
  .installer-mark { right: 0; }
  .legend, .duration { display: flex; justify-content: space-between; align-items: center; flex-wrap: wrap; gap: 4px 10px; }
  .historical { color: var(--muted); }
  .legend, .note { font-size: .81rem; color: var(--muted); }
  p { margin: 0; }
  .sr-only { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); }
</style>
