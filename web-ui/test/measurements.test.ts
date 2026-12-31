// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang, t } from '../src/lib/i18n.svelte';
import { mqttMissing, placeRows, quantities, type MeasurementsDocument, type Quantity } from '../src/lib/mqtt';
import { neededInputs } from '../src/lib/shedding';
import { apiError, infoFixture, installFakeApi, json, networkError, stateFixture, type FakeApi, type Json } from './fake';

const path = '/api/v1/installer/measurements';
const mqttPath = '/api/v1/installer/mqtt';
const advance = vi.advanceTimersByTimeAsync;
const noReadings = Object.fromEntries(quantities.map(quantity => [quantity, null]));
const topics = { ...Object.fromEntries(quantities.map(quantity => [`${quantity}_topic`, ''])), grid_overrun_delay_s: 15 };
const doc = (over: Record<string, Json> = {}, readings: Record<string, Json> = {}): Json =>
  ({ ...topics, grid_power_topic: 'meter/power', use_retained: false, http_inputs: [], mqtt_state: 'connected', ...over,
    readings: { ...noReadings, ...readings } });
const mqttDoc = (over: Record<string, Json> = {}): Json => ({
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false, accept_commands: false, password_set: false,
  status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
  ...over,
});
const off = { enabled: false, power_limit_w: null, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 };
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

const sunOff = { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 90 };

type Setup = {
  reads?: ReturnType<typeof json>[]; mqtt?: Json; shed?: Json; sun?: Json; phases?: 1 | 3; state?: Json; hash?: string;
};
async function start({ reads = [json(200, doc())], mqtt = mqttDoc(), shed = off, sun = sunOff, phases = 3, state = stateFixture('charging'), hash = '#measurements' }: Setup = {}) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, state))
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, ...reads)
    .on('GET', mqttPath, json(200, mqtt))
    .on('GET', '/api/v1/installer/shedding', json(200, shed))
    .on('GET', '/api/v1/installer/solar', json(200, sun));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
  fake.ws.last.sendInfo({ ...infoFixture(), phases });
  await advance(0);
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  for (let i = 0; i < 4; i++) await advance(0);
}

async function go(hash: string) {
  history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  for (let i = 0; i < 4; i++) await advance(0);
}
const send = async (state: Json) => { fake.ws.last.sendState(state); await advance(0); };
const input = (quantity: Quantity) => document.getElementById(`measurement-${quantity}-topic`) as HTMLInputElement | null;
const row = (quantity: Quantity) => document.getElementById(`measurement-${quantity}`)?.closest<HTMLElement>('.row') ?? null;
const rowText = (quantity: Quantity) => row(quantity)!.textContent!.replace(/\s+/g, ' ');
const folded = (quantity: Quantity) => !!row(quantity)!.closest('details');
const choose = (quantity: Quantity, source: 'off' | 'mqtt' | 'http') =>
  fireEvent.change(document.getElementById(`measurement-${quantity}-source`)!, { target: { value: source } });
const page = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
const saveButton = () => screen.getByRole('button', { name: t('system.save') });
async function save() {
  await fireEvent.submit(saveButton().closest('form')!);
  for (let i = 0; i < 3; i++) await advance(0);
}
/** Type a topic, choosing MQTT first on a row that has none. */
async function type(quantity: Quantity, value: string) {
  if (!input(quantity)) await choose(quantity, 'mqtt');
  await fireEvent.input(input(quantity)!, { target: { value } });
}
const sent = (at = 0) => JSON.parse(fake.http.sent('PUT', path)[at]!.body!);
const links = () => screen.queryAllByRole('link').map(link => link.getAttribute('href'))
  .filter(href => href === '#mqtt' || href === '#measurements');

const shedding = (over: Record<string, Json>) => ({ ...off, enabled: true, ...over });
const sheddingState = (inputs: Record<string, Json> = {}) => {
  const state = stateFixture('sheddingActive');
  state.shedding.inputs = inputs;
  return state;
};
const unreadable = () => {
  const state = stateFixture('charging');
  state.warnings = ['mqtt_config_unreadable'];
  return state;
};

