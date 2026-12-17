import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Reply } from './fake';

const login = '/api/v1/auth/login';
const system = '/api/v1/installer/system';
const scan = '/api/v1/installer/wifi-scan';
const settings = {
  nominal_voltage_mv: 230000, hostname: 'nova-garage', extra_host_names: ['evse.example.org'],
  wifi_ssid: 'home', sntp_server: 'pool.ntp.org',
};
const stored = { ...settings, wifi_psk_set: true };
const saved = json(200, { restart_required: true });
const hostile = '<img src=x onerror=window.x=1>';
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  history.replaceState(null, '', '#wifi');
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

function button(name: string | RegExp) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
function ssid() { return screen.getByLabelText<HTMLInputElement>('Network name (SSID)'); }
function password() { return screen.getByLabelText<HTMLInputElement>('Wi-Fi password', { exact: true }); }

function state(revision = 0, name = 'charging') {
  const snapshot = stateFixture(name);
  return { ...snapshot, installer: { ...snapshot.installer, system_rev: revision } };
}

async function start({ link = 'charging', reads = [json(200, stored)] }: { link?: string; reads?: Reply[] } = {}) {
  const snapshot = state(0, link);
  fake.http.on('GET', '/api/v1/state', json(200, snapshot))
    .on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', system, ...reads);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  fake.ws.last.sendInfo(infoFixture());
  await advance(0);
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await advance(0);
}

it.each([
  ['scenario_scan_busy', 'busy', 'Wi-Fi is busy. Try again in a moment.'],
  ['scenario_scan_failed', 'scan_failed', 'The Wi-Fi scan failed.'],
])('%s', async (_name, code, message) => {
  fake.http.on('POST', scan, apiError(503, code));
  await start();
  await fireEvent.click(button('Scan'));
  await advance(0);
  expect(screen.getByText(message)).toBeTruthy();
  expect(screen.queryByText('No network found.')).toBeNull();
  expect(button('Scan again').disabled).toBe(false);
  expect(ssid().disabled).toBe(false);
  await advance(6000);
  expect(fake.http.sent('POST', scan)).toHaveLength(1);
});

it('scenario_hostile_ssid', async () => {
  fake.http.on('POST', scan, json(200, { networks: [
    { ssid: hostile, rssi_dbm: -70, open: true },
    { ssid: 'Home', rssi_dbm: -55, open: false },
  ] }));
  await start();
  await fireEvent.click(button('Scan'));
  await advance(0);
  expect(screen.getAllByRole('listitem').map(item => item.textContent?.trim())).toEqual([
    expect.stringMatching(/^Home\s+Secured · -55\s+dBm$/), expect.stringContaining(hostile),
  ]);
  expect(button(/onerror/).textContent).toMatch(/Open · -70\s+dBm/);
  expect(document.querySelector('img[src=x]')).toBeNull();
  await fireEvent.click(button(/onerror/));
  expect(ssid().value).toBe(hostile);
});

