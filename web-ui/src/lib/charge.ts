import type { State } from './connection.svelte';
import type { Command } from './commands.svelte';
import { waitsForSun } from './solar';

export const warningSymbol = '▲';

export function formatDuration(seconds: number): string {
  const whole = Math.max(0, Math.floor(seconds));
  const hours = Math.floor(whole / 3600);
  const minutes = Math.floor(whole / 60) % 60;
  const remainder = String(whole % 60).padStart(2, '0');
  return hours ? `${hours}:${String(minutes).padStart(2, '0')}:${remainder}` : `${minutes}:${remainder}`;
}

export function mainAction(state: State | null): { key: string; command?: Command } | null {
  if (!state) return null;
  const { mode, status, requested, vehicle_connected, resume_in_ms } = state;
  if (mode === 'off') return status.kind === 'charging'
    ? { key: 'charge.action.stopping' }
    : { key: 'charge.action.normal', command: { kind: 'mode', mode: 'normal' } };
  if (status.kind === 'fault' || status.kind === 'disabled') return null;
  switch (status.paused_by) {
    case 'external':
    case 'user_pause':
      return { key: 'charge.action.resume', command: { kind: 'resume' } };
    case 'gate':
    case 'min_off_time':
      return resume_in_ms === null && !waitsForSun(state) ? null
        : { key: 'charge.action.stay_paused', command: { kind: 'stay-paused' } };
  }
  if (requested.kind === 'run' && vehicle_connected) {
    return { key: 'charge.action.pause', command: { kind: 'pause' } };
  }
  return null;
}
