// D4: the HTTP response accepts an intent, and a later stream state confirms it.
import { ApiError } from './api';
import { limitTarget, type LimitKind } from './charge';
import { isCarKind } from './vehicle';
import type { ApiCode } from './api';
import type { createConnection, State } from './connection.svelte';

const CONFIRM_MS = 5000;

export type Control = 'mode' | 'main' | 'limit' | 'boost';

export type Command =
  | { kind: 'mode'; mode: State['mode'] }
  | { kind: 'permanent-limit'; limitMa: number }
  | { kind: 'temporary-limit'; limitMa: number; durationS: number }
  | { kind: 'session-limit'; by: LimitKind; target: number }
  | { kind: 'boost'; durationS: number | null }
  | { kind: 'stop-boost' }
  | { kind: 'clear-temporary-limit' | 'clear-session-limit' | 'pause' | 'stay-paused' }
  | { kind: 'resume'; start?: boolean };

export interface CommandFailure {
  code: ApiCode;
  status: number;
  key: `command.error.${ApiCode}` | 'charge.gate.unknown';
  retryAfterState: boolean;
  retrySeconds: number | null;
  gates: readonly string[];
  bounds: { min: number; max: number; unit: 'mA' | 's' } | null;
  resetDraft: boolean;
  draftMa: number | null;
  needsPin: boolean;
}

export type ControlState =
  | { phase: 'idle' }
  | { phase: 'pending'; command: Command; accepted: boolean }
  | { phase: 'confirmed'; command: Command }
  | { phase: 'failed'; failure: CommandFailure }
  | { phase: 'not_confirmed'; key: 'command.not_confirmed' };

type Timer = ReturnType<typeof setTimeout>;
interface Attempt {
  command: Command;
  accepted?: { revision: number; deadline: number };
}

const controls: readonly Control[] = ['mode', 'main', 'limit', 'boost'];
const idle: ControlState = { phase: 'idle' };

function controlFor(command: Command): Control {
  switch (command.kind) {
    case 'mode': return 'mode';
    case 'pause':
    case 'stay-paused':
    case 'resume': return 'main';
    case 'boost':
    case 'stop-boost': return 'boost';
    default: return 'limit';
  }
}

function bodyFor(command: Command) {
  switch (command.kind) {
    case 'mode': return { mode: command.mode };
    case 'boost': return { duration_s: command.durationS };
    case 'permanent-limit': return { limit_ma: command.limitMa };
    case 'temporary-limit': return { limit_ma: command.limitMa, duration_s: command.durationS };
    case 'session-limit': return { [command.by === 's' ? 'duration_s' : command.by === 'wh' ? 'energy_wh' : command.by]: command.target };
    default: return {};
  }
}

function confirms(state: State, command: Command, revision: number): boolean {
  const hasRevision = state.settings_rev >= revision;
  const pausedBy = state.status.paused_by;
  switch (command.kind) {
    case 'mode':
      return hasRevision && state.mode === command.mode
        && (command.mode !== 'off' || state.requested.kind === 'pause');
    case 'permanent-limit':
      return hasRevision && state.limits.permanent_ma === command.limitMa;
    case 'temporary-limit':
      return hasRevision && state.limits.temporary?.limit_ma === command.limitMa;
    case 'clear-temporary-limit':
      return hasRevision && state.limits.temporary === null;
    case 'session-limit': {
      const held = limitTarget(state.session_limit, command.by);
      // A reached limit of the car stays when the same or a lower target is asked again.
      return hasRevision && held !== null && (held === command.target
        || isCarKind(command.by) && state.session_limit!.reached && command.target < held);
    }
    case 'clear-session-limit':
      return hasRevision && state.session_limit === null;
    case 'boost': {
      const left = state.boost?.left_s;
      // A state from before the command may still show the Boost that this one replaces.
      return hasRevision && left !== undefined && (command.durationS === null ? left === null
        : left !== null && left <= command.durationS && left > command.durationS - 60);
    }
    case 'stop-boost':
      return hasRevision && !state.boost;
    case 'pause':
      return state.requested.kind === 'pause' && pausedBy === 'user_pause';
    case 'stay-paused':
      return pausedBy === 'user_pause';
    case 'resume':
      // In modes Solar and Scheduled a resume may end as Nova's own pause, which the sun or a slot ends.
      // A start may wait for room: its gate opening confirms it.
      return state.requested.kind === 'run' || pausedBy === 'resuming'
        || (command.start === true && !state.closed_gates.includes('manual_start'))
        || ((state.mode === 'solar' || state.mode === 'scheduled') && pausedBy === 'gate');
  }
}

function nonnegativeInteger(value: unknown): number | null {
  return typeof value === 'number' && Number.isSafeInteger(value) && value >= 0 ? value : null;
}

export function mapCommandError(error: ApiError, draftMa: number | null = null): CommandFailure {
  const { code, status, details } = error;
  const retryAfterState = status === 504 || code === 'outcome_unknown' || code === 'network_error'
    || (code === 'bad_response' && status >= 200 && status < 300);
  const resetDraft = status === 422;
  const needsPin = error.unauthorized;
  const retrySeconds = code === 'too_soon' || code === 'locked_out' ? nonnegativeInteger(details.retry_after_s) : null;
  const gates = code === 'gate_closed' && Array.isArray(details.gates)
    // The wait for a start is no reason to name: the page's own sentence says what to press.
    ? details.gates.filter((gate): gate is string => typeof gate === 'string' && gate !== 'manual_start') : [];
  const unit = code === 'duration_out_of_range' ? 's' : 'mA';
  const min = nonnegativeInteger(unit === 's' ? details.min_s : details.min_ma);
  const max = nonnegativeInteger(unit === 's' ? details.max_s : details.max_ma);
  const bounds: CommandFailure['bounds'] = resetDraft && min !== null && max !== null ? { min, max, unit } : null;
  // A body that is not Nova's (a proxy's login page or error) says nothing about the command.
  const displayCode = retryAfterState || code === 'bad_response' ? 'outcome_unknown' : needsPin ? 'unauthorized' : code;
  return {
    // A refusal by a gate reads as the Charge screen's own sentence for a blocked charge.
    code, status, key: displayCode === 'gate_closed' ? 'charge.gate.unknown' : `command.error.${displayCode}`,
    retryAfterState, retrySeconds, gates, bounds, resetDraft, draftMa: resetDraft ? draftMa : null, needsPin,
  };
}

