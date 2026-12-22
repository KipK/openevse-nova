import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { locales, setLang } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

const login = '/api/v1/auth/login';
const path = '/api/v1/installer/mqtt';
const advance = vi.advanceTimersByTimeAsync;
const noReadings = { grid_power: null, grid_current_l1: null, grid_current_l2: null, grid_current_l3: null, grid_voltage: null };
const settings = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova-garage', user: 'nova', base_topic: 'nova/garage',
  grid_power_topic: 'meter/power', grid_current_l1_topic: 'meter/l1', grid_current_l2_topic: '', grid_current_l3_topic: '',
  grid_voltage_topic: 'meter/volts', use_retained: false,
};
const status = {
  state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800,
  dropped: { retained: 0, unknown_topic: 0, oversized: 0 }, readings: noReadings,
};
const document_ = (extra: Record<string, Json> = {}, over: Record<string, Json> = {}): Json =>
  ({ ...settings, password_set: true, status: { ...status, ...extra }, ...over });
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  history.replaceState(null, '', '#mqtt');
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

const field = (label: string | RegExp) => screen.getByLabelText<HTMLInputElement>(label);
const body = (index = 0) => JSON.parse(fake.http.sent('PUT', path)[index]!.body!);

async function start(...reads: ReturnType<typeof json>[]) {
  const snapshot = stateFixture('charging');
  fake.http.on('GET', '/api/v1/state', json(200, snapshot))
    .on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, ...(reads.length ? reads : [json(200, document_())]))
    // Read for the phase count: the L1 label of a single-phase unit.
    .on('GET', '/api/v1/installer/limits', json(200, { max_current_ma: 32000, phases: 3, phases_defaulted: false, saved: true, apply_pending: false }));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  fake.ws.last.sendInfo(infoFixture());
  await advance(0);
  expect(fake.http.sent('GET', path)).toHaveLength(0);
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await advance(0);
}

it('scenario_open_mqtt', async () => {
  await start();
  expect(screen.getByRole('heading', { name: 'MQTT' })).toBeTruthy();
  expect(screen.queryByText('Planned for a later version.')).toBeNull();
  expect(field('Broker host (IP address or DNS name, not .local)').value).toBe('broker.lan');
  expect(field('Broker port').value).toBe('1883');
  expect(field('Protocol').value).toBe('5');
  expect(field('Client id').value).toBe('nova-garage');
  expect(field('User').value).toBe('nova');
  expect(field('Grid power topic (W)').value).toBe('meter/power');
  expect(field('Grid voltage at the charger (V)').value).toBe('meter/volts');
  expect(screen.getByText(/see the meter recipe in the Nova user guide/)).toBeTruthy();
  expect(screen.getByText(/^Connected/)).toBeTruthy();
  const protocol = [...field('Protocol').querySelectorAll('option')].map(option => option.value);
  expect(protocol).toEqual(['5', '3.1.1']);
});

it('scenario_required_and_optional_topics', async () => {
  await start();
  for (const [label, text] of [
    ['Grid power topic (W)', 'Positive = import from the grid, negative = export. Required if a power limit is set in Load shedding.'],
    ['Grid current L1 topic (A)', 'Required if a current limit is set in Load shedding. Otherwise, leave this empty.'],
    ['Grid current L2 topic (A)', 'Three-phase charger only. Required if a current limit is set in Load shedding. Otherwise, leave this empty.'],
    ['Grid current L3 topic (A)', 'Three-phase charger only. Required if a current limit is set in Load shedding. Otherwise, leave this empty.'],
    ['Grid voltage at the charger (V)', 'Optional. Without it, Nova uses the voltage set in Settings, Installer.'],
  ] as const) {
    expect(document.getElementById(field(label).getAttribute('aria-describedby')!)!.textContent, label).toBe(text);
  }
});

it('asks for the installer password without a session', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(0);
  expect(screen.getByLabelText('Installer password')).toBeTruthy();
  expect(screen.queryByLabelText('Broker port')).toBeNull();
});