it.each(['link_down', 'stalled'])('scenario_wifi_usable_with_%s', async link => {
  fake.http.on('POST', scan, json(200, { networks: [] })).on('PUT', system, saved);
  await start({ link });
  await fireEvent.click(button('Scan'));
  await advance(0);
  expect(screen.getByText('No network found.')).toBeTruthy();
  await fireEvent.input(ssid(), { target: { value: 'Hidden' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(screen.getByText(/Saved.*next restart/)).toBeTruthy();
});

it('scenario_wi_fi_network_changed_without_a_new_password', async () => {
  fake.http.on('PUT', system, saved, json(200, { restart_required: true }, 200));
  const consoles = (['log', 'info', 'warn', 'error', 'debug'] as const).map(method => vi.spyOn(console, method));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Hidden' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  const writes = () => fake.http.sent('PUT', system);
  expect(JSON.parse(writes()[0]!.body!)).toEqual({ ...settings, wifi_ssid: 'Hidden' });

  const secret = 'FreshSecret42';
  await fireEvent.input(password(), { target: { value: secret } });
  await fireEvent.submit(password().form!);
  expect(password().value).toBe('');
  await advance(0);
  expect(JSON.parse(writes()[1]!.body!)).toEqual({ ...settings, wifi_ssid: 'Hidden', wifi_psk: secret });
  expect(location.href).not.toContain(secret);
  expect(fake.http.requests.map(request => request.path).join()).not.toContain(secret);
  expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain(secret);
  expect(JSON.stringify(consoles.flatMap(spy => spy.mock.calls))).not.toContain(secret);
  expect(document.documentElement.outerHTML).not.toContain(secret);
  expect(Array.from(document.querySelectorAll('input'), input => input.value)).not.toContain(secret);
});

it('shows invalid_field on the Wi-Fi password field and clears that password', async () => {
  fake.http.on('PUT', system, apiError(422, 'invalid_field', { field: 'wifi_psk' }));
  await start();
  await fireEvent.input(password(), { target: { value: 'short' } });
  await fireEvent.submit(password().form!);
  await advance(0);
  expect(password().value).toBe('');
  expect(password().getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText('Enter a valid Wi-Fi password.').id).toBe('wifi-save-error');
});

it('re-reads each revision, including a change during the read, without replacing an in-progress draft', async () => {
  const changed = { ...stored, hostname: 'new-host', wifi_ssid: 'updated' };
  fake.http.on('PUT', system, saved);
  await start({ reads: [
    json(200, stored), json(200, { ...stored, wifi_ssid: 'intermediate' }, 100), json(200, changed),
  ] });
  await fireEvent.input(ssid(), { target: { value: 'draft' } });
  fake.ws.last.sendState(state(1));
  await advance(0);
  fake.ws.last.sendState(state(2));
  await advance(100);
  expect(fake.http.sent('GET', system)).toHaveLength(3);
  expect(ssid().value).toBe('draft');
  expect(screen.getByText('Changed on the unit: updated')).toBeTruthy();
  await fireEvent.click(button('Use the unit’s value'));
  expect(ssid().value).toBe('updated');
  await fireEvent.input(ssid(), { target: { value: 'draft again' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(JSON.parse(fake.http.sent('PUT', system)[0]!.body!)).toEqual({
    ...settings, hostname: 'new-host', wifi_ssid: 'draft again',
  });
});

it('records the revision at HTTP dispatch when the read waits behind a scan', async () => {
  fake.http.on('POST', scan, json(200, { networks: [] }, 100));
  await start({ reads: [json(200, stored), json(200, { ...stored, wifi_ssid: 'updated' })] });
  await fireEvent.click(button('Scan'));
  fake.ws.last.sendState(state(1));
  await advance(0);
  fake.ws.last.sendState(state(2));
  await advance(100);
  expect(fake.http.sent('GET', system)).toHaveLength(2);
  expect(ssid().value).toBe('updated');
  expect(screen.queryByRole('button', { name: /refresh/i })).toBeNull();
});

it('re-reads once after reconnect at the same revision and returns to login on 401', async () => {
  await start({ reads: [json(200, stored), apiError(401, 'unauthorized')] });
  const first = fake.ws.last;
  first.drop();
  await advance(1500);
  expect(fake.ws.last).not.toBe(first);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  await advance(0);
  expect(fake.http.sent('GET', system)).toHaveLength(2);
  expect(screen.getByText('Session ended. Log in again.')).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
});

it('shows live network info without reading the installer document again', async () => {
  await start();
  const updated = infoFixture();
  updated.network.station = { ssid: 'Actual network', ipv4: '192.168.1.9', rssi_dbm: -69 };
  updated.network.access_point = null;
  fake.ws.last.sendInfo(updated);
  await advance(0);
  expect(screen.getByText('Actual network')).toBeTruthy();
  expect(screen.getByText('192.168.1.9')).toBeTruthy();
  expect(screen.getByText(/-69\s+dBm/)).toBeTruthy();
  expect(ssid().value).toBe('home');
  expect(fake.http.sent('GET', system)).toHaveLength(1);
});

it('keeps the previous document after a refused read and retries on the next revision', async () => {
  await start({ reads: [
    json(200, stored), apiError(503, 'busy'), json(200, { ...stored, wifi_ssid: 'updated' }),
  ] });
  fake.ws.last.sendState(state(1));
  await advance(0);
  expect(ssid().value).toBe('home');
  expect(screen.getByText('Could not read the settings.')).toBeTruthy();
  await advance(1000);
  expect(fake.http.sent('GET', system)).toHaveLength(2);
  fake.ws.last.sendState(state(2));
  await advance(0);
  expect(ssid().value).toBe('updated');
  expect(screen.queryByText('Could not read the settings.')).toBeNull();
});

it('scenario_wifi_saved_offers_restart_now', async () => {
  fake.http.on('PUT', system, saved).on('POST', '/api/v1/installer/restart', json(202, {}));
  await start();
  expect(screen.queryByRole('button', { name: 'Restart now' })).toBeNull();
  await fireEvent.input(ssid(), { target: { value: 'Hidden' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(screen.getByText(/Saved.*next restart/)).toBeTruthy();
  expect(fake.http.sent('POST', '/api/v1/installer/restart')).toHaveLength(0);
  await fireEvent.click(button('Restart now'));
  await advance(0);
  expect(fake.http.sent('POST', '/api/v1/installer/restart')).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});
