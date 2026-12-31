// @vitest-environment jsdom
// Readings sent over HTTP (change m3-http-inputs): the source of each value, and the token of the senders.
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import limitHelp from '../../docs/help/en/grid_power_limit.md?raw';
import limitHelpFr from '../../docs/help/fr/grid_power_limit.md?raw';
import App from '../src/App.svelte';
import { setLang, t } from '../src/lib/i18n.svelte';
import { quantities } from '../src/lib/mqtt';
import { vehicleInputs } from '../src/lib/vehicle';
import { apiError, infoFixture, installFakeApi, json, networkError, stateFixture, type FakeApi, type Json } from './fake';

const meters = '/api/v1/installer/measurements';
const car = '/api/v1/installer/vehicle';
const tokenPath = '/api/v1/installer/input-token';
const advance = vi.advanceTimersByTimeAsync;
const secret = 'a1'.repeat(32);
const session = '0123456789abcdef0123456789abcdef';
const nulls = (names: readonly string[]) => Object.fromEntries(names.map(name => [name, null]));
const blank = (names: readonly string[]) => Object.fromEntries(names.map(name => [`${name}_topic`, '']));
const meterDoc = (over: Record<string, Json> = {}, readings: Record<string, Json> = {}): Json =>
  ({ ...blank(quantities), use_retained: false, http_inputs: [], mqtt_state: 'disabled', ...over,
    readings: { ...nulls(quantities), ...readings } });
const carDoc = (over: Record<string, Json> = {}, readings: Record<string, Json> = {}): Json =>
  ({ ...blank(vehicleInputs), range_unit: 'km', http_inputs: [], mqtt_state: 'connected', refused: [], ...over,
    readings: { ...nulls(vehicleInputs), ...readings } });
const off = { enabled: false, power_limit_w: null, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 };
const sunOff = { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 90 };
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false,
  accept_commands: false, password_set: false,
  status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
};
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

async function settle() {
  for (let i = 0; i < 6; i++) await advance(0);
}

type Setup = { hash: string; meter?: Json; vehicle?: Json; shed?: Json; sun?: Json; state?: Json; phases?: 1 | 3; open?: string[]; unlock?: boolean };
async function start({ hash, meter = meterDoc(), vehicle = carDoc(), shed = off, sun = sunOff, state = stateFixture('charging'),
  phases = 3, open = ['schedule'], unlock = true }: Setup) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, state))
    .on('POST', '/api/v1/auth/login', json(200, { token: session }))
    .on('POST', '/api/v1/auth/logout', json(200, {}))
    .byDefault('GET', meters, json(200, meter))
    .byDefault('GET', car, json(200, vehicle))
    .byDefault('GET', '/api/v1/installer/wake', json(200, { wake_vehicle: false, short_charge: false, manual_start: false }))
    .byDefault('GET', '/api/v1/installer/mqtt', json(200, mqtt))
    .byDefault('GET', '/api/v1/installer/shedding', json(200, shed))
    .byDefault('GET', '/api/v1/installer/solar', json(200, sun));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
  fake.ws.last.sendInfo({ ...infoFixture(), phases, open_pages: open });
  await settle();
  if (unlock) await enter();
}
async function enter() {
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await settle();
}
async function go(hash: string) {
  history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await settle();
}

const page = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
const row = (name: string, kind = 'measurement') => document.getElementById(`${kind}-${name}`)!.closest<HTMLElement>('.row')!;
const rowText = (name: string, kind?: string) => row(name, kind).textContent!.replace(/\s+/g, ' ');
const source = (name: string, kind = 'measurement') => document.getElementById(`${kind}-${name}-source`) as HTMLSelectElement;
const topic = (name: string, kind = 'measurement') => document.getElementById(`${kind}-${name}-topic`) as HTMLInputElement | null;
const choose = async (name: string, value: 'off' | 'mqtt' | 'http', kind?: string) => {
  await fireEvent.change(source(name, kind), { target: { value } });
};
const type = (name: string, value: string, kind?: string) => fireEvent.input(topic(name, kind)!, { target: { value } });
async function save() {
  await fireEvent.submit(screen.getByRole('button', { name: t('system.save') }).closest('form')!);
  await settle();
}
const sent = (path: string, at = 0) => JSON.parse(fake.http.sent('PUT', path)[at]!.body!);
const links = () => screen.queryAllByRole('link').map(link => link.getAttribute('href'))
  .filter(href => ['#mqtt', '#measurements', '#access'].includes(href!));