describe('which measurements load shedding needs', () => {
  it.each([
    [true, true, false, 1, ['grid_power']],
    [true, false, true, 1, ['grid_current_l1']],
    [true, false, true, 3, ['grid_current_l1', 'grid_current_l2', 'grid_current_l3']],
    [true, true, true, 3, ['grid_power', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3']],
    [true, true, true, undefined, ['grid_power']],
    [true, false, false, 3, []],
    [false, true, true, 3, []],
  ] as const)('enabled %s, power %s, current %s, %s phases', (enabled, power, current, phases, expected) => {
    expect(neededInputs(enabled, power, current, phases)).toEqual(expected);
  });

  // INV5, for each measurement.
  it.each(quantities.flatMap(quantity => [[quantity, false], [quantity, true]] as const))(
    'never folds a stored %s topic (single phase %s), nor any row once lost', (quantity, single) => {
      const stored = { ...topics, [`${quantity}_topic`]: 'a/b', use_retained: false, http_inputs: [] } as never;
      expect(placeRows(stored, [], single, false).shown).toContain(quantity);
      expect(placeRows(stored, [], single, true).folded).toEqual([]);
    });
});

describe.each(['en', 'fr'] as const)('Measurements page (%s)', lang => {
  beforeEach(() => setLang(lang));
  const is = (en: string, fr: string) => lang === 'en' ? en : fr;

  it('scenario_open_measurements', async () => {
    await start();
    expect(screen.getByRole('heading', { level: 1, name: is('Measurements', 'Mesures') })).toBeTruthy();
    expect(screen.getByRole('textbox', { name: is('Grid power MQTT topic', 'Puissance réseau Topic MQTT') })).toBe(input('grid_power'));
    expect(input('grid_power')!.value).toBe('meter/power');
  });

  it('scenario_topic_saved: one PUT with every topic and use_retained, and Nova reconnects', async () => {
    fake.http.on('PUT', path, json(200, doc({ grid_power_topic: 'm/p' })));
    await start();
    await type('grid_power', 'm/p');
    await save();
    expect(fake.http.sent('PUT', path)).toHaveLength(1);
    expect(sent()).toEqual({ ...topics, grid_power_topic: 'm/p', use_retained: false, http_inputs: [] });
    expect(screen.getByText(t('mqtt.saved'))).toBeTruthy();
    expect(t('mqtt.saved')).toContain(is('reconnects', 'reconnecte'));
  });

  it('scenario_topic_saved_with_mqtt_off', async () => {
    fake.http.on('PUT', path, json(200, doc({ mqtt_state: 'disabled' })));
    await start({ reads: [json(200, doc({ mqtt_state: 'disabled' }))] });
    await save();
    expect(screen.getByText(is('Saved and applied.', 'Enregistré et appliqué.'))).toBeTruthy();
    expect(screen.queryByText(t('mqtt.saved'))).toBeNull();
  });

  it('scenario_retained_option_saved', async () => {
    fake.http.on('PUT', path, json(200, doc({ use_retained: true })));
    await start();
    await fireEvent.click(screen.getByLabelText(t('mqtt.use_retained')));
    await save();
    expect(sent().use_retained).toBe(true);
  });

  it('scenario_retained_option_kept', async () => {
    fake.http.on('PUT', path, json(200, doc({ use_retained: true })));
    await start({ reads: [json(200, doc({ use_retained: true }))] });
    await type('grid_voltage', 'm/v');
    await save();
    expect(sent().use_retained).toBe(true);
  });

  it('scenario_topic_refused: the folded row is opened and marked, the others keep their input', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'grid_current_l1_topic' }));
    await start();
    await type('grid_current_l1', 'm/#');
    await type('grid_power', 'typed');
    expect(folded('grid_current_l1')).toBe(true);
    await save();
    expect(input('grid_current_l1')!.closest('details')!.open).toBe(true);
    expect(input('grid_current_l1')!.getAttribute('aria-invalid')).toBe('true');
    expect(rowText('grid_current_l1')).toContain(t('mqtt.invalid_topic'));
    expect(input('grid_power')!.value).toBe('typed');
    expect(input('grid_current_l1')!.value).toBe('m/#');
  });

  it('scenario_refresh_while_typing: the typed topic is kept and no row moves', async () => {
    await start({ reads: [json(200, doc()), json(200, doc({ grid_current_l1_topic: 'other/client' }))] });
    await type('grid_power', 'typ');
    const rows = () => [...document.querySelectorAll('.row h3')].map(row => row.id);
    const before = rows();
    await send(stateFixture('charging'));
    await advance(5000);
    await advance(0);
    expect(fake.http.sent('GET', path)).toHaveLength(2);
    expect(input('grid_power')!.value).toBe('typ');
    // A form with an edit keeps its own values, but the topic another client stored is never hidden.
    expect(folded('grid_current_l1')).toBe(false);
    expect(before.filter(id => rows().includes(id))).toEqual(before);
  });

  it('refreshes values, never more often than every 5 s', async () => {
    await start({ reads: [json(200, doc()), json(200, doc({}, { grid_power: { value_milli: 5000000, age_ms: 0 } }))] });
    await send(stateFixture('charging'));
    await advance(4000);
    expect(fake.http.sent('GET', path)).toHaveLength(1);
    await send(stateFixture('charging'));
    await advance(1500);
    expect(rowText('grid_power')).toMatch(/5[\s,]000 W/);
  });

  it('scenario_load_shedding_off', async () => {
    await start();
    expect([folded('grid_power'), folded('grid_voltage')]).toEqual([false, false]);
    for (const quantity of ['grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'] as const) {
      expect(folded(quantity)).toBe(true);
    }
    const summary = document.querySelector('summary')!.textContent!;
    expect(summary).toContain(t('mqtt.grid_current_l1'));
    expect(summary).toContain(is('Power limit received', 'Limite de puissance reçue'));
    expect(page()).not.toContain(t('measurements.used'));
  });

  it('scenario_current_limit_on_three_phases', async () => {
    await start({ reads: [json(200, doc({ grid_power_topic: '' }))], shed: shedding({ current_limit_ma: 25000 }) });
    for (const quantity of ['grid_current_l1', 'grid_current_l2', 'grid_current_l3'] as const) {
      expect(folded(quantity)).toBe(false);
      expect(rowText(quantity)).toContain(is('Used by Load shedding', 'Utilisée par le délestage'));
    }
    expect(rowText('grid_power')).not.toContain(t('measurements.used'));
  });

  it('scenario_stored_topic_of_an_unused_measurement', async () => {
    await start({ reads: [json(200, doc({ grid_power_limit_topic: 'm/lim' }))] });
    expect(folded('grid_power_limit')).toBe(false);
    expect(input('grid_power_limit')!.value).toBe('m/lim');
  });

  it('scenario_single_phase_unit', async () => {
    await start({ phases: 1 });
    expect(rowText('grid_current_l1')).toContain(is('Current of the phase the charger is on', 'Courant de la phase où est branchée la borne'));
    expect([row('grid_current_l2'), row('grid_current_l3')]).toEqual([null, null]);
  });

  it('shows a stored L2 topic on a single-phase unit so that it can be cleared', async () => {
    await start({ phases: 1, reads: [json(200, doc({ grid_current_l2_topic: 'm/l2' }))] });
    expect(folded('grid_current_l2')).toBe(false);
    expect(row('grid_current_l3')).toBeNull();
  });

  it('scenario_grid_power_needed', async () => {
    await start({ shed: shedding({ power_limit_w: 9000 }) });
    expect(rowText('grid_power')).toContain(t('measurements.used'));
  });

  it('scenario_required_and_optional_topics', async () => {
    await start();
    expect(rowText('grid_power')).toContain(is('In W or VA (not kW), car included. Positive = taken from the grid.', 'En W ou VA (pas en kW), voiture comprise. Positif = pris au réseau.'));
    for (const quantity of ['grid_current_l1', 'grid_current_l2', 'grid_current_l3'] as const) {
      expect(rowText(quantity)).toContain(is('In A, car included.', 'En A, voiture comprise.'));
    }
    expect(rowText('grid_voltage')).toContain(is('Optional, in V.', 'Facultatif, en V.'));
  });

  it('scenario_power_limit_row', async () => {
    await start();
    expect(rowText('grid_power_limit')).toContain(is('Power limit received', 'Limite de puissance reçue'));
    expect(rowText('grid_power_limit')).toContain(is('Optional. Enter a topic, not a number. Value in W or VA, as a retained message.',
      'Facultatif. Indiquez un topic, pas un nombre. Valeur en W ou VA, en message retenu.'));
  });

  it('scenario_voltage_not_set', async () => {
    await start();
    expect(rowText('grid_voltage')).toContain(t('shedding.input.missing'));
    expect(rowText('grid_voltage')).toContain(is('Optional, in V.', 'Facultatif, en V.'));
  });

  it('scenario_voltage_used_by_the_power_limit', async () => {
    await start({ shed: shedding({ power_limit_w: 9000 }) });
    expect(rowText('grid_voltage')).toContain(is('What the charger receives, for example 230 or 240, not 120 or 400.',
      'Celle que reçoit la borne, par exemple 230 ou 240, pas 120 ni 400.'));
  });

  it('scenario_limit_forgotten_by_a_save', async () => {
    const stored = { grid_power_limit_topic: 'm/lim' };
    fake.http.on('PUT', path, json(200, doc(stored)));
    await start({ reads: [json(200, doc(stored, { grid_power_limit: { value_milli: 4000000, age_ms: 1000 } }))] });
    await save();
    expect(rowText('grid_power_limit')).toContain(is('Nothing arrived yet.', 'Rien reçu pour le moment.'));
  });

  it('scenario_retained_limit_with_the_option_off', async () => {
    const stored = doc({ grid_power_limit_topic: 'm/lim' }, { grid_power_limit: { value_milli: 4000000, age_ms: 100, retained: true } });
    fake.http.on('PUT', path, json(200, stored));
    await start({ reads: [json(200, stored)] });
    await save();
    expect(rowText('grid_power_limit')).toMatch(/4\s?,?000 W/);
    expect(rowText('grid_power_limit')).toContain(t('mqtt.retained_marker'));
  });

  it('scenario_reading_with_an_error', async () => {
    await start({ reads: [json(200, doc({}, { grid_power: { error: 'not_a_number', age_ms: 65000 } }))] });
    expect(rowText('grid_power')).toContain(is('The topic receives a value that is not a number · 1:05 ago',
      'Le topic reçoit une valeur qui n’est pas un nombre · il y a 1:05'));
  });

  it('scenario_only_retained_messages', async () => {
    await start();
    expect(rowText('grid_power')).toContain(is('Nothing arrived yet. The MQTT page counts ignored messages.',
      'Rien reçu pour le moment. La page MQTT compte les messages ignorés.'));
  });

  it('scenario_retained_reading', async () => {
    await start({ reads: [json(200, doc({}, { grid_power: { value_milli: 1000000, age_ms: 2000, retained: true } }))] });
    expect(rowText('grid_power')).toContain(is('retained, measurement age unknown', 'retenue, âge de la mesure inconnu'));
  });

  it('scenario_meter_stopped', async () => {
    await start({
      reads: [json(200, doc({}, { grid_power: { value_milli: 1000000, age_ms: 300000 } }))],
      state: sheddingState({ grid_power: { status: 'stale', value_milli: 1000000, age_ms: 300000 } }),
    });
    expect(rowText('grid_power')).toContain('5:00');
    expect(rowText('grid_power')).toContain(is('Too old', 'Trop ancienne'));
    expect(rowText('grid_voltage')).not.toContain(t('shedding.input.stale'));
  });

  it('scenario_impossible_value: a meter that sends mA', async () => {
    await start({
      reads: [json(200, doc({ grid_current_l1_topic: 'm/i' }, { grid_current_l1: { value_milli: 12000000, age_ms: 1000 } }))],
      state: sheddingState({ grid_current_l1: { status: 'error', value_milli: null, age_ms: null } }),
    });
    expect(rowText('grid_current_l1')).toMatch(/12[\s,]000 A/);
    expect(rowText('grid_current_l1')).toContain(is('Refused by Load shedding', 'Refusée par le délestage'));
    expect(rowText('grid_power')).not.toContain(t('measurements.refused'));
  });

  it('scenario_broker_not_connected', async () => {
    await start({ reads: [json(200, doc({ mqtt_state: 'backoff' }))] });
    expect(page()).toContain(is('Not connected to the broker: no new value arrives over MQTT.', 'Pas de connexion au broker : aucune nouvelle valeur n’arrive par MQTT.'));
    expect(links()).toEqual(['#mqtt']);
  });

  const power = async (milli: number) => {
    await start({ reads: [json(200, doc({}, { grid_power: { value_milli: milli, age_ms: 4000 } }))] });
    // The value line only: the hint below has its own words.
    return input('grid_power')!.closest('.row')!.querySelector('.with-help + div')!.textContent!.replace(/\s+/g, ' ').trim();
  };

  it('scenario_import', async () => {
    expect(await power(1240000)).toMatch(new RegExp(is('^The house takes 1,240 W from the grid ·', '^La maison consomme 1 240 W du réseau ·').replace(/ /g, '\\s')));
  });

  it('scenario_export', async () => {
    const text = await power(-800000);
    expect(text).toMatch(new RegExp(is('^The house sends 800 W to the grid ·', '^La maison renvoie 800 W vers le réseau ·').replace(/ /g, '\\s')));
    expect(text).not.toContain('-');
  });

  it('scenario_zero', async () => {
    expect(await power(0)).toMatch(/^0 W ·/);
  });

  it('scenario_meter_that_sends_kw', async () => {
    expect(await power(1240)).toContain(is('The house takes 1.2 W from the grid', 'La maison consomme 1,2 W du réseau'));
    expect(rowText('grid_power')).toContain(is('(not kW)', '(pas en kW)'));
  });

  const warning = () => is(
    'Load shedding is on. After saving, charging pauses or drops to 6 A until two new meter values arrive (can take over a minute), or while one is missing.',
    'Le délestage est actif. Après l’enregistrement, la charge se met en pause ou passe à 6 A jusqu’à deux nouvelles mesures (parfois plus d’une minute), ou tant qu’il en manque une.');

  it.each(['#measurements', '#mqtt'])('scenario_save_with_shedding_on and removing a needed topic (%s)', async hash => {
    await start({ hash, state: stateFixture('sheddingActive'), shed: shedding({ power_limit_w: 9000 }) });
    expect(saveButton().getAttribute('aria-describedby')).toBe(screen.getByText(warning()).id);
    if (hash === '#measurements') await type('grid_power', '');
    else await fireEvent.click(screen.getByLabelText(t('mqtt.enabled')));
    expect(screen.getByText(warning())).toBeTruthy();
    expect(fake.http.sent('PUT', path)).toHaveLength(0);
  });

  it('scenario_topic_typed_while_mqtt_is_off', async () => {
    await start({ reads: [json(200, doc({ mqtt_state: 'disabled' }))] });
    expect(links()).toEqual(['#mqtt']);
    await type('grid_voltage', 'm/v');
    expect(page()).toContain(is('Save first, then turn MQTT on.', 'Enregistrez d’abord, puis activez MQTT.'));
    expect(links()).toEqual([]);
    await type('grid_voltage', '');
    expect(links()).toEqual(['#mqtt']);
  });

  const lost = () => ({
    connection: is('The MQTT settings were lost. Enter them again and save.', 'Les réglages MQTT ont été perdus. Saisissez-les à nouveau et enregistrez.'),
    measurements: is('The measurement sources were lost. Choose them again, “Power limit received” too, and save.',
      'Les sources des mesures ont été perdues. Choisissez-les à nouveau, « Limite de puissance reçue » comprise, puis enregistrez.'),
    connectionToo: is('The MQTT settings were lost too.', 'Les réglages MQTT ont été perdus aussi.'),
    measurementsToo: is('The measurement sources were lost too.', 'Les sources des mesures ont été perdues aussi.'),
  });
  const empty = () => json(200, doc({ grid_power_topic: '', mqtt_state: 'disabled' }));

  it('scenario_connection_saved_after_a_damaged_record', async () => {
    fake.http.on('PUT', mqttPath, json(200, mqttDoc()));
    await start({ hash: '#mqtt', state: unreadable(), reads: [empty()] });
    expect(page()).toContain(lost().connection);
    await save();
    expect(page()).not.toContain(lost().connection);
    expect(page()).toContain(lost().measurementsToo);
    expect(links()).toContain('#measurements');
    // A state sent before the save took effect still carries the warning: the notice stays gone.
    await send(unreadable());
    expect(page()).not.toContain(lost().connection);
  });

  it('scenario_measurements_saved_after_a_damaged_record', async () => {
    fake.http.on('PUT', path, json(200, doc()));
    await start({ state: unreadable(), reads: [empty()] });
    expect(page()).toContain(lost().measurements);
    expect(document.querySelector('details')).toBeNull();
    await type('grid_power', 'meter/power');
    await save();
    expect(page()).not.toContain(lost().measurements);
    expect(page()).toContain(lost().connectionToo);
    expect(links()).toContain('#mqtt');
    await send(unreadable());
    expect(page()).not.toContain(lost().measurements);
  });

  it('scenario_only_grid_power_typed_again', async () => {
    fake.http.on('PUT', mqttPath, json(200, mqttDoc()));
    await start({ hash: '#mqtt', state: unreadable(), reads: [empty()] });
    await save();
    await send(stateFixture('charging'));
    await go('#measurements');
    expect(folded('grid_power_limit')).toBe(false);
    expect(page()).toContain(lost().measurements);
    expect(page()).not.toContain(lost().connectionToo);
  });

  it('scenario_answer_of_the_save_lost', async () => {
    fake.http.on('PUT', mqttPath, networkError());
    await start({ hash: '#mqtt', state: unreadable(), reads: [empty()] });
    await save();
    await send(stateFixture('charging'));
    expect(page()).toContain(lost().connection);
    await go('#measurements');
    expect(page()).toContain(lost().measurements);
  });

  it.each(['#measurements', '#mqtt'])('scenario_ordinary_save (%s)', async hash => {
    fake.http.on('PUT', path, json(200, doc())).on('PUT', mqttPath, json(200, mqttDoc()));
    await start({ hash });
    await save();
    for (const text of Object.values(lost())) expect(page()).not.toContain(text);
  });

  it('scenario_no_topic_stored', async () => {
    await start({ hash: '#mqtt', reads: [empty()] });
    expect(page()).toContain(is('No measurement is set up: enter the grid power or current, and “Power limit received” if your home automation sends one.',
      'Aucune mesure n’est configurée : indiquez la puissance ou le courant réseau, et « Limite de puissance reçue » si votre domotique en envoie une.'));
    expect(links()).toEqual(['#measurements']);
  });

  it.each([['scenario_one_topic_stored', json(200, doc())], ['says nothing when the topics cannot be read', apiError(503, 'busy')]])(
    '%s', async (_, read) => {
      await start({ hash: '#mqtt', reads: [read] });
      expect(screen.getByLabelText(t('mqtt.enabled'))).toBeTruthy();
      expect(page()).not.toContain(t('mqtt.no_measurement'));
    });

  it('scenario_values_elsewhere', async () => {
    await start({ hash: '#mqtt' });
    expect(links()).toEqual(['#measurements']);
    expect(page()).not.toContain(t('mqtt.grid_power'));
    expect(document.querySelectorAll('[id^=measurement-]')).toHaveLength(0);
    await fireEvent.input(screen.getByLabelText(t('mqtt.client_id')), { target: { value: 'x' } });
    expect(links()).toEqual([]);
    expect(page()).toContain(is('Save first, then open Measurements.', 'Enregistrez d’abord, puis ouvrez Mesures.'));
  });

  it('says that Nova reconnects only with MQTT on, on the MQTT page', async () => {
    fake.http.on('PUT', mqttPath, json(200, mqttDoc({ enabled: false })));
    await start({ hash: '#mqtt' });
    await save();
    expect(screen.queryByText(t('mqtt.saved'))).toBeNull();
    expect(screen.getByText(t('shedding.saved'))).toBeTruthy();
  });

  it('scenario_base_topic_refused', async () => {
    fake.http.on('PUT', mqttPath, apiError(422, 'invalid_field', { field: 'base_topic' }));
    await start({ hash: '#mqtt' });
    await save();
    const field = screen.getByLabelText(t('mqtt.base_topic'));
    expect(field.getAttribute('aria-invalid')).toBe('true');
    expect(document.getElementById('mqtt-base_topic-error')!.textContent).toContain(
      is('Measurement topics must not be under it.', 'Les topics de mesure ne doivent pas être dessous.'));
  });

  it('retries a failed read', async () => {
    await start({ reads: [apiError(503, 'busy'), json(200, doc())] });
    await fireEvent.click(screen.getByRole('button', { name: t('setup.try_again') }));
    for (let i = 0; i < 3; i++) await advance(0);
    expect(input('grid_power')).toBeTruthy();
  });
});

