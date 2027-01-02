import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { locales, setLang } from '../src/lib/i18n.svelte';
import { parse } from 'yaml';
import openapi from '../../api/openapi.yaml?raw';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

const login = '/api/v1/auth/login';
const path = '/api/v1/installer/mqtt';
const advance = vi.advanceTimersByTimeAsync;
const settings = {
  enabled: true, host: 'broker.lan', port: 1883, tls: false, protocol: '5', client_id: 'nova-garage', user: 'nova', base_topic: 'nova/garage',
  home_assistant: false, accept_commands: false,
};
const status = {
  state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, commands_refused: false,
  dropped: { retained: 0, unknown_topic: 0, oversized: 0 },
};
const document_ = (extra: Record<string, Json> = {}, over: Record<string, Json> = {}): Json =>
  ({ ...settings, password_set: true, certificate_set: false, status: { ...status, ...extra }, ...over });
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
const { InstallerMqtt: read, InstallerMqttUpdate: write } = parse(openapi).components.schemas;
/** A document sent. Nova refuses the whole of it for one field that it does not know. */
function body(index = 0) {
  const sent = JSON.parse(fake.http.sent('PUT', path)[index]!.body!);
  expect(Object.keys(write.properties)).toEqual(expect.arrayContaining(Object.keys(sent)));
  expect(Object.keys(sent)).toEqual(expect.arrayContaining(write.required));
  return sent;
}

async function start(...reads: ReturnType<typeof json>[]) {
  const snapshot = stateFixture('charging');
  fake.http.on('GET', '/api/v1/state', json(200, snapshot))
    .on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, ...(reads.length ? reads : [json(200, document_())]))
    .on('GET', '/api/v1/installer/measurements', json(200, { grid_power_topic: 'meter/power', use_retained: false, http_inputs: [] }));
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

it('reads the whole document of the contract', () => {
  expect(Object.keys(document_() as object).sort()).toEqual([...read.required].sort());
});

it('scenario_open_mqtt', async () => {
  await start();
  expect(screen.getByRole('heading', { name: 'MQTT' })).toBeTruthy();
  expect(screen.queryByText('Planned for a later version.')).toBeNull();
  expect(field('Broker host (IP address or DNS name, not .local)').value).toBe('broker.lan');
  expect(field('Broker port').value).toBe('1883');
  expect(field('Protocol').value).toBe('5');
  expect(field('Client id').value).toBe('nova-garage');
  expect(field('User').value).toBe('nova');
  expect(screen.queryByText(/meter\/power/)).toBeNull();
  expect(screen.getByText(/^Connected/)).toBeTruthy();
  const protocol = [...field('Protocol').querySelectorAll('option')].map(option => option.value);
  expect(protocol).toEqual(['5', '3.1.1']);
});

it('asks for the installer password without a session', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('charging'));
  fake.ws.last.sendInfo(infoFixture());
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
  const { tls: _, home_assistant: __, accept_commands: ___, ...connection } = settings;
  expect(sent).toEqual({ ...connection, host: 'other.lan' });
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
  await fireEvent.input(field('Client id'), { target: { value: 'typed' } });
  await fireEvent.submit(field('Password').form!);
  await advance(0);
  expect(field(/Broker host/).value).toBe('edited.lan');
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

it('shows yielded as a pause for an update or a download, the counters and the last error', async () => {
  await start(json(200, document_({
    state: 'yielded', last_error: 'protocol', last_error_age_ms: 4000, connected_for_ms: null,
    dropped: { retained: 2, unknown_topic: 3, oversized: 1 },
  })));
  expect(screen.getByText('Paused for an update or a download')).toBeTruthy();
  expect(screen.getByText(/The broker’s answer could not be read\./)).toBeTruthy();
  expect(screen.getByText(/try that protocol/)).toBeTruthy();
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
  // scenario_connection_refused
  expect(screen.getByText(/The broker refused the user or password\./)).toBeTruthy();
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
    expect(locales[lang]!['warning.mqtt_config_unreadable']).toBeTruthy();
    expect(locales[lang]!['warning_detail.mqtt_config_unreadable']).toBeTruthy();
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

const save = async () => {
  await fireEvent.submit(field('Password').form!);
  await advance(0);
};
const commandsHint = 'Anyone who can publish on the broker can control charging.';
const entitiesStay = /Home Assistant will keep the entities/;

it('shows Home Assistant and commands off on a first visit, and sends each only when changed', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { home_assistant: true })));
  await start();
  expect(field('Home Assistant').checked).toBe(false);
  expect(field('Accept commands').checked).toBe(false);
  expect(screen.getByText(commandsHint).id).toBe(field('Accept commands').getAttribute('aria-describedby'));
  await fireEvent.click(field('Home Assistant'));
  await save();
  expect(body(0).home_assistant).toBe(true);
  expect(body(0)).not.toHaveProperty('accept_commands');
  await save();
  expect(body(1)).not.toHaveProperty('home_assistant');
});

