/** The installer MQTT document of `GET`/`PUT /api/v1/installer/mqtt` (Nova v1 API). */
export const quantities = ['grid_power', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_voltage'] as const;
export type Quantity = typeof quantities[number];
/** Unit message key per quantity (D4: watts positive = import, amperes, volts line to neutral). */
export const unitKey: Record<Quantity, string> = {
  grid_power: 'unit.watts', grid_current_l1: 'unit.amps', grid_current_l2: 'unit.amps', grid_current_l3: 'unit.amps', grid_voltage: 'unit.voltage',
};

export type Reading = { value_milli?: number; error?: 'too_long' | 'not_a_number' | 'out_of_range'; age_ms: number; retained?: boolean };
export type MqttStatus = {
  state: 'disabled' | 'waiting_network' | 'connecting' | 'connected' | 'backoff' | 'yielded';
  last_error: 'dns' | 'tcp' | 'timeout' | 'refused_auth' | 'refused' | 'protocol' | 'no_memory' | null;
  last_error_age_ms: number | null;
  connected_for_ms: number | null;
  dropped: { retained: number; unknown_topic: number; oversized: number };
  readings: Record<Quantity, Reading | null> & { grid_power_limit?: Reading | null };
};

export type MqttSettings = {
  enabled: boolean;
  host: string;
  port: number;
  protocol: '5' | '3.1.1';
  client_id: string;
  user: string;
  base_topic: string;
  use_retained: boolean;
  /** Absent from a unit without load shedding: it is then neither shown nor sent. */
  grid_power_limit_topic?: string;
} & Record<`${Quantity}_topic`, string>;
export type MqttDocument = MqttSettings & { password_set: boolean; status: MqttStatus };

/** A number input binds a number, or null when it is emptied; an empty port is sent as 0 and refused by the device. */
export type MqttForm = Omit<MqttSettings, 'port'> & { port: number | null; password: string; clear_password: boolean };

export const topicFields = quantities.map(quantity => `${quantity}_topic` as const);

/** A single-phase unit has no L2 and L3. A stored topic still shows: Nova subscribes to it, and it can be cleared. */
export function shownQuantities(settings: MqttSettings, singlePhase: boolean): Quantity[] {
  return quantities.filter(quantity => {
    const threePhaseOnly = quantity === 'grid_current_l2' || quantity === 'grid_current_l3';
    return !singlePhase || !threePhaseOnly || settings[`${quantity}_topic`] !== '';
  });
}

export function toForm({ password_set: _, status: __, ...settings }: MqttDocument): MqttForm {
  // An absent `use_retained` on PUT means false, so the form always carries the stored value as a boolean.
  return { ...settings, use_retained: settings.use_retained === true, password: '', clear_password: false };
}

/** The whole document; `password` only when the installer typed one or chose to clear it. Without a user the password goes too. */
export function toUpdate({ password, clear_password, port, ...settings }: MqttForm): Record<string, unknown> {
  const update: Record<string, unknown> = { ...settings, port: Number.isInteger(port) ? port : 0 };
  if (!settings.user || (!password && clear_password)) update.password = '';
  else if (password) update.password = password;
  return update;
}
