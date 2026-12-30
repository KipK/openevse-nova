import type { State } from './connection.svelte';
import type { Command } from './commands.svelte';
import { formatNumber, t } from './i18n.svelte';
import { carKinds, isRange, type CarKind } from './vehicle';
import { waitsForSun } from './solar';
import { MIN_CHARGE_MA } from './health';

function onlyScheduleGate({ closed_gates: gates }: State): boolean {
  return gates.length > 0 && gates.every(gate => gate === 'schedule');
}

/** Whether Nova only waits for a slot: only the user can keep the charge from starting. */
function waitsForSlot(state: State): boolean {
  return state.vehicle_connected === true && onlyScheduleGate(state);
}

export const warningSymbol = '▲';

/** Whether the lack of a badge, or of anything to read one with, keeps the charger from starting. */
export function needsBadge({ rfid }: State): boolean {
  return !!rfid && rfid !== 'off' && rfid !== 'granted';
}

/** What the Charge screen says of access by badge, or null. A wait is not said of a charger without a car. */
export function accessKey(state: State): string | null {
  switch (state.rfid) {
    case 'waiting': return state.vehicle_connected === false ? null : 'rfid.waiting';
    case 'unknown_badge': return 'rfid.unknown_badge';
    case 'reader_error': return 'badge.error.reader_unavailable';
    case 'settings_error': return 'badge.error.settings_unreadable';
    default: return null;
  }
}

/** The name of a fault state of the controller, with its number. */
export function faultText(code: number): string {
  const key = `fault.${code}`;
  const name = t(key);
  return t('charge.fault_code', { name: name === key ? t('fault.unknown') : name, code: formatNumber(code) });
}