it.each([['an edited', true], ['an untouched', false]])('does not turn commands on again from %s page left open', async (_, edited) => {
  const on = { home_assistant: true, accept_commands: true };
  fake.http.on('PUT', path, json(200, document_()));
  await start(json(200, document_({}, on)), json(200, document_()));
  if (edited) await fireEvent.input(field(/Broker host/), { target: { value: 'typed.lan' } });
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(6000);
  expect(fake.http.sent('GET', path).length).toBeGreaterThan(1);
  await save();
  expect(body()).not.toHaveProperty('accept_commands');
  expect(body()).not.toHaveProperty('home_assistant');
});

it('sends commands turned off', async () => {
  fake.http.on('PUT', path, json(200, document_()));
  await start(json(200, document_({}, { accept_commands: true })));
  await fireEvent.click(field('Accept commands'));
  await save();
  expect(body().accept_commands).toBe(false);
});

it('warns that the entities stay when MQTT is unchecked with Home Assistant stored on', async () => {
  await start(json(200, document_({}, { home_assistant: true })));
  expect(screen.queryByText(entitiesStay)).toBeNull();
  await fireEvent.click(field('Enable MQTT'));
  const warning = screen.getByText(entitiesStay);
  expect(screen.getByRole('button', { name: 'Save' }).getAttribute('aria-describedby')).toContain(warning.id);
});

it('does not warn when MQTT is already off: saving would remove nothing', async () => {
  await start(json(200, document_({}, { home_assistant: true, enabled: false })));
  expect(screen.queryByText(entitiesStay)).toBeNull();
});

it('does not warn when Home Assistant was never stored on', async () => {
  await start();
  await fireEvent.click(field('Home Assistant'));
  await fireEvent.click(field('Enable MQTT'));
  expect(screen.queryByText(entitiesStay)).toBeNull();
});

it.each([true, false])('says whether the broker refuses commands (%s)', async refused => {
  await start(json(200, document_({ commands_refused: refused, last_error: refused ? 'refused' : null, last_error_age_ms: 400 })));
  expect(!!screen.queryByText(/does not let commands through\. Measurements still work\./)).toBe(refused);
  expect(!!screen.queryByText(/refused the connection or a topic/)).toBe(refused);
  expect(screen.getByText(/^Connected/)).toBeTruthy();
});

it('gives the reason of a refused base topic', async () => {
  fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'base_topic' }));
  await start();
  await fireEvent.input(field(/Base topic/), { target: { value: 'homeassistant' } });
  await save();
  expect(screen.getByText(/no “homeassistant\/…” nor “…\/set”/)).toBeTruthy();
});

it('shows the two options and the broker text in French', async () => {
  setLang('fr');
  await start();
  expect(field('Home Assistant')).toBeTruthy();
  expect(field('Accepter les commandes')).toBeTruthy();
  expect(screen.getByText('Toute personne qui peut publier sur le broker peut piloter la charge.')).toBeTruthy();
});

const certificate = '/api/v1/installer/mqtt/certificate';
const tls = () => field('Encrypted connection (TLS)');
const choose = (content: string | Uint8Array<ArrayBuffer>) =>
  fireEvent.change(field('Certificate file (PEM or DER)'), { target: { files: [new File([content], 'ca.crt')] } });
/** The smallest shape of a certificate: a sequence that starts with a sequence. */
const pem = '-----BEGIN CERTIFICATE-----\nMAMwAQA=\n-----END CERTIFICATE-----\n';

it.each([
  [1883, true, '8883'], [9001, true, '9001'], [8883, false, '1883'], [9001, false, '9001'],
])('port %i, encryption turned %s: %s, and nothing sent', async (port, on, after) => {
  await start(json(200, document_({}, { port, tls: !on })));
  await fireEvent.click(tls());
  expect(field('Broker port').value).toBe(after);
  expect(fake.http.sent('PUT', path)).toHaveLength(0);
});

it('asks for the password again when the encryption is turned off, whatever the port, and sends the option', async () => {
  fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'password' }));
  await start(json(200, document_({}, { port: 9001, tls: true })));
  expect(screen.queryByText(/^Without encryption/)).toBeNull();
  await fireEvent.click(tls());
  expect(screen.getByText(/^Without encryption: type the MQTT password again/)).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await advance(0);
  expect(body().tls).toBe(false);
  expect(screen.getByText(/^Without encryption/).id).toBe('mqtt-password-error');
});