describe.each(['en', 'fr'] as const)('the limit exceeded signal (%s)', lang => {
  const is = (a: string, b: string) => lang === 'en' ? a : b;
  const delay = () => screen.queryByRole('slider', { name: is('Delay before 6 A', 'Délai avant 6 A') });
  beforeEach(() => setLang(lang));

  it('is folded without a source, and offers no delay', async () => {
    await start();
    expect(folded('grid_overrun')).toBe(true);
    expect(row('grid_overrun')!.querySelector('h3')!.textContent).toBe(is('Limit exceeded signal', 'Signal de dépassement'));
    expect(rowText('grid_overrun')).toContain(is('Optional. ON or OFF. It can only lower the current.',
      'Facultatif. ON ou OFF. Ne peut que baisser le courant.'));
    expect(delay()).toBeNull();
  });

  it('offers the delay at 15 s with a source, and one save stores both', async () => {
    fake.http.on('PUT', path, json(200, doc()));
    await start();
    await choose('grid_overrun', 'mqtt');
    expect(delay()!.getAttribute('aria-valuetext')).toBe('15 s');
    expect(rowText('grid_overrun')).toContain(is('Then a pause, without recent meter values.', 'Puis une pause, sans valeur récente du compteur.'));
    expect([delay()!.getAttribute('max'), (delay() as HTMLInputElement).value]).toEqual(['50', '5']);
    await type('grid_overrun', 'm/over');
    await fireEvent.input(delay()!, { target: { value: '0' } });
    await save();
    expect(sent()).toEqual({ ...topics, grid_power_topic: 'meter/power', grid_overrun_topic: 'm/over', grid_overrun_delay_s: 10,
      use_retained: false, http_inputs: [] });
  });

  it('names the field and the values of HTTP', async () => {
    await start();
    await choose('grid_overrun', 'http');
    expect(row('grid_overrun')!.querySelector('code')!.textContent).toContain('/api/v1/inputs/measurements');
    expect(rowText('grid_overrun')).toContain(is('Field grid_overrun, in true/false/null.', 'Champ grid_overrun, en true/false/null.'));
    expect(rowText('grid_overrun')).toContain(is('Optional. It can only lower the current.', 'Facultatif. Ne peut que baisser le courant.'));
    expect(rowText('grid_overrun')).not.toContain('ON');
    expect(delay()).toBeTruthy();
  });

  it.each([
    [{ value_milli: 1000, age_ms: 840000 }, 'Yes · 14:00 ago', 'Oui · il y a 14:00'],
    [{ value_milli: 0, age_ms: 5000 }, 'No · 0:05 ago', 'Non · il y a 0:05'],
    [{ error: 'not_a_number', age_ms: 5000 }, 'Cannot be read · 0:05 ago', 'Illisible · il y a 0:05'],
    [{ error: 'unavailable', age_ms: 5000 }, 'The sender reported no value · 0:05 ago', 'L’émetteur n’a envoyé aucune valeur · il y a 0:05'],
  ])('says the latest value %o', async (reading, en, fr) => {
    await start({ reads: [json(200, doc({ grid_overrun_topic: 'm/over' }, { grid_overrun: reading }))] });
    expect(folded('grid_overrun')).toBe(false);
    expect(row('grid_overrun')!.querySelector('.with-help + div')!.textContent!.trim()).toBe(is(en, fr));
  });
});

