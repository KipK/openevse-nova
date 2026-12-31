/** Load shedding of the Nova v1 API: the installer settings and the `shedding` object of the state. */
import type { State } from './connection.svelte';
import { MIN_CHARGE_MA } from './health';

export type SheddingSettings = {
  enabled: boolean;
  power_limit_w: number | null;
  current_limit_ma: number | null;
  refresh_delay_s: number;
  fallback: 'stop' | 'min';
  rise_filter_s: number;
};

export const inputNames = ['grid_power', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3'] as const;
/** The measurements load shedding cannot work without, for the typed or the stored limits. */
export function neededInputs(enabled: boolean, powerSet: boolean, currentSet: boolean, phases: 1 | 3 | undefined) {
  if (!enabled) return [];
  return inputNames.filter(name => name === 'grid_power' ? powerSet
    : currentSet && (phases === 3 || (phases === 1 && name === 'grid_current_l1')));
}
export type SheddingInput = {
  status: 'missing' | 'waiting' | 'live' | 'stale' | 'error';
  value_milli: number | null;
  age_ms: number | null;
  retained?: true;
};
export type Shedding = {
  state: 'off' | 'active' | 'fallback';
  fallback: 'stop' | 'min' | null;
  reason: string | null;
  power_limit_w: number | null;
  inputs: Partial<Record<typeof inputNames[number], SheddingInput>>;
};

/** The form holds amperes per phase; the API holds milliamperes. An empty number input is null. */
export type SheddingForm = Omit<SheddingSettings, 'current_limit_ma' | 'refresh_delay_s' | 'rise_filter_s'> & {
  current_limit_a: number | null;
  refresh_delay_s: number | null;
  rise_filter_s: number | null;
};

export function toForm({ current_limit_ma, ...settings }: SheddingSettings): SheddingForm {
  return { ...settings, current_limit_a: current_limit_ma === null ? null : current_limit_ma / 1000 };
}

/** The whole document. The form refuses an emptied delay before this. */
export function toUpdate({ current_limit_a, power_limit_w, refresh_delay_s, rise_filter_s, ...rest }: SheddingForm): SheddingSettings {
  return {
    ...rest,
    power_limit_w: power_limit_w === null ? null : Math.round(power_limit_w),
    current_limit_ma: current_limit_a === null ? null : Math.round(current_limit_a * 1000),
    refresh_delay_s: Math.round(refresh_delay_s ?? 0),
    rise_filter_s: Math.round(rise_filter_s ?? 0),
  };
}

const reasons = ['no_source', 'input_missing', 'input_stale', 'input_error', 'waiting_readings', 'settings_unreadable', 'overrun_signal'];
/** A reason this build does not know still gets a plain sentence. */
export const reasonName = (reason: string | null | undefined) => reason && reasons.includes(reason) ? reason : 'unknown';
/** These end only when somebody changes the settings. */
export const needsInstaller = ['no_source', 'input_missing', 'settings_unreadable'];

/** Mode Off and a user pause need the user: nothing resumes by itself then. */
export function isHeld(state: State): boolean {
  return state.mode === 'off' || state.status.paused_by === 'user_pause';
}

/** Whether load shedding pauses the charge: its cap binds and is too low to charge at. */
export function pausedByShedding(state: State): boolean {
  return state.limits.binding === 'load_shedding'
    && (state.limits.caps.load_shedding ?? state.limits.permitted_ma) < MIN_CHARGE_MA;
}

/** The Charge banner while load shedding is the binding cap, or null. `why` is a message key. */
export function sheddingBanner(state: State): { key: string; why?: string } | null {
  if (state.limits.binding !== 'load_shedding') return null;
  const shedding = state.shedding;
  const signal = shedding?.reason === 'overrun_signal';
  const fallback = signal || shedding?.state === 'fallback';
  const why = fallback ? `shedding.why.${reasonName(shedding.reason)}` : undefined;
  if (!pausedByShedding(state)) {
    if (!fallback) return { key: 'shedding.banner.reduced' };
    return { key: state.status.kind === 'charging' ? 'shedding.banner.slowed' : 'shedding.banner.limited', why };
  }
  // A car waiting for Start does not resume by itself either.
  if (isHeld(state) || state.closed_gates.includes('manual_start')) {
    return { key: 'shedding.banner.held', why: why ?? 'shedding.why.house' };
  }
  if (!fallback) return { key: 'shedding.banner.paused_house' };
  if (!signal && shedding!.fallback === 'min') return { key: 'shedding.banner.paused_min' };
  return { key: needsInstaller.includes(shedding!.reason ?? '') ? 'shedding.banner.paused_fix' : 'shedding.banner.paused', why };
}

/** Load shedding and solar charging close no gate of their own: their pause is a cap below 6 A, so they are named
 * instead of "below minimum". */
export function gateKey(gate: string, state: State | null): string {
  const binding = state?.limits.binding;
  const named = gate === 'below_minimum' && (binding === 'load_shedding' || binding === 'solar');
  return `charge.gate.${named ? binding : gate}`;
}