const shedding = (over: Record<string, Json>) => ({ ...off, enabled: true, ...over });

describe.each(['en', 'fr'] as const)('readings over HTTP in Measurements (%s)', lang => {
  beforeEach(() => setLang(lang));
  const is = (en: string, fr: string) => lang === 'en' ? en : fr;

  it('scenario_an_http_meter_without_mqtt: a lost value with its age, no broker and no topic asked', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ http_inputs: ['grid_power'] },
      { grid_power: { error: 'unavailable', age_ms: 65000, retained: false } }) });
    expect(rowText('grid_power')).toContain(is('The sender reported no value · 1:05 ago', 'L’émetteur n’a envoyé aucune valeur · il y a 1:05'));
    expect(rowText('grid_power')).toContain(`POST ${location.origin}/api/v1/inputs/measurements`);
    expect(source('grid_power').value).toBe('http');
    expect(topic('grid_power')).toBeNull();
    expect(page()).not.toContain('MQTT is off');
    expect(page()).not.toContain('MQTT est désactivé');
    expect(links()).toEqual(['#access']);
    expect(page()).toContain(is('The sender needs a token from Access. It sends null for a lost value.',
      'L’émetteur a besoin d’un jeton (Accès). Il envoie null pour une valeur perdue.'));
  });

  it('says that a silent sender sent nothing, which is not a broker that is away', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ http_inputs: ['grid_power'], grid_voltage_topic: 'm/v', mqtt_state: 'backoff' }) });
    expect(rowText('grid_power')).toContain(is('Nothing received from the sender yet.', 'Rien reçu de l’émetteur pour le moment.'));
    expect(rowText('grid_power')).not.toContain('MQTT page');
    expect(rowText('grid_voltage')).toContain(is('Nothing arrived yet.', 'Rien reçu pour le moment.'));
    expect(page()).toContain(is('no new value arrives over MQTT', 'aucune nouvelle valeur n’arrive par MQTT'));
  });

  it('names the field and the unit of each measurement', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ http_inputs: [...quantities] }) });
    const expected = { grid_power: 'grid_power_w, in W', grid_voltage: 'grid_voltage_v, in V', grid_current_l1: 'grid_current_l1_a, in A',
      grid_current_l2: 'grid_current_l2_a, in A', grid_current_l3: 'grid_current_l3_a, in A', grid_power_limit: 'grid_power_limit_w, in W',
      battery_power: 'battery_power_w, in W', solar_power: 'solar_power_w, in W', grid_overrun: 'grid_overrun, in true/false/null' };
    for (const quantity of quantities) {
      expect(rowText(quantity), quantity).toContain(is(`Field ${expected[quantity]}.`, `Champ ${expected[quantity].replace(', in ', ', en ')}.`));
    }
  });

  it('scenario_limit_over_http: no retained message, sent once per change', async () => {
    await start({ hash: '#measurements' });
    await choose('grid_power_limit', 'http');
    expect(rowText('grid_power_limit')).toContain(is('Optional, in W or VA, sent once per change.',
      'Facultatif, en W ou VA, envoyée à chaque changement.'));
    expect(rowText('grid_power_limit')).not.toMatch(/retain|retenu/);
    expect(page()).toContain(is('MQTT only.', 'MQTT seulement.'));
    expect((lang === 'en' ? limitHelp : limitHelpFr).replaceAll('*', '')).toContain(is(
      'Until a value arrives, also after a restart or a save of MQTT or Measurements, the power limit of Load shedding applies.',
      'la limite de puissance du Délestage s’applique.'));
  });
});

