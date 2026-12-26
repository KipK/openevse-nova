<script module lang="ts">
  export interface LimitDraft {
    amps: number;
    dirty: boolean;
    clampNotice: boolean;
    kind: 'permanent' | 'temporary' | 'session';
    duration: number;
    /** This charge: each is null or absent until the user chooses it; the limit in force, or a default, shows until then. */
    by: LimitKind | null;
    targets: Partial<Record<LimitKind, number>>;
    processed: WeakSet<ControlState>;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { amount, energies, kwh, ranges, socs, stepper, times } from './Amount.svelte';
  import Help from './Help.svelte';
  import Reload from './Reload.svelte';
  import { hoursMinutes, limitKind, limitTarget, type LimitKind } from './lib/charge';
  import type { createConnection } from './lib/connection.svelte';
  import type { Command, ControlState, createCommandRunner } from './lib/commands.svelte';
  import { t } from './lib/i18n.svelte';
  import { carText, isCarKind, isRange, rangeKind, type CarKind } from './lib/vehicle';

  let { connection, runner, amps, feedback, draft = $bindable() }: {
    connection: ReturnType<typeof createConnection>;
    runner: ReturnType<typeof createCommandRunner>;
    amps: (value: number | null) => string;
    feedback: (control: ControlState) => string;
    draft: LimitDraft;
  } = $props();

  const min = 6;
  const clear: Command = { kind: 'clear-temporary-limit' };
  const remove: Command = { kind: 'clear-session-limit' };
  const snapshot = $derived(connection.latest);
  const health = $derived(connection.health);
  const visible = $derived(!health.currentHidden);
  const max = $derived(Math.floor((snapshot?.limits.installer_max_ma ?? 0) / 1000));
  const hasRange = $derived(max >= min);
  const temporary = $derived(snapshot?.limits.temporary);
  const clockSet = $derived(snapshot?.clock.state === 'synced');
  const control = $derived(runner.states.limit);
  const canEdit = $derived(health.chargeCommands && hasRange && control.phase !== 'pending');
  const choice = $derived(draft.kind === 'temporary' ? temporary?.limit_ma ?? snapshot?.limits.permanent_ma
    : snapshot?.limits.permanent_ma);
  // A value of the car is offered while it is there, while its limit is in force, to remove it, and once chosen, so
  // that a value that goes never turns Apply into another limit.
  const vehicle = $derived(snapshot?.vehicle);
  const inForce = $derived(limitKind(snapshot?.session_limit));
  // One range choice: the one chosen, else the unit read now, else that of the limit in force.
  const range = $derived.by(() => {
    if (draft.by && isRange(draft.by)) return draft.by;
    const read = rangeKind(vehicle);
    if (read && vehicle?.[read] != null) return read;
    return inForce && isRange(inForce) ? inForce : null;
  });
  const offered = $derived((['s', 'wh', 'soc_pct', ...range ? [range] : []] as LimitKind[])
    .filter(kind => !isCarKind(kind) || kind === draft.by || kind === inForce || vehicle?.[kind] != null));
  const by: LimitKind = $derived(draft.by ?? (inForce && isRange(inForce) ? range : inForce) ?? 's');
  const usable = $derived(!isCarKind(by) || vehicle?.[by] != null);
  // The car's own limit is the highest state of charge offered; 0, below every target, is ignored.
  const carMax = $derived(by === 'soc_pct' && vehicle?.charge_limit_pct || null);
  const stops = $derived(isRange(by) ? ranges : carMax ? [...socs.filter(stop => stop < carMax), carMax] : socs);
  // The draft is kept: it comes back if the car's limit rises again.
  const target = $derived(Math.min(draft.targets[by] ?? limitTarget(snapshot?.session_limit, by)
    ?? { s: 7200, wh: 10_000, soc_pct: 80, range_km: 200, range_mi: 200 }[by], carMax ?? Infinity));
  const command: Command = $derived(draft.kind === 'session' ? { kind: 'session-limit', by, target }
    : draft.kind === 'temporary' ? { kind: 'temporary-limit', limitMa: draft.amps * 1000, durationS: draft.duration }
    : { kind: 'permanent-limit', limitMa: draft.amps * 1000 });

  // The removal that belongs to the choice shown: never two buttons of the same name.
  const removal = $derived(draft.kind === 'session' && snapshot?.session_limit ? remove
    : draft.kind === 'temporary' && temporary ? clear : null);

  // A choice whose value is gone is not kept for the next opening of the window.
  untrack(() => {
    if (draft.by && isCarKind(draft.by) && connection.latest?.vehicle?.[draft.by] == null) draft.by = null;
  });

  const kindName = (kind: LimitKind) => kind === 's' ? 'limit.duration' : kind === 'wh' ? 'limit.energy'
    : isRange(kind) ? 'limit.range' : 'limit.soc';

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
      if (freshResult && session) {
        draft.by = null;
        draft.targets = {};
      }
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

  function editTarget(value: number) {
    // The kind stays the one shown, even if the limit it came from goes.
    draft.by = by;
    draft.targets = { ...draft.targets, [by]: value };
  }

  function select(kind: LimitDraft['kind']) {
    draft.kind = kind;
    if (!draft.dirty && choice != null) draft.amps = bounded(Math.floor(choice / 1000));
  }

  function mark(value: number) {
    return max === min ? 100 : (bounded(value / 1000) - min) * 100 / (max - min);
  }
</script>

<div class="panel" class:historical={health.layer === 'browser'}>
  {#if visible && hasRange}
    <div class="choices" role="group" aria-label={t('limit.kind')}>
      <button type="button" aria-pressed={draft.kind === 'permanent'} disabled={!canEdit} onclick={() => select('permanent')}>{t('limit.permanent')}</button>
      <button type="button" aria-pressed={draft.kind === 'temporary'} disabled={!canEdit || !clockSet && !temporary} onclick={() => select('temporary')}>{t('limit.temporary')}</button>
      <button type="button" aria-pressed={draft.kind === 'session'} disabled={!canEdit} onclick={() => select('session')}>{t('limit.session')}</button>
    </div>
    {#if draft.kind === 'session'}
      <div class="with-help">
        <p class="note">{!isCarKind(by) ? t(snapshot?.vehicle_connected === false ? 'charge.limit.unplugged' : 'limit.from_now')
          : target === carMax ? t('limit.car_max', { value: carText('soc_pct', target) }) : ''}</p>
        <Help topic="session_limit" label={t('limit.session')} />
      </div>
      <div class="choices" role="group" aria-label={t('limit.session')}>
        {#each offered as kind (kind)}
          <button type="button" aria-pressed={by === kind} disabled={!canEdit} onclick={() => draft.by = kind}>{t(kindName(kind))}</button>
        {/each}
      </div>
      {#if isCarKind(by)}
        {@render amount(t(kindName(by)), stops, isRange(by) ? 10 : 1, target,
          value => carText(by as CarKind, value), editTarget, !canEdit || !usable)}
      {:else if by === 'wh'}
        {@render amount(t('limit.energy'), energies, 1000, target, kwh, editTarget, !canEdit)}
      {:else}
        {@render amount(t('limit.duration'), times, 300, target, hoursMinutes, editTarget, !canEdit)}
      {/if}
    {:else}
      {#if !clockSet}
        <p class="note">{t('command.error.clock_not_set')}</p>
      {/if}
      {@render stepper(t('limit.current'), amps(draft.amps * 1000), !canEdit, draft.amps <= min, draft.amps >= max, by => edit(draft.amps + by))}
      <div class="track">
        <input type="range" aria-label={t('limit.current')} min={min} max={max} value={draft.amps} aria-valuetext={amps(draft.amps * 1000)}
          disabled={!canEdit || max === min} oninput={event => edit(event.currentTarget.valueAsNumber)} />
        <div class="marks">
          {#if health.allowedMaxMa && health.layer === 'charger'}
            <span class="allowed-mark" aria-hidden="true" style:left={`${mark(health.allowedMaxMa)}%`}></span>
          {/if}
          <span class="installer-mark" aria-hidden="true"></span>
        </div>
      </div>
      <div class="legend">
        <span>{amps(min * 1000)}</span>
        {#if health.allowedMaxMa && health.layer === 'charger'}
          <span>{t('limit.allowed_mark', { current: amps(health.allowedMaxMa) })}</span>
        {/if}
        <span>{t('limit.installer_mark', { current: amps(max * 1000) })}</span>
      </div>
      {#if draft.kind === 'temporary'}
        {@render amount(t('limit.duration'), times, 300, draft.duration, hoursMinutes, value => draft.duration = value, !canEdit)}
      {/if}
    {/if}
    <button class="apply" type="button" disabled={!canEdit || draft.kind === 'temporary' && !clockSet || draft.kind === 'session' && !usable || !runner.enabled(command)}
      onclick={() => runner.run(command)}>{t('limit.apply')}</button>
  {:else}
    <p>{t(visible ? 'limit.not_configured' : 'limit.unavailable')}</p>
  {/if}
  {#if removal}
    <button type="button" disabled={!runner.enabled(removal)} onclick={() => runner.run(removal)}>{t('limit.remove_session')}</button>
  {/if}
  {#if draft.clampNotice && visible && hasRange}
    <p class="note" role="status">{t('limit.clamped')}</p>
  {/if}
  {#if control.phase === 'failed' && control.failure.bounds && (visible || control.failure.bounds.unit === 's')}
    {@const bounds = control.failure.bounds}
    <p class="note" role="status">{t(bounds.unit === 's' ? 'limit.duration_bounds' : 'limit.current_bounds', {
      min: bounds.unit === 's' ? hoursMinutes(bounds.min) : amps(bounds.min),
      max: bounds.unit === 's' ? hoursMinutes(bounds.max) : amps(bounds.max),
    })}</p>
  {:else if feedback(control)}
    <p class="note" role="status">{feedback(control)}</p>
    <Reload {control} />
  {/if}
</div>

<style>
  .marks { position: absolute; inset: 32px 16px auto; height: 7px; pointer-events: none; }
  .marks span { position: absolute; width: 2px; height: 100%; background: var(--linestrong); }
  .marks .allowed-mark { width: 3px; height: 7px; background: var(--ink); }
  .installer-mark { right: 0; }
  .historical { color: var(--muted); }
  .note { font-size: .81rem; color: var(--muted); }
  p { margin: 0; }
</style>
