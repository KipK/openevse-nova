/** The installer MQTT and measurements documents of the Nova v1 API. */
export const quantities = [
  'grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit',
  'battery_power', 'solar_power', 'grid_overrun',
] as const;
export type Quantity = typeof quantities[number];
/** Unit message key per quantity (watts positive = import, amperes, volts line to neutral). */
export const unitKey: Record<Quantity, string> = {
  grid_power: 'unit.watts', grid_voltage: 'unit.voltage', grid_current_l1: 'unit.amps', grid_current_l2: 'unit.amps',
  grid_current_l3: 'unit.amps', grid_power_limit: 'unit.watts',
  battery_power: 'unit.watts', solar_power: 'unit.watts', grid_overrun: '',
};

export type Reading = { value_milli?: number; error?: 'too_long' | 'not_a_number' | 'out_of_range' | 'unavailable'; age_ms: number; retained?: boolean };
export type MqttState = 'disabled' | 'waiting_network' | 'connecting' | 'connected' | 'backoff' | 'yielded';
export type MqttStatus = {
  state: MqttState;
  last_error: 'dns' | 'tcp' | 'timeout' | 'refused_auth' | 'refused' | 'protocol' | 'no_memory'
    | 'tls_certificate' | 'tls_handshake' | 'clock_not_set' | null;
  last_error_age_ms: number | null;
  connected_for_ms: number | null;
  commands_refused: boolean;
  dropped: { retained: number; unknown_topic: number; oversized: number };
};

export type MqttSettings = {
  enabled: boolean;
  host: string;
  port: number;
  /** Encrypted connection. */
  tls: boolean;
  protocol: '5' | '3.1.1';
  client_id: string;
  user: string;
  base_topic: string;
  home_assistant: boolean;
  accept_commands: boolean;
};
/** `certificate_set`: a broker certificate is stored. It has its own route, and Nova refuses it in a document. */
export type MqttDocument = MqttSettings & { password_set: boolean; certificate_set: boolean; status: MqttStatus };

export type MeasurementSettings = Record<`${Quantity}_topic`, string> & { use_retained: boolean; http_inputs: Quantity[]; grid_overrun_delay_s: number };
export type MeasurementsDocument = MeasurementSettings & { mqtt_state: MqttState; readings: Record<Quantity, Reading | null> };

/** A number input binds a number, or null when it is emptied; an empty port is sent as 0 and refused by the device. */
export type MqttForm = Omit<MqttSettings, 'port'> & {
  port: number | null; password: string; clear_password: boolean;
  /** The switches that are sent only when changed here, as they were when the form was filled. */
  was: Pick<MqttSettings, 'tls' | 'home_assistant' | 'accept_commands'>;
};

export function toForm({ password_set: _, certificate_set: __, status: ___, ...settings }: MqttDocument): MqttForm {
  return { ...settings, password: '', clear_password: false, was: { tls: settings.tls, home_assistant: settings.home_assistant, accept_commands: settings.accept_commands } };
}

/**
 * The whole document; `password` only when the installer typed one or chose to clear it. Without a user the password goes too.
 * `tls`, `home_assistant` and `accept_commands` only when changed here: a page left open must not undo them.
 */
export function toUpdate({ password, clear_password, port, tls, home_assistant, accept_commands, was, ...settings }: MqttForm): Record<string, unknown> {
  const update: Record<string, unknown> = { ...settings, port: Number.isInteger(port) ? port : 0 };
  if (tls !== was.tls) update.tls = tls;
  if (home_assistant !== was.home_assistant) update.home_assistant = home_assistant;
  if (accept_commands !== was.accept_commands) update.accept_commands = accept_commands;
  if (!settings.user || (!password && clear_password)) update.password = '';
  else if (password) update.password = password;
  return update;
}

/**
 * The DER of a PEM or DER certificate file, or the message that refuses it before anything is sent. Nova checks the rest.
 */