describe('choosing a source', () => {
  it('keeps what was put aside, and MQTT without a topic, through a refused save', async () => {
    const stored = meterDoc({ grid_voltage_topic: 'm/v', mqtt_state: 'connected' });
    fake.http.on('PUT', meters, json(200, stored), apiError(422, 'invalid_field', { field: 'grid_current_l1_topic' }));
    await start({ hash: '#measurements', meter: stored });
    await save();
    await choose('grid_voltage', 'http');
    await choose('grid_power', 'mqtt');
    await save();
    expect(source('grid_power').value).toBe('mqtt');
    await choose('grid_voltage', 'mqtt');
    expect(topic('grid_voltage')!.value).toBe('m/v');
  });

  it('keeps an HTTP choice through a refresh and a refused save', async () => {
    fake.http.on('PUT', meters, apiError(422, 'invalid_field', { field: 'grid_power_topic' }));
    await start({ hash: '#measurements' });
    await choose('grid_power', 'http');
    const reads = fake.http.sent('GET', meters).length;
    await advance(6000);
    expect(fake.http.sent('GET', meters).length).toBeGreaterThan(reads);
    expect(source('grid_power').value).toBe('http');
    await save();
    expect(sent(meters).http_inputs).toEqual(['grid_power']);
    expect(source('grid_power').value).toBe('http');
  });

  it('does not speak of the MQTT page on a row switched to HTTP', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ grid_power_topic: 'meter/power', mqtt_state: 'connected' }) });
    expect(rowText('grid_power')).toContain('The MQTT page counts ignored messages.');
    await choose('grid_power', 'http');
    expect(rowText('grid_power')).not.toContain('MQTT page');
  });

  it('scenario_from_mqtt_to_http: the topic is removed from the store and from the page', async () => {
    fake.http.on('PUT', meters, json(200, meterDoc({ http_inputs: ['grid_power'] })));
    await start({ hash: '#measurements', meter: meterDoc({ grid_power_topic: 'meter/power', mqtt_state: 'connected' }) });
    await choose('grid_power', 'http');
    expect(topic('grid_power')).toBeNull();
    await save();
    expect(sent(meters)).toMatchObject({ grid_power_topic: '', http_inputs: ['grid_power'] });
    expect(topic('grid_power')).toBeNull();
    expect(screen.getByText('Saved. Values arrive with the next report.')).toBeTruthy();
    expect(page()).not.toContain('reconnects');
    // Back to MQTT: the removed topic does not come back.
    await choose('grid_power', 'mqtt');
    expect(topic('grid_power')!.value).toBe('');
  });

  it('keeps an unsaved topic through another choice, and the other rows', async () => {
    await start({ hash: '#measurements' });
    await choose('grid_voltage', 'mqtt');
    await type('grid_voltage', 'm/v');
    await choose('grid_power', 'mqtt');
    await type('grid_power', 'm/p');
    await choose('grid_power', 'http');
    await choose('grid_power', 'off');
    await choose('grid_power', 'mqtt');
    expect(topic('grid_power')!.value).toBe('m/p');
    expect(topic('grid_voltage')!.value).toBe('m/v');
    expect(page()).toContain('Save first, then turn MQTT on.');
  });

  it('keeps the field while its topic is emptied by hand', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ grid_power_topic: 'meter/power' }) });
    await type('grid_power', '');
    expect(source('grid_power').value).toBe('mqtt');
    expect(topic('grid_power')).toBeTruthy();
  });

  it('a choice taken back leaves the form as stored, whatever the order of the stored list', async () => {
    await start({ hash: '#measurements', meter: meterDoc({ http_inputs: ['grid_current_l1', 'grid_voltage'] }) });
    expect(links()).toContain('#access');
    await choose('grid_voltage', 'off');
    expect(links()).not.toContain('#access');
    await choose('grid_voltage', 'http');
    expect(links()).toContain('#access');
  });

  it('scenario_mqtt_chosen_without_a_topic: stored without a source and shown as disabled', async () => {
    fake.http.on('PUT', meters, json(200, meterDoc()));
    await start({ hash: '#measurements' });
    await choose('grid_power', 'mqtt');
    await save();
    expect(sent(meters)).toMatchObject({ grid_power_topic: '', http_inputs: [] });
    expect(source('grid_power').value).toBe('off');
    expect(topic('grid_power')).toBeNull();
  });

  it('keeps an HTTP row of L2 on a single-phase unit so that it can be cleared', async () => {
    await start({ hash: '#measurements', phases: 1, meter: meterDoc({ http_inputs: ['grid_current_l2'] }) });
    expect(source('grid_current_l2').value).toBe('http');
    expect(row('grid_current_l2').closest('details')).toBeNull();
    expect(document.getElementById('measurement-grid_current_l3')).toBeNull();
  });

  it('counts an HTTP source as set up in Load shedding, and says when MQTT is off only for a topic', async () => {
    await start({ hash: '#shedding', shed: shedding({ power_limit_w: 9000 }), meter: meterDoc({ http_inputs: ['grid_power'] }) });
    expect(page()).not.toContain('needs the grid power');
    expect(page()).not.toContain('MQTT is off');
  });

  it.each([
    ['grid_power_topic', { grid_power_topic: 'm/p', http_inputs: ['grid_voltage'] }, true],
    ['no needed topic', { grid_voltage_topic: 'm/v', http_inputs: ['grid_power'] }, false],
  ])('says in Load shedding that MQTT is off with %s', async (_, meter, said) => {
    await start({ hash: '#shedding', shed: shedding({ power_limit_w: 9000 }), meter: meterDoc(meter) });
    expect(page().includes('MQTT is off')).toBe(said);
  });

  it('counts an HTTP source as set up in Solar', async () => {
    await start({ hash: '#solar', sun: { ...sunOff, enabled: true }, meter: meterDoc({ http_inputs: ['grid_power'] }) });
    expect(page()).not.toContain('MQTT is off');
    expect(page()).not.toContain('Grid power is needed');
    expect(page()).not.toContain(t('solar.needs', { name: t('mqtt.grid_power') }));
  });

  it('does not say on the MQTT page that nothing is set up when a value comes over HTTP', async () => {
    await start({ hash: '#mqtt', meter: meterDoc({ http_inputs: ['grid_power'] }) });
    expect(page()).not.toContain(t('mqtt.no_measurement'));
  });
});