export function formatDuration(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const remainder = String(whole % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${remainder}` : `${minutes}:${remainder}`;
}

/** `session_limit` of the state: a time or an energy, counted, or a value of the car to reach. */
type CountedLimit = { target_s: number; used_s: number } | { target_wh: number; used_wh: number };
export type SessionLimit = { reached: boolean }
  & (CountedLimit | { target_soc_pct: number } | { target_range_km: number } | { target_range_mi: number });
export type LimitKind = 's' | 'wh' | CarKind;

/** The kind of the limit in force. */
export function limitKind(limit: SessionLimit | null | undefined): LimitKind | null {
  return limit ? (['s', 'wh', ...carKinds] as const).find(kind => `target_${kind}` in limit) ?? null : null;
}

/** The target of the limit in force, if it is of the kind asked for. */
export function limitTarget(limit: SessionLimit | null | undefined, kind: LimitKind): number | null {
  return (limit as Record<string, number> | null | undefined)?.[`target_${kind}`] ?? null;
}

/** The limit in force if it counts a time or an energy. */
export function countedLimit(limit: SessionLimit | null | undefined): (SessionLimit & CountedLimit) | null {
  return limit && ('target_s' in limit || 'target_wh' in limit) ? limit : null;
}

/** "30 min", "2 h", "1 h 05": the same in both languages. */
export function hoursMinutes(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (!hours) return `${minutes} min`;
  return minutes % 60 ? `${hours} h ${String(minutes % 60).padStart(2, '0')}` : `${hours} h`;
}

/** What the screen says of a limit. Used is cut to a minute or 0.1 kWh, and left is the rest, so that they add up. */
export function limitTexts(limit: SessionLimit & CountedLimit) {
  const time = 'target_s' in limit;
  const [target, used] = time ? [limit.target_s, limit.used_s] : [limit.target_wh, limit.used_wh];
  const done = used - used % (time ? 60 : 100);
  const text = (value: number) => time ? hoursMinutes(value) : t('unit.energy', { value: formatNumber(value / 1000) });
  return { time, target: text(target), used: time ? text(done) : formatNumber(done / 1000), left: text(target - done) };
}

export function mainAction(state: State | null): { key: string; command?: Command } | null {
  if (!state) return null;
  const { mode, status, requested, vehicle_connected, resume_in_ms } = state;
  if (mode === 'off') return status.kind === 'charging'
    ? { key: 'charge.action.stopping' }
    : { key: 'charge.action.normal', command: { kind: 'mode', mode: 'normal' } };
  if (status.kind === 'fault' || status.kind === 'disabled') return null;
  // Before the other waits: nothing else starts without a badge, and only a remote start stands for one.
  if (needsBadge(state)) {
    // Refused while a cap other than the sun's is under the minimum.
    const capped = state.closed_gates.includes('below_minimum') && Object.entries(state.limits.caps)
      .some(([source, ma]) => source !== 'solar' && ma !== null && ma < MIN_CHARGE_MA);
    return state.remote_start && !capped && vehicle_connected && (state.rfid === 'waiting' || state.rfid === 'unknown_badge')
      ? { key: `charge.action.badge_free${state.session_limit?.reached ? '_unlimited' : ''}`, command: { kind: 'resume' } }
      : null;
  }
  // A start is not offered without a car; an unknown presence keeps it.
  const start = state.closed_gates.includes('manual_start');
  if (start && vehicle_connected === false) return null;
  const resume: Command = { kind: 'resume', start };
  if (status.paused_by === 'user_pause') {
    return { key: 'charge.action.resume', command: resume };
  }
  // Before the waits: the resume ends the limit, and is judged without it.
  if (state.session_limit?.reached) return { key: 'charge.action.resume_unlimited', command: resume };
  // Load shedding does not refuse a start; any other gate does.
  if (start) {
    const startable = state.closed_gates.every(gate => gate === 'manual_start' || gate === 'below_minimum');
    return startable ? { key: 'boost.start', command: resume } : null;
  }
  if (status.paused_by === 'gate' || status.paused_by === 'min_off_time') {
    return resume_in_ms === null && !waitsForSun(state) && !waitsForSlot(state) ? null
      : { key: 'charge.action.stay_paused', command: { kind: 'stay-paused' } };
  }
  // During a wake the pilot is briefly off, so the charger cannot tell whether the car is still there.
  if ((requested.kind === 'run' && vehicle_connected) || state.vehicle_wake === 'waking') {
    return { key: 'charge.action.pause', command: { kind: 'pause' } };
  }
  return null;
}

type Progress = { percent: number; mark: number | null };

function filledTo(value: number, target: number, mark: number | null = null): Progress | null {
  return target > 0 ? { percent: Math.min(100, Math.max(0, value / target * 100)), mark } : null;
}

/** How full the status block is, and where the battery stops the charge; null without anything to follow. */
export function progress(state: State): Progress | null {
  const { vehicle, session_limit: limit } = state;
  if (state.vehicle_connected !== true) return null;
  const kind = limitKind(limit);
  // Only what the screen also says in words: a range limit takes the place of the battery there, even without a value.
  if (kind && isRange(kind)) {
    const range = vehicle?.[kind];
    return range == null ? null : filledTo(range, limitTarget(limit, kind)!);
  }
  if (vehicle?.soc_pct != null) return filledTo(vehicle.soc_pct, 100, limitTarget(limit, 'soc_pct'));
  const counted = countedLimit(limit);
  if (!counted) return null;
  return 'target_s' in counted ? filledTo(counted.used_s, counted.target_s) : filledTo(counted.used_wh, counted.target_wh);
}

function unplugged({ status, vehicle_connected }: State): boolean {
  return status.kind === 'disconnected' || (vehicle_connected === false && status.kind !== 'charging');
}

export function isFault({ status, closed_gates }: State): boolean {
  return status.kind === 'fault' || closed_gates.includes('controller_fault');
}

/** The icon behind the status block; `state` is null while it says nothing of the charger now. The first that applies. */
export function scene(state: State | null) {
  if (!state) return 'offline';
  const { status, limits } = state;
  if (isFault(state)) return 'fault';
  // While power still flows, nothing says that the charge has stopped.
  if (status.kind !== 'charging') {
    if (unplugged(state)) return 'plug';
    if (state.session_limit?.reached) return 'flag';
    if (status.paused_by === 'user_pause' || status.kind === 'disabled' || state.mode === 'off') return 'pause';
    if (onlyScheduleGate(state)) return 'schedule';
  }
  if (limits.binding === 'load_shedding') return 'shedding';
  if (state.boost) return 'boost';
  if (limits.binding === 'solar') return 'solar';
  if (status.kind === 'paused') return 'pause';
  return status.kind === 'charging' ? 'charge' : 'vehicle';
}

/** The colour of the status block; `hindered` when something other than a choice of the user limits or blocks the charge. */
export function stateTone(state: State, hindered: boolean) {
  if (isFault(state)) return 'fault';
  if (unplugged(state)) return 'idle';
  if (hindered) return 'warning';
  if (state.status.kind === 'charging') return 'accent';
  return state.mode === 'off' ? 'idle' : 'info';
}
