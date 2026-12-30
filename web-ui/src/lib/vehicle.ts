/** The values of the car (`vehicle` of the state, `/api/v1/installer/vehicle`): change m3-vehicle-data. */
import { formatNumber, t } from './i18n.svelte';
import type { Reading, MqttState } from './mqtt';

/** A member is there only with its source set, MQTT or HTTP; null while the value is not available. */
export type Vehicle = Partial<Record<
  'soc_pct' | 'range_km' | 'range_mi' | 'charge_time_left_s' | 'charge_limit_pct' | 'soc_age_s' | 'range_age_s', number | null
>>;

/** A limit on a value of the car, named as in the command and in the state (`target_…` there). */
export const carKinds = ['soc_pct', 'range_km', 'range_mi'] as const;
export type CarKind = typeof carKinds[number];
export const isCarKind = (kind: string): kind is CarKind => (carKinds as readonly string[]).includes(kind);
export const isRange = (kind: string): kind is 'range_km' | 'range_mi' => kind.startsWith('range');

const units = { soc_pct: 'unit.percent', range_km: 'unit.km', range_mi: 'unit.mi' } as const;
/** "80 %", "312 km". */
export const carText = (kind: CarKind, value: number) => t(units[kind], { value: formatNumber(value) });

/** The unit of the range read now, if a range source is set. */
export function rangeKind(vehicle: Vehicle | null | undefined): CarKind | null {
  if (!vehicle) return null;
  return 'range_km' in vehicle ? 'range_km' : 'range_mi' in vehicle ? 'range_mi' : null;
}

/** Seconds since the value arrived, `sinceMs` after the state that told it; null when retained. */
export function carAge(vehicle: Vehicle, kind: CarKind, sinceMs: number): number | null {
  const age = vehicle[isRange(kind) ? 'range_age_s' : 'soc_age_s'];
  return age == null ? null : age + sinceMs / 1000;
}

export type VehicleSettings = {
  soc_topic: string; range_topic: string; range_unit: 'km' | 'mi'; charge_time_left_topic: string; charge_limit_topic: string;
  http_inputs: VehicleInput[];
};
export const vehicleInputs = ['soc', 'range', 'charge_time_left', 'charge_limit'] as const;
export type VehicleInput = typeof vehicleInputs[number];
export type VehicleDocument = VehicleSettings & {
  mqtt_state: MqttState; readings: Record<VehicleInput, Reading | null>; refused: `${VehicleInput}_topic`[];
};

export function toVehicleSettings({ mqtt_state: _, readings: __, refused: ___, ...settings }: VehicleDocument): VehicleSettings {
  return settings;
}