it('scenario_password_left_untouched', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { host: 'other.lan' })));
  await start();
  expect(field('Password').value).toBe('');
  expect(screen.getByText('A password is stored. Leave this field empty to keep it.')).toBeTruthy();
  await fireEvent.input(field(/Broker host/), { target: { value: 'other.lan' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  const sent = body();
  expect(sent).not.toHaveProperty('password');
  expect(sent).toEqual({ ...settings, host: 'other.lan' });
  expect(screen.getByText('Saved and applied. Nova reconnects now.')).toBeTruthy();
});

it('sends a typed password, then clears it on request and when the user is cleared', async () => {
  fake.http.on('PUT', path, json(200, document_()));
  await start();
  await fireEvent.input(field('Password'), { target: { value: 'hunter2-broker' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body(0).password).toBe('hunter2-broker');
  expect(field('Password').value).toBe('');

  await fireEvent.click(screen.getByLabelText('Remove the stored password'));
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body(1).password).toBe('');

  await fireEvent.input(field('User'), { target: { value: '' } });
  expect(field('Password').disabled).toBe(true);
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body(2)).toMatchObject({ user: '', password: '' });
});

it('scenario_refused_by_validation', async () => {
  fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'grid_current_l1_topic' }));
  await start();
  await fireEvent.input(field(/Broker host/), { target: { value: 'edited.lan' } });
  await fireEvent.input(field('Grid current L1 topic (A)'), { target: { value: 'meter/#' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  const l1 = field('Grid current L1 topic (A)');
  expect(l1.getAttribute('aria-invalid')).toBe('true');
  expect(document.getElementById(l1.getAttribute('aria-describedby')!.split(' ').at(-1)!)!.textContent).toMatch(/no \+ or #/);
  expect(field('Grid power topic (W)').getAttribute('aria-invalid')).toBe('false');
  expect(field(/Broker host/).value).toBe('edited.lan');
  expect(l1.value).toBe('meter/#');
  expect(field('Password').form!.querySelector<HTMLButtonElement>('button[type=submit]')!.disabled).toBe(false);
});

it('marks a refused .local host', async () => {
  fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'host' }));
  await start();
  await fireEvent.input(field(/Broker host/), { target: { value: 'broker.local' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(field(/Broker host/).getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText(/a \.local name/)).toBeTruthy();
});

it('scenario_reading_with_an_error', async () => {
  await start(json(200, document_({ readings: {
    ...noReadings, grid_power: { error: 'not_a_number', age_ms: 500 },
    grid_current_l1: { value_milli: 12000, age_ms: 3000 }, grid_voltage: { value_milli: 231500, age_ms: 65000 },
  } })));
  expect(screen.getByText('The topic receives a value that is not a number (0:00 ago)')).toBeTruthy();
  expect(screen.getByText('12 A (0:03 ago)')).toBeTruthy();
  expect(screen.getByText('231.5 V (1:05 ago)')).toBeTruthy();
  expect(screen.getAllByText('—')).toHaveLength(2);
});

it('shows a negative power with its unit', async () => {
  await start(json(200, document_({ readings: { ...noReadings, grid_power: { value_milli: -1500500, age_ms: 1000 } } })));
  expect(screen.getByText(/^-1,500\.5 W/)).toBeTruthy();
});

it('shows yielded as a pause for a firmware update, the counters and the last error', async () => {
  await start(json(200, document_({
    state: 'yielded', last_error: 'protocol', last_error_age_ms: 4000, connected_for_ms: null,
    dropped: { retained: 2, unknown_topic: 3, oversized: 1 },
  })));
  expect(screen.getByText('Paused for a firmware update')).toBeTruthy();
  expect(screen.getByText(/The broker’s answer could not be read\./)).toBeTruthy();
  expect(screen.getByText(/Try the protocol MQTT 3\.1\.1/)).toBeTruthy();
  expect(screen.getByText('2 retained, 3 unknown topic, 1 too large')).toBeTruthy();
});

it('does not suggest 3.1.1 when the stored protocol already is 3.1.1', async () => {
  await start(json(200, document_({ last_error: 'protocol', last_error_age_ms: 1 }, { protocol: '3.1.1' })));
  expect(screen.queryByText(/Try the protocol/)).toBeNull();
});

it('refreshes the status every 5 s while visible, keeps the typed form and stops when hidden', async () => {
  await start(json(200, document_()), json(200, document_({ state: 'backoff', last_error: 'refused_auth', last_error_age_ms: 1 }, { host: 'changed.lan' })));
  await fireEvent.input(field(/Broker host/), { target: { value: 'typed.lan' } });
  expect(fake.http.sent('GET', path)).toHaveLength(1);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(4000);
  expect(fake.http.sent('GET', path)).toHaveLength(1);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(2000);
  await advance(0);
  expect(fake.http.sent('GET', path)).toHaveLength(2);
  expect(screen.getByText(/Waiting to retry/)).toBeTruthy();
  expect(field(/Broker host/).value).toBe('typed.lan');

  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  document.dispatchEvent(new Event('visibilitychange'));
  await advance(0);
  const count = fake.http.sent('GET', path).length;
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(4000);
  expect(fake.http.sent('GET', path)).toHaveLength(count);
});

it('shows a failed read and retries', async () => {
  await start(apiError(503, 'busy'), json(200, document_()));
  expect(screen.getByText('Could not read the settings.')).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
  await advance(0);
  expect(field('Broker port').value).toBe('1883');
});

it('has the warning text in both languages', () => {
  for (const lang of ['en', 'fr'] as const) {
    expect(locales[lang]['warning.mqtt_config_unreadable']).toBeTruthy();
    expect(locales[lang]['warning_detail.mqtt_config_unreadable']).toBeTruthy();
  }
});

it('sends the edited port as a number and an emptied port as 0, refused as invalid', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { port: 8883 })), apiError(422, 'invalid_field', { field: 'port' }));
  await start();
  await fireEvent.input(field('Broker port'), { target: { value: '8883' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body(0).port).toBe(8883);
  expect(field('Broker port').value).toBe('8883');
  await fireEvent.input(field('Broker port'), { target: { value: '' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body(1).port).toBe(0);
  expect(field('Broker port').getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText('Enter a port from 1 to 65535.')).toBeTruthy();
});

it('marks a refused password and a refused protocol', async () => {
  fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'password' }), apiError(422, 'invalid_field', { field: 'protocol' }));
  await start();
  await fireEvent.input(field('Password'), { target: { value: 'x' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(field('Password').getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText('A password needs a user, and is at most 64 bytes.')).toBeTruthy();
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(field('Protocol').getAttribute('aria-invalid')).toBe('true');
  expect(field('Protocol').getAttribute('aria-describedby')).toBe('mqtt-protocol-error');
});

it('sends an empty password when the user is cleared after a password was typed', async () => {
  fake.http.on('PUT', path, json(200, document_()));
  await start();
  await fireEvent.input(field('Password'), { target: { value: 'typed' } });
  await fireEvent.input(field('User'), { target: { value: '' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body()).toMatchObject({ user: '', password: '' });
});

it('shows a memory shortage as the last error', async () => {
  await start(json(200, document_({ state: 'backoff', last_error: 'no_memory', last_error_age_ms: 2000 })));
  expect(screen.getByText(/Not enough memory for the connection\./)).toBeTruthy();
});

it('hints are linked to their fields', async () => {
  await start();
  expect(field('Client id').getAttribute('aria-describedby')).toBe('mqtt-client_id-hint');
  expect(document.getElementById('mqtt-grid_power_topic-hint')!.textContent).toMatch(/import/);
  expect(field('Grid power topic (W)').getAttribute('aria-describedby')).toBe('mqtt-grid_power_topic-hint');
});

it('reads at once when the page becomes visible again, and stops after leaving the page', async () => {
  await start();
  const hide = vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('hidden');
  document.dispatchEvent(new Event('visibilitychange'));
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(8000);
  expect(fake.http.sent('GET', path)).toHaveLength(1);
  hide.mockReturnValue('visible');
  document.dispatchEvent(new Event('visibilitychange'));
  await advance(0);
  expect(fake.http.sent('GET', path)).toHaveLength(2);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(6000);
  expect(fake.http.sent('GET', path)).toHaveLength(3);

  history.replaceState(null, '', '#settings');
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await advance(0);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(10000);
  expect(fake.http.sent('GET', path)).toHaveLength(3);
});

it('goes back to the password page when the session ends during a refresh', async () => {
  await start(json(200, document_()), apiError(401, 'unauthorized'));
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(5500);
  expect(screen.queryByLabelText('Broker port')).toBeNull();
  expect(screen.getByLabelText('Installer password')).toBeTruthy();
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(10000);
  expect(fake.http.sent('GET', path)).toHaveLength(2);
});

it('drops a read that was started before a save', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { host: 'saved.lan' })));
  await start(json(200, document_()), json(200, document_({}, { host: 'stale.lan' }), 3000));
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(5000);
  await fireEvent.submit(field('Password').form!);
  await advance(4000);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(0);
  expect(field(/Broker host/).value).toBe('saved.lan');
});

