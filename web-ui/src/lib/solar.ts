/** Solar charging of the Nova v1 API: the installer settings and the `solar` object of the state. */
import type { State } from './connection.svelte';
import { MIN_CHARGE_MA } from './health';
import type { Quantity } from './mqtt';
import { reasonName } from './shedding';

export type SolarSettings = {
  enabled: boolean;
  reference: 'grid' | 'solar_power';
  accepted_grid_power_w: number;
  hold_s: number;
  battery: 'none' | 'battery_first' | 'car_first';
  refresh_delay_s: number;
};
/** An empty number input is null. */
export type SolarForm = Omit<SolarSettings, 'accepted_grid_power_w' | 'hold_s' | 'refresh_delay_s'> & {
  accepted_grid_power_w: number | null;
  hold_s: number | null;
  refresh_delay_s: number | null;
};
export type Solar = {
  enabled: boolean;
  state: 'off' | 'waiting' | 'following' | 'holding' | 'no_data';
  reason: string | null;
  hold_left_ms: number | null;
  grid_power_w: number | null;
  battery_power_w: number | null;
  solar_power_w: number | null;
};

/** The whole document. The form refuses an emptied number before this. */
export function toSolarUpdate({ accepted_grid_power_w, hold_s, refresh_delay_s, ...rest }: SolarForm): SolarSettings {
  return {
    ...rest,
    accepted_grid_power_w: Math.round(accepted_grid_power_w ?? 0),
    hold_s: Math.round(hold_s ?? 0),
    refresh_delay_s: Math.round(refresh_delay_s ?? 0),
  };
}

/** The measurements solar charging cannot work without (`used`), and those it can use (`shown`). */
export function solarInputs(settings: Pick<SolarSettings, 'enabled' | 'reference' | 'battery'> | undefined) {
  if (!settings?.enabled) return { used: [], shown: [] };
  const grid = settings.reference === 'grid';
  const used: Quantity[] = !grid ? ['solar_power']
    : settings.battery === 'car_first' ? ['grid_power', 'battery_power'] : ['grid_power'];
  const shown: Quantity[] = grid && settings.battery === 'battery_first' ? [...used, 'battery_power'] : used;
  return { used, shown };
}

/** Whether the sun sets the current: mode Solar, or mode Scheduled when it decides (design D1). */
export function sunDecides(state: State): boolean {
  return state.mode === 'solar' || (state.mode === 'scheduled' && !!state.solar && state.solar.state !== 'off');
}

/** Whether the charge is paused only because there is not enough sun: only the user can keep it from starting. */
export function waitsForSun(state: State): boolean {
  return sunDecides(state) && state.vehicle_connected === true && state.limits.binding === 'solar'
    && (state.limits.caps.solar ?? MIN_CHARGE_MA) < MIN_CHARGE_MA
    && state.closed_gates.every(gate => gate === 'below_minimum');
}

export type SolarBanner = { key: string; why?: string; holdMs?: number; warning?: boolean };

/** The Charge banner while the sun decides, or null when another cap decides. `why` is a message key. */
export function solarBanner(state: State): SolarBanner | null {
  if (!sunDecides(state)) return null;
  const paused = state.status.paused_by;
  if (paused === 'user_pause' || paused === 'external') return { key: `charge.paused.${paused}` };
  if (state.limits.binding !== 'solar') return null;
  const gate = state.closed_gates.find(gate => gate !== 'below_minimum');
  if (gate) return { key: `charge.gate.${gate}` };
  const solar = state.solar;
  const holdMs = solar?.hold_left_ms ?? undefined;
  switch (solar?.state) {
    case 'holding':
      return { key: 'solar.banner.holding', holdMs };
    case 'no_data':
      if (solar.reason === 'option_off') return { key: 'solar.banner.off', warning: true };
      return {
        key: holdMs === undefined ? 'solar.banner.no_value' : 'solar.banner.no_value_hold',
        why: `shedding.why.${reasonName(solar.reason)}`, holdMs, warning: true,
      };
    case 'waiting':
      return { key: 'solar.banner.waiting' };
    default:
      return { key: 'solar.banner.following' };
  }
}
