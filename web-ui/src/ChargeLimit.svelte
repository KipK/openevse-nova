<script module lang="ts">
  export interface LimitDraft {
    amps: number;
    dirty: boolean;
    clampNotice: boolean;
    temporary: boolean;
    duration: number;
    processed: WeakSet<ControlState>;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import Reload from './Reload.svelte';
  import { formatDuration } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import type { Command, ControlState, createCommandRunner } from './lib/commands.svelte';
  import { t } from './lib/i18n.svelte';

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
  const snapshot = $derived(connection.latest);
  const health = $derived(connection.health);
  const visible = $derived(!health.currentHidden);
  const max = $derived(Math.floor((snapshot?.limits.installer_max_ma ?? 0) / 1000));
  const hasRange = $derived(max >= min);
  const clockSet = $derived(snapshot?.clock.state === 'synced');
  const control = $derived(runner.states.limit);
  const canEdit = $derived(health.chargeCommands && hasRange && control.phase !== 'pending');
  const choice = $derived(draft.temporary ? snapshot?.limits.temporary?.limit_ma ?? snapshot?.limits.permanent_ma
    : snapshot?.limits.permanent_ma);
  const command: Command = $derived(draft.temporary
    ? { kind: 'temporary-limit', limitMa: draft.amps * 1000, durationS: draft.duration }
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
      if (freshResult && current.phase === 'failed' && current.failure.resetDraft) {
        const resetMa = current.failure.draftMa ?? sourceMa;
        if (resetMa != null) draft.amps = bounded(Math.floor(resetMa / 1000));
        draft.dirty = false;
        draft.clampNotice = false;
      } else if ((freshResult && current.phase === 'confirmed') || !draft.dirty) {
        draft.dirty = false;
        if (freshResult && current.phase === 'confirmed') draft.clampNotice = false;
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

  function selectTimeLimit(selectTemporary: boolean) {
    draft.temporary = selectTemporary;
    if (!draft.dirty && choice != null) draft.amps = bounded(Math.floor(choice / 1000));
  }

  function mark(value: number) {
    return max === min ? 100 : (bounded(value / 1000) - min) * 100 / (max - min);
  }
</script>

<div class="limit" class:historical={health.layer === 'browser'}>
  {#if visible && hasRange}
    <div class="choices" role="group" aria-label={t('limit.kind')}>
      <button type="button" aria-pressed={!draft.temporary} disabled={!canEdit} onclick={() => selectTimeLimit(false)}>{t('limit.permanent')}</button>
      <button type="button" aria-pressed={draft.temporary} disabled={!canEdit || !clockSet} onclick={() => selectTimeLimit(true)}>{t('limit.temporary')}</button>
      <button type="button" disabled>{t('limit.session_planned')}</button>
    </div>
    {#if !clockSet}
      <p class="note">{t('command.error.clock_not_set')}</p>
    {/if}
    <div class="stepper">
      <button type="button" aria-label={t('limit.decrease')} disabled={!canEdit || draft.amps <= min} onclick={() => edit(draft.amps - 1)}>{t('limit.minus')}</button>
      <strong>{amps(draft.amps * 1000)}</strong>
      <button type="button" aria-label={t('limit.increase')} disabled={!canEdit || draft.amps >= max} onclick={() => edit(draft.amps + 1)}>{t('limit.plus')}</button>
    </div>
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
    {#if draft.temporary}
      <label class="duration">
        <span>{t('limit.duration')}</span>
        <select bind:value={draft.duration} disabled={!canEdit || !clockSet}>
          {#each durations as seconds (seconds)}
            <option value={seconds}>{formatDuration(seconds)}</option>
          {/each}
        </select>
      </label>
    {/if}
    <button class="apply" type="button" disabled={!canEdit || draft.temporary && !clockSet || !runner.enabled(command)}
      onclick={() => runner.run(command)}>{t('limit.apply')}</button>
  {:else}
    <p>{t(visible ? 'limit.not_configured' : 'limit.unavailable')}</p>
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
  .choices, .stepper { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 4px; align-items: stretch; }
  .stepper { grid-template-columns: var(--target) 1fr var(--target); align-items: center; text-align: center; }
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