it('scenario_retained_option_saved: the PUT carries use_retained true once ticked', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { use_retained: true })));
  await start();
  const box = field('Use retained values');
  expect(box.checked).toBe(false);
  expect(screen.getByText(/last value kept by the broker/)).toBeTruthy();
  await fireEvent.click(box);
  await fireEvent.submit(box.form!);
  await advance(0);
  expect(body()).toEqual({ ...settings, use_retained: true });
  expect(field('Use retained values').checked).toBe(true);
});

it('scenario_retained_option_kept: an untouched checkbox is sent as loaded', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { use_retained: true, host: 'other.lan' })));
  await start(json(200, document_({}, { use_retained: true })));
  expect(field('Use retained values').checked).toBe(true);
  await fireEvent.input(field(/Broker host/), { target: { value: 'other.lan' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body().use_retained).toBe(true);
  expect(body().port).toBe(1883);
});

it('sends use_retained false, never omitted, when the document lacks it', async () => {
  const { use_retained: _, ...old } = settings;
  fake.http.on('PUT', path, json(200, document_()));
  await start(json(200, { ...old, password_set: true, status }));
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(body().use_retained).toBe(false);
});

it('scenario_retained_reading: marks a retained reading, not a live one', async () => {
  await start(json(200, document_({ readings: {
    ...noReadings,
    grid_power: { value_milli: 1500000, age_ms: 2000, retained: true },
    grid_current_l1: { value_milli: 12000, age_ms: 3000, retained: false },
    grid_voltage: { value_milli: 230000, age_ms: 3000 },
    grid_current_l2: { error: 'not_a_number', age_ms: 4000, retained: true },
  } })));
  expect(screen.getAllByText('retained, measurement age unknown')).toHaveLength(2);
  expect(screen.getByText(/^1,500 W/).closest('dd')!.textContent).toContain('retained, measurement age unknown');
  // A retained error (e.g. `unavailable` replayed) is marked too (safety review 10.12, N2).
  expect(screen.getAllByText('retained, measurement age unknown')[1].closest('dd')!.textContent).not.toMatch(/W|V/);
});

it('has the retained strings in French', async () => {
  setLang('fr');
  await start(json(200, document_({ readings: { ...noReadings, grid_power: { value_milli: 1000, age_ms: 1000, retained: true } } })));
  expect(field('Utiliser les valeurs retenues')).toBeTruthy();
  expect(screen.getByText('retenue, âge de la mesure inconnu')).toBeTruthy();
});