describe('a signal alone', () => {
  const note = () => screen.queryByText(t('mqtt.no_measurement'), { exact: false });

  it.each([[{ grid_overrun_topic: 'm/over' }], [{ http_inputs: ['grid_overrun'] }]])(
    'is no measurement source for the MQTT page: %o', async over => {
      await start({ hash: '#mqtt', reads: [json(200, doc({ grid_power_topic: '', ...over }))] });
      expect(note()).toBeTruthy();
    });

  it('over HTTP does not stand for the meter values that wait for MQTT', () => {
    const held = (over: Record<string, Json>) => doc({ mqtt_state: 'disabled', grid_power_topic: '', ...over }) as unknown as MeasurementsDocument;
    expect(mqttMissing(held({ http_inputs: ['grid_overrun'] }), ['grid_power'])).toBe(true);
    expect(mqttMissing(held({ http_inputs: ['grid_power'] }), ['grid_power'])).toBe(false);
  });
});

describe('the MQTT form', () => {
  it('has no measurement field', async () => {
    await start({ hash: '#mqtt' });
    expect(document.querySelector('[id*=topic]:not(#mqtt-base_topic):not([id^=mqtt-base_topic])')).toBeNull();
    expect(screen.queryByLabelText(t('mqtt.use_retained'))).toBeNull();
  });
});