export function createCommandRunner(connection: ReturnType<typeof createConnection>) {
  let states = $state.raw<Record<Control, ControlState>>({ mode: idle, main: idle, limit: idle, boost: idle });
  let active = $state(true);
  let generation = connection.streamGeneration;
  const attempts = new Map<Control, Attempt>();
  const timers = new Map<Control, Timer>();

  const stopping = $derived(connection.latest?.mode === 'off' && connection.latest.status.kind === 'charging');

  function update(control: Control, state: ControlState) {
    states = { ...states, [control]: state };
  }

  function cancelTimer(control: Control) {
    clearTimeout(timers.get(control));
    timers.delete(control);
  }

  function reset() {
    for (const control of controls) cancelTimer(control);
    attempts.clear();
    states = { mode: idle, main: idle, limit: idle, boost: idle };
  }

  function expire(control: Control) {
    attempts.delete(control);
    cancelTimer(control);
    update(control, { phase: 'not_confirmed', key: 'command.not_confirmed' });
  }

  const detach = connection.onStreamState((state) => {
    if (state === null) {
      active = false;
      reset();
      return;
    }
    if (generation !== connection.streamGeneration) {
      generation = connection.streamGeneration;
      reset();
      return;
    }
    for (const control of controls) {
      const current = states[control];
      if (current.phase === 'failed' && current.failure.retryAfterState) {
        update(control, { phase: 'failed', failure: { ...current.failure, retryAfterState: false } });
      }
      const attempt = attempts.get(control);
      if (!attempt?.accepted) continue;
      if (Date.now() >= attempt.accepted.deadline) {
        expire(control);
      } else if (confirms(state, attempt.command, attempt.accepted.revision)) {
        attempts.delete(control);
        cancelTimer(control);
        update(control, { phase: 'confirmed', command: attempt.command });
      }
    }
  });

  function enabled(target: Control | Command): boolean {
    const control = typeof target === 'string' ? target : controlFor(target);
    const current = states[control];
    if (!active || !connection.health.chargeCommands || (control === 'main' && stopping) || current.phase === 'pending') {
      return false;
    }
    if (current.phase !== 'failed') return true;
    const { retryAfterState, retrySeconds, code } = current.failure;
    const changesAction = code === 'too_soon' && typeof target !== 'string' && target.kind !== 'resume';
    return !retryAfterState && ((retrySeconds ?? 0) === 0 || changesAction);
  }

  function fail(control: Control, attempt: Attempt, error: ApiError) {
    attempts.delete(control);
    const limits = connection.latest?.limits;
    const draftMa = attempt.command.kind === 'temporary-limit' && limits?.temporary
      ? limits.temporary.limit_ma : limits?.permanent_ma ?? null;
    const failure = mapCommandError(error, control === 'limit' ? draftMa : null);
    update(control, { phase: 'failed', failure });
    if (!failure.retrySeconds) return;

    const deadline = Date.now() + failure.retrySeconds * 1000;
    function tick() {
      const remaining = Math.max(0, Math.ceil((deadline - Date.now()) / 1000));
      update(control, { phase: 'failed', failure: { ...failure, retrySeconds: remaining } });
      if (remaining > 0) timers.set(control, setTimeout(tick, 1000));
      else timers.delete(control);
    }
    timers.set(control, setTimeout(tick, 1000));
  }

  async function run(input: Command): Promise<void> {
    const command = { ...input };
    const control = controlFor(command);
    if (!enabled(command)) return;

    const attempt: Attempt = { command };
    cancelTimer(control);
    attempts.set(control, attempt);
    update(control, { phase: 'pending', command, accepted: false });
    const path = command.kind === 'stay-paused' ? 'pause' : command.kind;
    try {
      const answer = await connection.api.command<{ settings_rev?: unknown } | null>(
        `/api/v1/commands/${path}`, bodyFor(command),
      );
      if (attempts.get(control) !== attempt) return;
      const revision = nonnegativeInteger(answer?.settings_rev);
      if (revision === null || revision > 0xffff_ffff) {
        fail(control, attempt, new ApiError('bad_response', 200));
        return;
      }
      // A reached limit of the car or the mode in force asked again changes nothing: no new state would come to
      // confirm it.
      if ((command.kind === 'session-limit' || command.kind === 'mode') && connection.latest && confirms(connection.latest, command, revision)) {
        attempts.delete(control);
        update(control, { phase: 'confirmed', command });
        return;
      }
      attempt.accepted = { revision, deadline: Date.now() + CONFIRM_MS };
      update(control, { phase: 'pending', command, accepted: true });
      timers.set(control, setTimeout(() => expire(control), CONFIRM_MS));
    } catch (error) {
      if (attempts.get(control) !== attempt) return;
      fail(control, attempt, error instanceof ApiError ? error : new ApiError('network_error', 0));
    }
  }

  function teardown() {
    active = false;
    detach();
    reset();
  }

  return {
    get states() { return states; },
    get stopping() { return stopping; },
    enabled, run, teardown,
  };
}