describe('the Vehicle section over HTTP', () => {
  it('scenario_range_changes: miles give range_mi, and the request lists range with an empty topic', async () => {
    fake.http.on('PUT', car, json(200, carDoc({ range_unit: 'mi', http_inputs: ['range'] })));
    await start({ hash: '#vehicle' });
    expect(document.getElementById('vehicle-unit')).toBeNull();
    await choose('range', 'http', 'vehicle');
    expect(rowText('range', 'vehicle')).toContain('Field range_km, in km.');
    await fireEvent.change(document.getElementById('vehicle-unit')!, { target: { value: 'mi' } });
    expect(rowText('range', 'vehicle')).toContain('Field range_mi, in mi.');
    expect(rowText('range', 'vehicle')).toContain(`POST ${location.origin}/api/v1/inputs/vehicle`);
    await save();
    expect(sent(car)).toEqual({ ...blank(vehicleInputs), range_unit: 'mi', http_inputs: ['range'] });
    expect(screen.getByText('Saved. Values arrive with the next report.')).toBeTruthy();
  });

  it('names the other fields, and shows readings and nothing received in French', async () => {
    setLang('fr');
    await start({ hash: '#vehicle', vehicle: carDoc({ http_inputs: ['soc', 'charge_time_left', 'charge_limit'], mqtt_state: 'disabled' },
      { soc: { error: 'unavailable', age_ms: 2000, retained: false } }) });
    expect(rowText('soc', 'vehicle')).toContain('L’émetteur n’a envoyé aucune valeur · il y a 0:02');
    expect(rowText('soc', 'vehicle')).toContain('Champ soc_pct, en %.');
    expect(rowText('charge_time_left', 'vehicle')).toContain('Champ charge_time_left_s, en s.');
    expect(rowText('charge_time_left', 'vehicle')).toContain('Rien reçu de l’émetteur');
    expect(rowText('charge_limit', 'vehicle')).toContain('Champ charge_limit_pct, en %.');
    expect(page()).not.toContain('MQTT est désactivé');
  });

  it.each([
    ['a measurement by topic', { grid_power_topic: 'm/p', mqtt_state: 'connected' }, 'connected', true],
    ['measurements over HTTP only', { http_inputs: ['grid_power'] }, 'connected', false],
    ['MQTT off', { grid_power_topic: 'm/p' }, 'disabled', false],
  ])('warns before a save while load shedding is on: %s', async (_, meter, mqtt_state, warns) => {
    await start({ hash: '#vehicle', state: stateFixture('sheddingActive'), meter: meterDoc(meter), vehicle: carDoc({ mqtt_state }) });
    expect(!!document.getElementById('vehicle-warning')).toBe(warns);
  });

  it('warns without reading the measurements on a page open without session', async () => {
    await start({ hash: '#vehicle', state: stateFixture('sheddingActive'), open: ['schedule', 'vehicle'], unlock: false });
    expect(document.getElementById('vehicle-warning')).toBeTruthy();
    expect(fake.http.sent('GET', meters)).toEqual([]);
  });
});

