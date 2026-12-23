/** The installer MQTT and measurements documents of the Nova v1 API. */
export const quantities = [
  'grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit',
  'battery_power', 'solar_power',
] as const;
export type Quantity = typeof quantities[number];
/** Unit message key per quantity (watts positive = import, amperes, volts line to neutral). */
export const unitKey: Record<Quantity, string> = {
  grid_power: 'unit.watts', grid_voltage: 'unit.voltage', grid_current_l1: 'unit.amps', grid_current_l2: 'unit.amps',
  grid_current_l3: 'unit.amps', grid_power_limit: 'unit.watts',
  battery_power: 'unit.watts', solar_power: 'unit.watts',
};

export type Reading = { value_milli?: number; error?: 'too_long' | 'not_a_number' | 'out_of_range'; age_ms: number; retained?: boolean };
export type MqttState = 'disabled' | 'waiting_network' | 'connecting' | 'connected' | 'backoff' | 'yielded';
export type MqttStatus = {
  state: MqttState;
  last_error: 'dns' | 'tcp' | 'timeout' | 'refused_auth' | 'refused' | 'protocol' | 'no_memory' | null;
  last_error_age_ms: number | null;
  connected_for_ms: number | null;
  dropped: { retained: number; unknown_topic: number; oversized: number };
};

export type MqttSettings = {
  enabled: boolean;
  host: string;
  port: number;
  protocol: '5' | '3.1.1';
  client_id: string;
  user: string;
  base_topic: string;
};
export type MqttDocument = MqttSettings & { password_set: boolean; status: MqttStatus };

export type MeasurementSettings = Record<`${Quantity}_topic`, string> & { use_retained: boolean };
export type MeasurementsDocument = MeasurementSettings & { mqtt_state: MqttState; readings: Record<Quantity, Reading | null> };

/** A number input binds a number, or null when it is emptied; an empty port is sent as 0 and refused by the device. */
export type MqttForm = Omit<MqttSettings, 'port'> & { port: number | null; password: string; clear_password: boolean };

export function toForm({ password_set: _, status: __, ...settings }: MqttDocument): MqttForm {
  return { ...settings, password: '', clear_password: false };
}

/** The whole document; `password` only when the installer typed one or chose to clear it. Without a user the password goes too. */
export function toUpdate({ password, clear_password, port, ...settings }: MqttForm): Record<string, unknown> {
  const update: Record<string, unknown> = { ...settings, port: Number.isInteger(port) ? port : 0 };
  if (!settings.user || (!password && clear_password)) update.password = '';
  else if (password) update.password = password;
  return update;
}

/** The PUT document. It always carries `use_retained`: an absent one would mean false. */
export function toTopics({ mqtt_state: _, readings: __, ...topics }: MeasurementsDocument): MeasurementSettings {
  return topics;
}

export const hasNoTopic = (stored: MeasurementsDocument) => quantities.every(quantity => !stored[`${quantity}_topic`]);

/**
 * The rows of the Measurements page, placed from the stored documents only. A stored topic is never folded or hidden.
 * L2 and L3 do not exist on a single-phase unit unless stored, so that they can be cleared.
 */
export function placeRows(topics: MeasurementSettings, needed: readonly Quantity[], singlePhase: boolean, unfoldAll: boolean) {
  const existing = quantities.filter(quantity => !singlePhase || !!topics[`${quantity}_topic`]
    || (quantity !== 'grid_current_l2' && quantity !== 'grid_current_l3'));
  const shown = existing.filter(quantity => unfoldAll || quantity === 'grid_power' || quantity === 'grid_voltage'
    || needed.includes(quantity) || !!topics[`${quantity}_topic`]);
  return { shown, folded: existing.filter(quantity => !shown.includes(quantity)) };
}