it('says whether a certificate is stored, and removes it', async () => {
  fake.http.on('DELETE', certificate, json(200, { certificate_set: false }));
  await start(json(200, document_({}, { tls: true, certificate_set: true })));
  expect(screen.getByText('A certificate is stored.')).toBeTruthy();
  await fireEvent.click(screen.getByRole('button', { name: 'Remove the certificate' }));
  await advance(0);
  expect(screen.getByText(/^Without a file/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Remove the certificate' })).toBeNull();
  expect(document.activeElement).toBe(field('Certificate file (PEM or DER)'));
});

it('says that Save turns the encryption on while the switch is not saved', async () => {
  fake.http.on('PUT', certificate, json(200, { certificate_set: true }))
    .on('PUT', path, json(200, document_({}, { tls: true, port: 8883, certificate_set: true })));
  await start();
  await fireEvent.click(tls());
  await choose(pem);
  await vi.waitFor(() => expect(screen.getByText('Certificate stored. Save to turn encryption on.')).toBeTruthy());
  expect(screen.queryByText('Saved and applied.')).toBeNull();
  await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await advance(0);
  expect(body().tls).toBe(true);
  expect(screen.queryByText(/Save to turn encryption on/)).toBeNull();
});

it('says when the file cannot be read', async () => {
  await start(json(200, document_({}, { tls: true })));
  const file = new File([pem], 'ca.crt');
  file.arrayBuffer = () => Promise.reject(new Error('gone'));
  await fireEvent.change(field('Certificate file (PEM or DER)'), { target: { files: [file] } });
  await vi.waitFor(() => expect(screen.getByText(/must hold one certificate/)).toBeTruthy());
});

it('does not send the option again when it was not changed here', async () => {
  fake.http.on('PUT', path, json(200, document_({}, { tls: true })));
  await start(json(200, document_({}, { tls: true })));
  await fireEvent.input(field('User'), { target: { value: 'other' } });
  await fireEvent.click(screen.getByRole('button', { name: 'Save' }));
  await advance(0);
  expect(body()).not.toHaveProperty('tls');
});

it('sends a PEM certificate as DER at once and keeps the unsaved edits', async () => {
  fake.http.on('PUT', certificate, json(200, { certificate_set: true }));
  await start();
  await fireEvent.click(tls());
  await choose('issuer text\n' + pem);
  await vi.waitFor(() => expect(screen.getByText('A certificate is stored.')).toBeTruthy());
  expect(field('Certificate file (PEM or DER)').getAttribute('aria-describedby')).toBe('mqtt-certificate-message');
  const sent = fake.http.sent('PUT', certificate)[0]!;
  expect(sent.headers['content-type']).toBe('application/octet-stream');
  expect((tls() as HTMLInputElement).checked).toBe(true);
  expect(field('Broker port').value).toBe('8883');
});

it.each([
  ['two certificates', pem.repeat(2), /must hold one certificate/],
  ['a certificate and its key', pem + pem.replaceAll('CERTIFICATE', 'PRIVATE KEY'), /private key: keep it secret/],
  ['a DER key', new Uint8Array([0x30, 0x81, 3, 0x02, 1, 0]), /private key: keep it secret/],
  ['no certificate', pem.replaceAll('CERTIFICATE', 'CERTIFICATE REQUEST'), /must hold one certificate/],
  ['more than 2048 bytes', new Uint8Array(2049).fill(0x30), /cannot use this certificate/],
  ['a key in UTF-16', new Uint8Array([0xff, 0xfe, ...Array.from(pem.replaceAll('CERTIFICATE', 'PRIVATE KEY'), c => [c.charCodeAt(0), 0]).flat()]),
    /must hold one certificate/],
  ['nothing', new Uint8Array(), /must hold one certificate/],
  ['an encrypted DER key', new Uint8Array([0x30, 0x82, 0, 6, 0x30, 4, 0x06, 2, 0, 0]), /private key: keep it secret/],
])('refuses a file with %s and sends nothing', async (_, content, text) => {
  await start(json(200, document_({}, { tls: true })));
  await choose(content);
  await vi.waitFor(() => expect(screen.getByText(text)).toBeTruthy());
  expect(fake.http.sent('PUT', certificate)).toHaveLength(0);
});

it('says when Nova refuses the certificate', async () => {
  fake.http.on('PUT', certificate, apiError(422, 'invalid_field', { field: 'certificate' }));
  await start(json(200, document_({}, { tls: true })));
  await choose(new Uint8Array([0x30, 3, 0x30, 1, 0]));
  await vi.waitFor(() => expect(screen.getByText('Nova cannot use this certificate.')).toBeTruthy());
});

it.each([
  ['tls_certificate', /certificate is refused. Check the certificate and the broker’s name/],
  ['tls_handshake', /encrypted connection did not open/],
  ['clock_not_set', /does not have the time yet/],
])('tells %s in plain words', async (last_error, text) => {
  await start(json(200, document_({ state: 'backoff', last_error, last_error_age_ms: 0 }, { tls: true })));
  expect(screen.getByText(text)).toBeTruthy();
});
