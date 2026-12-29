// Health derivation (design D3, task 5.4): a pure function of (connection, latest state) that says which layer is at
// fault, what the banner is, how values are shown and which controls are enabled. Layers are checked in D3's order
// and the first match wins. "Current hidden" (I2, I5, I17): no figure from the limits while the controller link is not
// up or Nova is stalled, because the state's limits then no longer describe what the controller does.

import type { RequestKind } from './api';

/** The browser <-> Nova stream as the connection store (5.2) sees it. */
export interface Connection {
  /** The stream is open. */
  open: boolean;
  /** Local receive time of the last stream message (ms, same clock as `nowMs`), null before the first state. */
  lastMessageAtMs: number | null;
}

/** The fields of a State (`api/openapi.yaml`) that the health layers read. */
export interface Measurement {
  value: number;
  age_ms: number;
  stale: boolean;
}
export interface HealthState {
  link: 'syncing' | 'up' | 'down' | 'unsupported';
  status: { kind: 'unknown' | 'disconnected' | 'connected' | 'charging' | 'paused' | 'disabled' | 'fault' };
  mode: 'normal' | 'solar' | 'scheduled' | 'off';
  limits: { permitted_ma: number; binding?: string };
  measurements: Record<string, Measurement | null>;
}

/** `measurements.voltage_source`: whether `voltage_mv` is a meter reading or the configured nominal voltage. */
export function voltageSource(measurements: HealthState['measurements'] | undefined): 'measured' | 'nominal' | null {
  const source: unknown = (measurements as Record<string, unknown> | undefined)?.voltage_source;
  return source === 'measured' || source === 'nominal' ? source : null;
}

/** Whether the controller is older than 8.2.3, the first version with all that Nova needs. False if unreadable. */
export function controllerTooOld(firmware = ''): boolean {
  const [, major, minor, patch] = /^D?(\d+)\.(\d+)\.(\d+)/.exec(firmware) ?? [];
  return Number(major) * 1e6 + Number(minor) * 1e3 + Number(patch) < 8_002_003;
}

export type Layer = 'browser' | 'nova' | 'controller' | 'syncing' | 'charger';

/** Lowest current a vehicle can charge at: a lower cap is a pause. */
export const MIN_CHARGE_MA = 6000;

/** D2: the link is lost after 12 s without any message. */
export const SILENCE_MS = 12_000;

export interface Health {
  layer: Layer;
  /** The D3 banner; null in the charger layer (D5 decides there). Keys are i18n keys. */
  banner: { level: 'fault' | 'info'; key: string } | null;
  /** No figure from the limits anywhere: allowed maximum, cap values, slider mark (I2, I5, I17). */
  currentHidden: boolean;
  /** The allowed maximum to show (`limits.permitted_ma`), null when hidden or no state. */
  allowedMaxMa: number | null;
  /** Colour of the allowed-maximum block: amber on a lost controller link or a Nova stall. */
  allowedMaxTone: 'neutral' | 'amber';
  /** The whole page's values are as of the last message (browser layer): greyed with "as of hh:mm:ss". */
  greyedAsOfMs: number | null;
  /** Mode, pause/resume, permanent and temporary limits, clear of the temporary limit. */
  chargeCommands: boolean;
  /** Installer login and PIN, commissioning and limits, Wi-Fi and system, AP password, restart, reset, update. */
  installerActions: boolean;
}

export type MeasurementView =
  | { show: 'live'; value: number }
  | { show: 'greyed'; value: number; ageMs: number }
  | { show: 'none' };

export function deriveHealth(conn: Connection, state: HealthState | null, nowMs: number): Health {
  const silent = conn.lastMessageAtMs === null || nowMs - conn.lastMessageAtMs > SILENCE_MS;
  if (!conn.open || silent || state === null) {
    return {
      layer: 'browser', banner: { level: 'fault', key: 'health.no_connection' },
      currentHidden: state === null || hiddenByState(state),
      allowedMaxMa: state === null || hiddenByState(state) ? null : allowedMax(state),
      allowedMaxTone: state !== null && hiddenByState(state) ? 'amber' : 'neutral',
      greyedAsOfMs: conn.lastMessageAtMs, chargeCommands: false, installerActions: false,
    };
  }
  const base = { greyedAsOfMs: null, installerActions: true };
  if (state.status.kind === 'unknown' && state.link === 'up') {
    return { ...base, layer: 'nova', banner: { level: 'fault', key: 'health.nova_stalled' }, currentHidden: true,
      allowedMaxMa: null, allowedMaxTone: 'amber', chargeCommands: false };
  }
  if (state.link === 'down' || state.link === 'unsupported') {
    return { ...base, layer: 'controller',
      banner: { level: 'fault', key: state.link === 'down' ? 'health.controller_down' : 'health.controller_unsupported' },
      currentHidden: true, allowedMaxMa: null, allowedMaxTone: 'amber', chargeCommands: false };
  }
  if (state.link === 'syncing') {
    return { ...base, layer: 'syncing', banner: { level: 'info', key: 'health.syncing' }, currentHidden: true,
      allowedMaxMa: null, allowedMaxTone: 'neutral', chargeCommands: false };
  }
  return { ...base, layer: 'charger', banner: null, currentHidden: false, allowedMaxMa: allowedMax(state),
    allowedMaxTone: 'neutral', chargeCommands: true };
}

/** A load shedding cap under 6 A is a pause: nothing is allowed then, and the cap itself stays in the details. */
function allowedMax({ limits }: HealthState): number {
  return limits.binding === 'load_shedding' && limits.permitted_ma < MIN_CHARGE_MA ? 0 : limits.permitted_ma;
}

function hiddenByState(state: HealthState): boolean {
  return state.link !== 'up' || state.status.kind === 'unknown';
}

/** How one measurement is shown in the given health (D3 "Values" column). */
export function measurementView(health: Health, m: Measurement | null): MeasurementView {
  if (m === null) return { show: 'none' };
  switch (health.layer) {
    case 'nova':
    case 'syncing':
      return { show: 'none' };
    case 'browser':
      // Greyed as of the last message: the page shows the receive time (`greyedAsOfMs`), not per-value ages.
      return { show: 'greyed', value: m.value, ageMs: m.age_ms };
    case 'controller':
      return { show: 'greyed', value: m.value, ageMs: m.age_ms };
    case 'charger':
      return m.stale ? { show: 'greyed', value: m.value, ageMs: m.age_ms } : { show: 'live', value: m.value };
  }
}

/** The API client's hook (5.1): no request without the stream; installer actions survive a link loss or a stall. */
export function allowsRequest(health: Health, kind: RequestKind): boolean {
  if (health.layer === 'browser') return false;
  if (kind === 'command') return health.chargeCommands;
  return true;
}

/**
 * Nova's own energy figures (`energy.*`) have no age: they are Nova's counters, not controller readings, served by
 * core 0, so they stay visible in every layer (link down, Nova stalled, syncing, after an unplug) until the next
 * plug-in. Greyed with the whole page when the browser lost Nova; "none" only before the first state.
 */
export function energyView(health: Health, value: number | null | undefined): MeasurementView {
  if (value == null) return { show: 'none' };
  return health.layer === 'browser' ? { show: 'greyed', value, ageMs: 0 } : { show: 'live', value };
}
