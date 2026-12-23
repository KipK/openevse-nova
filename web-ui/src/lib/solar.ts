/** Solar charging of the Nova v1 API: the installer settings and the `solar` object of the state. */
import type { Quantity } from './mqtt';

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

