/** The settings as a file (change m5-config-backup-restore): made from the settings resources, and put back through them. */
import type { ApiClient } from './api';
import type { State } from './connection.svelte';

type Section = Record<string, unknown>;
type Settings = Record<string, Section>;
/** What the charger holds now. `lost`: it could not read some of its settings, and shows defaults instead. */
export type Unit = { circuit: Section; settings: Settings; lost: boolean };
export type Change = { name: string; fields: [field: string, from: string, to: string][]; body: Section };

/** Each section of the file, called as its resource, with the name of its page. */
export const sections: Record<string, string> = {
  shedding: 'nav.shedding', measurements: 'nav.measurements', vehicle: 'nav.vehicle', solar: 'nav.solar', schedule: 'nav.schedule',
  wake: 'nav.vehicle', led: 'nav.display', 'display-text': 'nav.display', 'permanent-limit': 'limit.title',
};
const pathOf = (name: string) => '/api/v1/' + (name === 'schedule' ? '' : 'installer/') + name;

/** Fails as a whole when one read fails. */
export async function readUnit(api: ApiClient): Promise<Unit> {
  const get = (name: string) => api.installer<Section>('GET', pathOf(name));
  const { limits, warnings } = await api.get<State>('/api/v1/state');
  const { max_current_ma, phases, phases_defaulted } = await get('limits');
  const settings: Settings = {};
  for (const name in sections) {
    if (name === 'permanent-limit') settings[name] = { limit_ma: limits.permanent_ma };
    else {
      // The live values of the sources are not settings.
      const { mqtt_state: _, readings: __, refused: ___, ...stored } = await get(name);
      settings[name] = stored;
    }
  }
  return {
    circuit: { max_current_ma, phases, ...await get('voltage') }, settings,
    lost: !max_current_ma || !!phases_defaulted || warnings.some(warning => /config_unreadable|settings_lost/.test(warning)),
  };
}

export const toFile = ({ circuit, settings }: Unit) => JSON.stringify({ nova_settings: 1, circuit, ...settings }, null, 2);

const isObject = (value: unknown): value is Section => !!value && typeof value === 'object' && !Array.isArray(value);
/** Whether `known` has every member of `value`. */
const fits = (value: Section, known: Section) => Object.keys(value).every(key => Object.hasOwn(known, key));
const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b);

/**
 * What the file would change, in the order to send it, or the message that refuses the file. What the file lacks keeps the
 * value of the charger. The values are for Nova to check.
 */
export function compare(text: string, { circuit, settings }: Unit): Change[] | string {
  let file: unknown;
  try {
    file = JSON.parse(text);
  } catch {
    return 'backup.invalid';
  }
  if (!isObject(file)) return 'backup.invalid';
  const { nova_settings, circuit: from, ...rest } = file;
  if (nova_settings !== 1 || !isObject(from) || !fits(rest, settings)
    || !Object.entries(rest).every(([name, section]) => isObject(section) && fits(section, settings[name]))) return 'backup.invalid';
  if (Object.keys(circuit).some(key => circuit[key] !== from[key])) return 'backup.circuit';

  const wanted: Settings = {};
  for (const name in settings) wanted[name] = { ...settings[name], ...rest[name] as Section };
  // A file that knows the overrun signal holds its delay. An older one says nothing of its source: over HTTP it stays.
  const meter = wanted.measurements as { http_inputs: string[] };
  if (!(rest.measurements as Section | undefined)?.grid_overrun_delay_s
    && (settings.measurements.http_inputs as string[]).includes('grid_overrun')) {
    meter.http_inputs = [...new Set([...meter.http_inputs, 'grid_overrun'])];
  }
  // Solar stores the delay that it shares with load shedding. The one in use stays until load shedding is turned off, last.
  wanted.solar.refresh_delay_s = (wanted.shedding.enabled ? wanted : settings).shedding.refresh_delay_s;
  const changes = Object.keys(sections).map(name => ({
    name, body: wanted[name],
    fields: Object.keys(wanted[name]).filter(field => !same(wanted[name][field], settings[name][field]))
      .map((field): Change['fields'][number] => [field, JSON.stringify(settings[name][field]), JSON.stringify(wanted[name][field])]),
  })).filter(({ fields }) => fields.length);
  // A restore that stops half-way must leave load shedding on: it is turned on first, and off last.
  if (!wanted.shedding.enabled && changes[0]?.name === 'shedding') changes.push(changes.shift()!);
  return changes;
}

export function write(api: ApiClient, { name, body }: Change): Promise<unknown> {
  return name === 'permanent-limit' ? api.command('/api/v1/commands/' + name, body) : api.installer('PUT', pathOf(name), body);
}
