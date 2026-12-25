import type { State } from './connection.svelte';
import type { Command } from './commands.svelte';
import { formatNumber, t } from './i18n.svelte';
import { waitsForSun } from './solar';

/** Whether Nova only waits for a slot: only the user can keep the charge from starting. */
function waitsForSlot(state: State): boolean {
  return state.vehicle_connected === true && state.closed_gates.length > 0 && state.closed_gates.every(gate => gate === 'schedule');
}

export const warningSymbol = '▲';

export function formatDuration(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const remainder = String(whole % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${remainder}` : `${minutes}:${remainder}`;
}

/** `session_limit` of the state: a time or an energy. */
export type SessionLimit = { reached: boolean } & ({ target_s: number; used_s: number } | { target_wh: number; used_wh: number });

/** The target of the limit in force, if it is of the kind asked for. */
export function limitTarget(limit: SessionLimit | null | undefined, byEnergy: boolean): number | null {
  if (!limit) return null;
  if ('target_wh' in limit) return byEnergy ? limit.target_wh : null;
  return byEnergy ? null : limit.target_s;
}

/** "30 min", "2 h", "1 h 05": the same in both languages. */
export function hoursMinutes(seconds: number): string {
  const minutes = Math.floor(seconds / 60);
  const hours = Math.floor(minutes / 60);
  if (!hours) return `${minutes} min`;
  return minutes % 60 ? `${hours} h ${String(minutes % 60).padStart(2, '0')}` : `${hours} h`;
}

/** "1:30": the time left of a Boost, to the minute above. */
export function hourMinutes(seconds: number): string {
  const minutes = Math.ceil(Math.max(0, seconds) / 60);
  return `${Math.floor(minutes / 60)}:${String(minutes % 60).padStart(2, '0')}`;
}

/** What the screen says of a limit. Used is cut to a minute or 0.1 kWh, and left is the rest, so that they add up. */
export function limitTexts(limit: SessionLimit) {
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
  if (status.paused_by === 'external' || status.paused_by === 'user_pause') {
    return { key: 'charge.action.resume', command: { kind: 'resume' } };
  }
  // Before the waits: the resume ends the limit, and is judged without it.
  if (state.session_limit?.reached) return { key: 'charge.action.resume_unlimited', command: { kind: 'resume' } };
  if (status.paused_by === 'gate' || status.paused_by === 'min_off_time') {
    return resume_in_ms === null && !waitsForSun(state) && !waitsForSlot(state) ? null
      : { key: 'charge.action.stay_paused', command: { kind: 'stay-paused' } };
  }
  if (requested.kind === 'run' && vehicle_connected) {
    return { key: 'charge.action.pause', command: { kind: 'pause' } };
  }
  return null;
}