describe('the token on Access', () => {
  const status = (configured: boolean) => json(200, { configured });
  const tokenCard = () => screen.getByRole('heading', { name: t('token.title') }).closest('section')!;
  const card = () => tokenCard().textContent!.replace(/\s+/g, ' ');
  const button = (key: string) => screen.queryByRole<HTMLButtonElement>('button', { name: t(key) });
  const click = async (key: string) => { await fireEvent.click(button(key)!); await settle(); };
  async function confirm(password = 'nova123') {
    const field = document.getElementById('token-pin') as HTMLInputElement;
    field.value = password;
    await fireEvent.submit(field.form!);
    await settle();
  }
  const posted = (at = 0) => fake.http.sent('POST', tokenPath)[at]!;
  const access = async (...reads: ReturnType<typeof json>[]) => {
    fake.http.on('GET', tokenPath, ...reads);
    await start({ hash: '#access' });
  };

  /** Nothing that outlives the page holds the token. */
  function nowhere() {
    const stored = [localStorage, sessionStorage].flatMap(storage => Object.values({ ...storage }));
    expect([...stored, location.href, JSON.stringify(history.state), ...fake.http.requests.map(request => request.path)]
      .join(' ')).not.toContain(secret);
    expect(document.cookie).not.toContain(secret);
  }

  it.each(['en', 'fr'] as const)('issues a token shown once, copied, then dismissed (%s)', async lang => {
    setLang(lang);
    const copied = vi.fn(async () => {});
    Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: copied } });
    vi.stubGlobal('isSecureContext', true);
    fake.http.on('POST', tokenPath, json(200, { token: secret }));
    await access(status(false));
    expect(card()).toContain(t('token.off'));
    await click('token.create');
    expect(card()).toContain(t('token.plain'));
    expect(card()).toContain(t('token.trust'));
    expect(card()).not.toContain(t('token.replace_warning'));
    expect(fake.http.sent('POST', tokenPath)).toHaveLength(0);
    await confirm();
    expect(JSON.parse(posted().body!)).toEqual({ action: 'issue', current_pin: 'nova123' });
    expect(posted().headers.authorization).toBe('Bearer ' + session);
    expect(card()).toContain(secret);
    expect(card()).toContain(t('token.once'));
    expect(card()).toContain(t('token.on'));
    await click('setup.copy');
    expect(copied).toHaveBeenCalledWith(secret);
    nowhere();
    await click('token.done');
    expect(card()).not.toContain(secret);
    expect(card()).toContain(t('token.on'));
    vi.unstubAllGlobals();
  });

  it('scenario_replacement: warns of the interruption, and leaving the page forgets the new token', async () => {
    fake.http.on('POST', tokenPath, json(200, { token: secret }));
    await access(status(true));
    await click('token.replace');
    for (const key of ['token.plain', 'token.trust', 'token.replace_warning']) expect(card()).toContain(t(key));
    await confirm();
    expect(card()).toContain(secret);
    await go('#settings');
    expect(document.body.textContent).not.toContain(secret);
    await go('#access');
    expect(card()).toContain(t('token.on'));
    expect(card()).not.toContain(secret);
    expect(button('token.replace')).toBeTruthy();
    nowhere();
  });

  it('forgets the token when the tab is locked', async () => {
    fake.http.on('POST', tokenPath, json(200, { token: secret }));
    await access(status(false), status(true));
    await click('token.create');
    await confirm();
    await fireEvent.click(screen.getByRole('button', { name: t('auth.lock') }));
    await settle();
    expect(document.body.textContent).not.toContain(secret);
    await enter();
    expect(card()).toContain(t('token.on'));
    expect(card()).not.toContain(secret);
    nowhere();
  });

  it('moves to the password, then to the new token, announced by its label', async () => {
    fake.http.on('POST', tokenPath, json(200, { token: secret }));
    await access(status(true));
    await click('token.replace');
    expect(document.activeElement!.id).toBe('token-pin');
    await confirm();
    const shown = document.activeElement!;
    expect(shown.getAttribute('role')).toBe('group');
    const named = document.getElementById(shown.getAttribute('aria-labelledby')!)!.textContent;
    expect(named).toContain(t('token.once'));
    expect(named).toContain(secret);
  });

  it('says that a token that cannot be stored was not saved', async () => {
    fake.http.on('POST', tokenPath, apiError(503, 'storage_error'));
    await access(status(false), status(false));
    await click('token.create');
    await confirm();
    expect(card()).toContain(t('system.storage'));
    expect(card()).not.toContain(t('token.revoke_failed'));
    expect(card()).toContain(t('token.off'));
    expect(card()).not.toContain(secret);
  });

  it.each(['lock', 'a 401'])('shows no token when the answer comes after %s', async how => {
    fake.http.on('POST', tokenPath, how === 'lock' ? json(200, { token: secret }, 3000) : apiError(401, 'unauthorized', {}));
    await access(status(false), status(true));
    await click('token.create');
    await confirm();
    if (how === 'lock') {
      await fireEvent.click(screen.getByRole('button', { name: t('auth.lock') }));
      await advance(4000);
    }
    await settle();
    expect(document.body.textContent).not.toContain(secret);
    await enter();
    expect(card()).not.toContain(secret);
    expect(document.getElementById('token-pin')).toBeNull();
    nowhere();
  });

  it.each([['en', 'Reports stop. Old values expire; the voltage and power limit may remain.'],
    ['fr', 'Les envois cessent. Les valeurs expirent ; tension et limite peuvent rester.']] as const)(
    'warns in words of what stays after a revocation (%s)', async (lang, warning) => {
      setLang(lang);
      await access(status(true));
      await click('token.revoke');
      expect(card()).toContain(warning);
    });

  it('scenario_revocation_warning', async () => {
    fake.http.on('POST', tokenPath, json(200, { configured: false }));
    await access(status(true));
    await click('token.revoke');
    expect(card()).not.toContain(t('token.plain'));
    await confirm();
    expect(JSON.parse(posted().body!)).toEqual({ action: 'revoke', current_pin: 'nova123' });
    expect(card()).toContain(t('token.off'));
    expect(button('token.revoke')).toBeNull();
  });

  it('cancels without a request, and keeps the choice after a wrong password', async () => {
    fake.http.on('POST', tokenPath, apiError(401, 'wrong_pin'));
    await access(status(true));
    await click('token.revoke');
    await click('installer.cancel');
    expect(fake.http.sent('POST', tokenPath)).toHaveLength(0);
    await click('token.revoke');
    await confirm('wrong12');
    expect(card()).toContain(t('auth.wrong'));
    expect((document.getElementById('token-pin') as HTMLInputElement).value).toBe('');
    expect(screen.getByRole('button', { name: t('token.revoke') })).toBeTruthy();
    expect(fake.http.sent('GET', tokenPath)).toHaveLength(1);
  });

  it('counts the lockout down', async () => {
    fake.http.on('POST', tokenPath, apiError(429, 'locked_out', { retry_after_s: 30 }));
    await access(status(false));
    await click('token.create');
    await confirm();
    expect(screen.getByRole('timer').textContent).toContain('0:30');
    expect((document.getElementById('token-pin') as HTMLInputElement).disabled).toBe(true);
  });

  it('says that a revocation that cannot be stored comes back with a restart', async () => {
    fake.http.on('POST', tokenPath, apiError(503, 'storage_error'));
    await access(status(true));
    await click('token.revoke');
    await confirm();
    expect(card()).toContain('Not saved: the token is refused until the restart. Revoke it again.');
    expect(card()).toContain(t('token.on'));
  });

  it('scenario_lost_issue_response: reads the status again and offers a replacement', async () => {
    fake.http.on('POST', tokenPath, networkError());
    await access(status(false), status(true));
    await click('token.create');
    await confirm();
    expect(card()).toContain(t('token.on'));
    expect(card()).toContain(t('system.save_unknown'));
    expect(button('token.replace')).toBeTruthy();
    expect(fake.http.sent('POST', tokenPath)).toHaveLength(1);
  });

  it('offers to read the status again after a failed read', async () => {
    await access(apiError(503, 'busy'), status(true));
    expect(card()).toContain(t('system.read_failed'));
    expect(button('token.create')).toBeNull();
    await click('setup.try_again');
    expect(card()).toContain(t('token.on'));
  });

  it('never asks for the status from pages open without a session', async () => {
    await start({ hash: '#access', unlock: false, open: ['schedule', 'measurements', 'vehicle'] });
    for (const hash of ['#measurements', '#vehicle', '#settings', '#access']) await go(hash);
    expect(fake.http.sent('GET', tokenPath)).toHaveLength(0);
  });
});