export function readCertificate(bytes: Uint8Array): Uint8Array | 'mqtt.certificate_key' | 'mqtt.certificate_one' {
  const text = new TextDecoder().decode(bytes);
  // DER: a private key starts with a number, its version, or encrypted with a sequence that names the cipher (an object
  // identifier). A certificate starts with a sequence that holds its own version or serial number.
  const content = (at: number) => at + 2 + (bytes[at + 1]! & 0x80 ? bytes[at + 1]! & 0x7f : 0);
  const first = content(0);
  const key = bytes[first] === 0x02 || (bytes[first] === 0x30 && bytes[content(first)] === 0x06);
  if (text.includes('PRIVATE KEY') || (bytes[0] === 0x30 && key)) return 'mqtt.certificate_key';
  // Only what starts as DER goes out: a key in a text of another encoding must not.
  if (!text.includes('-----BEGIN')) return bytes[0] === 0x30 ? bytes : 'mqtt.certificate_one';
  const blocks = [...text.matchAll(/-----BEGIN (?:X509 )?CERTIFICATE-----([^-]*)-----END/g)];
  try {
    if (blocks.length === 1) return Uint8Array.from(atob(blocks[0]![1]!), character => character.charCodeAt(0));
  } catch {
    // Not base64: no certificate.
  }
  return 'mqtt.certificate_one';
}

/** The PUT document. It always carries `use_retained`: an absent one would mean false. */
export function toTopics({ mqtt_state: _, readings: __, http_inputs, ...topics }: MeasurementsDocument): MeasurementSettings {
  // In the order of this page: a choice taken back then leaves the form as it was.
  return { ...topics, http_inputs: quantities.filter(quantity => http_inputs.includes(quantity)) };
}

export const hasSource = (stored: MeasurementSettings, quantity: Quantity) =>
  !!stored[`${quantity}_topic`] || stored.http_inputs.includes(quantity);
/** The overrun signal measures nothing: alone, it is not a measurement source. */
const measures = (quantity: Quantity) => quantity !== 'grid_overrun';
export const hasNoSource = (stored: MeasurementsDocument) =>
  !quantities.some(quantity => measures(quantity) && hasSource(stored, quantity));

/** Whether one of these values is set to come from a topic. */
export const hasTopic = <N extends string>(settings: Record<`${N}_topic`, string>, names: readonly N[]) =>
  names.some(name => !!settings[`${name}_topic`]);

/** MQTT is off and a limit or a solar setting waits for it, or nothing comes over HTTP either. */
export const mqttMissing = (meter: MeasurementsDocument, used: readonly Quantity[]) =>
  meter.mqtt_state === 'disabled' && (!meter.http_inputs.some(measures) || hasTopic(meter, used));

/** What a save of sources says. With HTTP alone there is no broker to speak of. */
export const savedKey = <N extends string>(stored: Record<`${N}_topic`, string> & { http_inputs: N[]; mqtt_state: MqttState },
  names: readonly N[]) =>
  stored.http_inputs.length && !hasTopic(stored, names) ? 'source.saved'
    : stored.mqtt_state === 'disabled' ? 'shedding.saved' : 'mqtt.saved';

/**
 * The rows of the Measurements page, placed from the stored documents only. A stored topic is never folded or hidden.
 * L2 and L3 do not exist on a single-phase unit unless stored, so that they can be cleared.
 */
export function placeRows(topics: MeasurementSettings, needed: readonly Quantity[], singlePhase: boolean, unfoldAll: boolean) {
  const existing = quantities.filter(quantity => !singlePhase || hasSource(topics, quantity)
    || (quantity !== 'grid_current_l2' && quantity !== 'grid_current_l3'));
  const shown = existing.filter(quantity => unfoldAll || quantity === 'grid_power' || quantity === 'grid_voltage'
    || needed.includes(quantity) || hasSource(topics, quantity));
  return { shown, folded: existing.filter(quantity => !shown.includes(quantity)) };
}