describe.each(['en', 'fr'] as const)('entry points (%s)', lang => {
  it('has a Settings entry, and a warning text that names both pages', async () => {
    setLang(lang);
    await start();
    await go('#settings');
    expect(screen.getByRole('link', { name: t('nav.measurements') }).getAttribute('href')).toBe('#measurements');
    const detail = t('warning_detail.mqtt_config_unreadable');
    expect(detail).toContain(t('nav.measurements'));
    expect(detail).toContain('MQTT');
    expect(detail).toContain(t('mqtt.grid_power_limit'));
  });
});

describe('what the first review found unproven', () => {
  const six = { ...Object.fromEntries(quantities.map(quantity => [`${quantity}_topic`, `topic/of/${quantity}`])), grid_overrun_delay_s: 15 };

  it('shows and saves each of nine distinct topics under its own measurement', async () => {
    fake.http.on('PUT', path, json(200, doc(six)));
    await start({ reads: [json(200, doc(six))] });
    for (const quantity of quantities) {
      expect(input(quantity)!.value, quantity).toBe(`topic/of/${quantity}`);
      expect(input(quantity)!.closest('.row')!.querySelector('h3')!.textContent).toBe(t('mqtt.' + quantity));
    }
    await save();
    expect(sent()).toEqual({ ...six, use_retained: false, http_inputs: [] });
    // What is typed in a row is stored for that measurement.
    for (const quantity of quantities) await type(quantity, `typed/${quantity}`);
    await save();
    expect(sent(1)).toEqual({ ...Object.fromEntries(quantities.map(quantity => [`${quantity}_topic`, `typed/${quantity}`])), grid_overrun_delay_s: 15,
      use_retained: false, http_inputs: [] });
  });

  it('shows each of nine distinct readings under its own measurement', async () => {
    const shown = { grid_power: '1,001 W', grid_voltage: '232 V', grid_current_l1: '3 A', grid_current_l2: '4 A', grid_current_l3: '5 A', grid_power_limit: '6,006 W',
      battery_power: '7,007 W', solar_power: '8,008 W', grid_overrun: 'Yes' };
    const milli = { grid_power: 1001000, grid_voltage: 232000, grid_current_l1: 3000, grid_current_l2: 4000, grid_current_l3: 5000, grid_power_limit: 6006000,
      battery_power: 7007000, solar_power: 8008000, grid_overrun: 1000 };
    await start({ reads: [json(200, doc(six, Object.fromEntries(quantities.map(quantity => [quantity, { value_milli: milli[quantity], age_ms: 1000 }]))))] });
    for (const quantity of quantities) {
      const line = input(quantity)!.closest('.row')!.querySelector('.with-help + div')!.textContent!;
      expect(line.match(/[\d,]+ [AVW]|Yes/)![0], quantity).toBe(shown[quantity]);
    }
  });

  it.each(['#measurements', '#mqtt'])('warns before a save while the fallback of load shedding applies (%s)', async hash => {
    const state = stateFixture('sheddingActive');
    state.shedding.state = 'fallback';
    await start({ hash, state });
    expect(saveButton().getAttribute('aria-describedby')).toBe(screen.getByText(t('mqtt.shedding_save_warning')).id);
  });

  it('marks neither a live value as too old nor as retained', async () => {
    await start({
      reads: [json(200, doc({}, { grid_power: { value_milli: 1000000, age_ms: 2000, retained: false } }))],
      state: sheddingState({ grid_power: { status: 'live', value_milli: 1000000, age_ms: 2000 } }),
    });
    expect(rowText('grid_power')).not.toContain(t('shedding.input.stale'));
    expect(rowText('grid_power')).not.toContain(t('mqtt.retained_marker'));
  });

  it.each([['#mqtt', 'client_id', '#measurements', 'lost.measurements_too'], ['#measurements', 'grid_power', '#mqtt', 'lost.connection_too']])(
    'replaces the link of the "lost too" notice by "save first" (%s)', async (hash, edited, other, key) => {
      fake.http.on('PUT', path, json(200, doc())).on('PUT', mqttPath, json(200, mqttDoc()));
      await start({ hash, state: unreadable() });
      await save();
      const notice = () => screen.getByText(t(key), { exact: false });
      expect(notice().querySelector('a')!.getAttribute('href')).toBe(other);
      await fireEvent.input(document.getElementById(hash === '#mqtt' ? `mqtt-${edited}` : `measurement-${edited}-topic`)!, { target: { value: 'x' } });
      expect(notice().querySelector('a')).toBeNull();
      expect(notice().textContent).toContain(t('link.save_first', { page: t('nav.' + other.slice(1)) }));
    });

  it('shows no row before the shedding settings answered', async () => {
    fake.http.on('GET', '/api/v1/installer/shedding', json(200, shedding({ current_limit_ma: 25000 }), 3000));
    await start({ shed: shedding({ current_limit_ma: 25000 }) });
    expect(input('grid_power')).toBeNull();
    await advance(3000);
    await advance(0);
    expect(folded('grid_current_l1')).toBe(false);
  });

  it('keeps every row unfolded after a failed read of the shedding settings, also once it succeeds', async () => {
    const failing = 'shedding';
    fake.http.on('GET', `/api/v1/installer/${failing}`, apiError(503, 'busy'), json(200, off));
    await start();
    expect(document.querySelector('details')).toBeNull();
    const state = stateFixture('charging');
    state.installer[`${failing}_rev`] = 7;
    await send(state);
    for (let i = 0; i < 3; i++) await advance(0);
    expect(fake.http.sent('GET', `/api/v1/installer/${failing}`)).toHaveLength(2);
    expect(document.querySelector('details')).toBeNull();
  });

  it.each([[422, 'invalid_field', { field: 'use_retained' }, 'system.save_failed'], [503, 'storage_error', {}, 'system.storage']])(
    'says a refusal that no row carries (%s)', async (status, code, extra, key) => {
      fake.http.on('PUT', path, apiError(status as number, code as string, extra as Json));
      await start();
      await save();
      expect(screen.getByText(t(key as string))).toBeTruthy();
    });

  it.each(['#measurements', '#mqtt'])('gives no warning with load shedding off (%s)', async hash => {
    const state = stateFixture('sheddingActive');
    state.shedding = { state: 'off', fallback: null, reason: null, power_limit_w: null, inputs: {} };
    await start({ hash, state });
    expect(page()).not.toContain(t('mqtt.shedding_save_warning'));
    expect(saveButton().getAttribute('aria-describedby')).toBeNull();
  });

  it.each(['#measurements', '#mqtt'])('says that a refresh failed, until one succeeds (%s)', async hash => {
    const target = hash === '#mqtt' ? mqttPath : path;
    const good = hash === '#mqtt' ? mqttDoc() : doc();
    fake.http.on('GET', target, json(200, good), apiError(503, 'busy'), json(200, good));
    await start({ hash });
    const failure = () => screen.queryByText(t('system.read_failed'));
    expect(failure()).toBeNull();
    for (const shown of [true, false]) {
      await send(stateFixture('charging'));
      await advance(5000);
      await advance(0);
      expect(!!failure()).toBe(shown);
    }
  });
});
