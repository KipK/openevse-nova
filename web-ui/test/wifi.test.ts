import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, networkError, networkInfo, stateFixture, type FakeApi, type Json, type Reply } from './fake';

const login = '/api/v1/auth/login';
const system = '/api/v1/installer/system';
const scan = '/api/v1/installer/wifi-scan';
const joinPath = '/api/v1/installer/wifi-join';
const settings = {
  nominal_voltage_mv: 230000, hostname: 'nova-garage', extra_host_names: ['evse.example.org'],
  wifi_ssid: 'home', sntp_server: 'pool.ntp.org',
};
const stored = { ...settings, wifi_psk_set: true };
const hostile = '<img src=x onerror=window.x=1>';
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  history.replaceState(null, '', '#network');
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

/** Advance `ms` with the stream kept alive (12 s of silence would drop the link). */
async function wait(ms: number) {
  for (let spent = 0; spent < ms; spent += 5000) {
    fake.ws.last.sendState(state());
    await advance(Math.min(5000, ms - spent));
  }
}

function joined(name: string, join: number) {
  return networkInfo({ station: { ssid: name, ipv4: '192.168.1.9', rssi_dbm: -50 }, join: { join, state: 'joined' } });
}

function state(revision = 0, name = 'charging') {
  const snapshot = stateFixture(name);
  return { ...snapshot, installer: { ...snapshot.installer, system_rev: revision } };
}

async function start({ link = 'charging', reads = [json(200, stored)] }: { link?: string; reads?: Reply[] } = {}) {
  const snapshot = state(0, link);
  fake.http.on('GET', '/api/v1/state', json(200, snapshot))
    .on('POST', login, json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', system, ...reads)
    .on('GET', '/api/v1/installer/host-names', json(200, { extra_host_names: [] }));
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

it('shows and hides the Wi-Fi password, and hides it again after a submit', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  await start();
  await fireEvent.click(button('Show Wi-Fi password'));
  expect(password().type).toBe('text');
  await fireEvent.click(button('Hide Wi-Fi password'));
  expect(password().type).toBe('password');
  await fireEvent.click(button('Show Wi-Fi password'));
  await fireEvent.submit(password().form!);
  await advance(0);
  expect(password().type).toBe('password');
});

it.each(['link_down', 'stalled'])('scenario_wifi_usable_with_%s', async link => {
  fake.http.on('POST', scan, json(200, { networks: [] })).on('POST', joinPath, json(202, { join: 1 }));
  await start({ link });
  await fireEvent.click(button('Scan'));
  await advance(0);
  expect(screen.getByText('No network found.')).toBeTruthy();
  await fireEvent.input(ssid(), { target: { value: 'Hidden' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(screen.getByText('Connecting…')).toBeTruthy();
});

it('scenario_network_changed_through_the_station', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  const consoles = (['log', 'info', 'warn', 'error', 'debug'] as const).map(method => vi.spyOn(console, method));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  expect(screen.getByText(/leaves this network for a few seconds.*http:\/\/nova-a1b2c3\.local/)).toBeTruthy();
  const secret = 'FreshSecret42';
  await fireEvent.input(password(), { target: { value: secret } });
  await fireEvent.submit(password().form!);
  expect(password().value).toBe('');
  await advance(0);
  expect(JSON.parse(fake.http.sent('POST', joinPath)[0]!.body!)).toEqual({ wifi_ssid: 'Cafe', wifi_psk: secret });
  expect(screen.getByText('Connecting…')).toBeTruthy();
  expect(fake.http.sent('PUT', system)).toHaveLength(0);
  fake.ws.last.sendInfo(joined('Cafe', 1));
  await advance(0);
  expect(screen.getByText('Connected to Cafe. Nova’s address is 192.168.1.9.')).toBeTruthy();
  expect(screen.queryByText(/Saved.*next restart/)).toBeNull();
  expect(location.href).not.toContain(secret);
  expect(fake.http.requests.map(request => request.path).join()).not.toContain(secret);
  expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain(secret);
  expect(JSON.stringify(consoles.flatMap(spy => spy.mock.calls))).not.toContain(secret);
  expect(document.documentElement.outerHTML).not.toContain(secret);
});

it('scenario_wrong_wi_fi_password_in_settings', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  await fireEvent.input(password(), { target: { value: 'wrongwrong' } });
  await fireEvent.submit(password().form!);
  await advance(0);
  fake.ws.last.sendInfo(networkInfo({ join: { join: 1, state: 'failed', reason: 'wrong_password' } }));
  await advance(0);
  expect(screen.getByText('The Wi-Fi password was refused. Enter it again.')).toBeTruthy();
  expect(password().value).toBe('');
  expect(ssid().value).toBe('Cafe');
  expect(button('Try again').disabled).toBe(false);
});

it('a joined outcome under another join number is ignored (I9)', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 2 }));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
  await fireEvent.submit(password().form!);
  await advance(0);
  fake.ws.last.sendInfo(joined('Cafe', 1));
  await advance(0);
  expect(screen.getByText('Connecting…')).toBeTruthy();
  fake.ws.last.sendInfo(networkInfo({ join: { join: 3, state: 'failed', reason: 'failed' } }));
  await advance(0);
  expect(screen.getByText('Connecting…')).toBeTruthy();
  fake.ws.last.sendInfo(joined('Cafe', 2));
  await advance(0);
  expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
});

describe('a lost join reply', () => {
  async function lose(target: string, before: Json = null) {
    fake.http.on('POST', joinPath, networkError());
    await start();
    if (before) fake.ws.last.sendInfo(networkInfo({ join: before }));
    await advance(0);
    await fireEvent.input(ssid(), { target: { value: target } });
    await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
    await fireEvent.submit(password().form!);
    await advance(0);
    expect(screen.getByText('Connecting…')).toBeTruthy();
  }

  it('scenario_join_reply_lost_through_the_station: the first join above the noted number is this one', async () => {
    await lose('Cafe', { join: 4, state: 'joined' });
    fake.ws.last.sendInfo(networkInfo({ join: { join: 7, state: 'joining' } }));
    await advance(0);
    expect(screen.getByText('Connecting…')).toBeTruthy();
    fake.ws.last.sendInfo(joined('Cafe', 7));
    await advance(0);
    expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
  });

  it('shows the change as not applied when Nova never took the request', async () => {
    await lose('Cafe', { join: 4, state: 'joined' });
    fake.ws.last.sendInfo(networkInfo({ join: { join: 4, state: 'joined' } }));
    await advance(0);
    // The 202 may be late or the join still in its grace: no conclusion yet.
    expect(screen.getByText('No answer from Nova yet. Waiting…')).toBeTruthy();
    expect(screen.queryByText(/did not apply/)).toBeNull();
    await wait(15_000);
    expect(screen.queryByText(/did not apply/)).toBeNull();
    await wait(5000);
    expect(screen.getByText('The change did not apply. Nova kept its network.')).toBeTruthy();
  });

  it('a late join under a newer number still decides after the old number was seen', async () => {
    await lose('Cafe', { join: 4, state: 'joined' });
    fake.ws.last.sendInfo(networkInfo({ join: { join: 4, state: 'joined' } }));
    await advance(0);
    fake.ws.last.sendInfo(networkInfo({ join: { join: 5, state: 'failed', reason: 'not_found' } }));
    await advance(0);
    expect(screen.getByText('No network with that name is in range.')).toBeTruthy();
  });

  it('scenario_join_reply_lost_and_nova_restarted: another SSID with an address is applied', async () => {
    await lose('Cafe');
    fake.ws.last.sendInfo(networkInfo({ station: { ssid: 'Cafe', ipv4: '192.168.1.9', rssi_dbm: -50 }, join: null }));
    await advance(0);
    expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
  });

  it('scenario_join_reply_lost_and_nova_restarted: the same SSID is never shown as applied', async () => {
    await lose('home');
    fake.ws.last.sendInfo(networkInfo({ join: null }));
    await advance(0);
    expect(screen.getByText('Nova is on that network, but the new password is not confirmed.')).toBeTruthy();
    expect(screen.queryByText(/^Connected to/)).toBeNull();
  });

  it('decides from the info already held once the stream is alive and nothing new comes', async () => {
    await lose('Cafe');
    await advance(10_000);
    expect(screen.getByText('The change did not apply. Nova kept its network.')).toBeTruthy();
  });
});

describe('a restart after the 202', () => {
  async function accepted(frame = true) {
    fake.http.on('POST', joinPath, json(202, { join: 1 }));
    await start();
    await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
    await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
    await fireEvent.submit(password().form!);
    await advance(0);
    if (frame) {
      fake.ws.last.sendInfo(networkInfo({ join: { join: 1, state: 'joining' } }));
      await advance(0);
    }
    expect(screen.getByText('Connecting…')).toBeTruthy();
  }

  async function reconnect(station: Json) {
    fake.ws.last.drop();
    await advance(1500);
    fake.ws.last.accept();
    fake.ws.last.sendState(state());
    fake.ws.last.sendInfo(networkInfo({ station, join: null }));
    await advance(0);
  }

  it('detects the restart by the stream reconnecting when no join frame was seen: new network', async () => {
    await accepted(false);
    await reconnect({ ssid: 'Cafe', ipv4: '192.168.1.9', rssi_dbm: -50 });
    expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
  });

  it('detects the restart by the stream reconnecting when no join frame was seen: old network', async () => {
    await accepted(false);
    await reconnect({ ssid: 'home', ipv4: '192.168.1.42', rssi_dbm: -61 });
    expect(screen.getByText('The change did not apply. Nova kept its network.')).toBeTruthy();
  });

  it('shows the change as applied when the station is on the new network', async () => {
    await accepted();
    fake.ws.last.sendInfo(networkInfo({ station: { ssid: 'Cafe', ipv4: '192.168.1.9', rssi_dbm: -50 }, join: null }));
    await advance(0);
    expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
  });

  it('is not joined when the station is still the old network, and never matches a new boot number', async () => {
    await accepted();
    fake.ws.last.sendInfo(networkInfo({ join: null }));
    await advance(0);
    expect(screen.getByText('The change did not apply. Nova kept its network.')).toBeTruthy();
    expect(screen.queryByText(/^Connected to/)).toBeNull();
  });

  it('is not joined when no station comes back, only after the settle time', async () => {
    await accepted();
    fake.ws.last.sendInfo(networkInfo({ station: null, join: null }));
    await advance(0);
    expect(screen.getByText('Connecting…')).toBeTruthy();
    fake.ws.last.sendInfo(networkInfo({ station: null, join: { join: 1, state: 'joined' } }));
    await advance(0);
    expect(screen.queryByText(/^Connected to/)).toBeNull();
    await wait(20_000);
    expect(screen.getByText('The change did not apply. Nova kept its network.')).toBeTruthy();
  });
});

it('adds a hint when a join to an unscanned network with no password fails', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Hidden' } });
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(JSON.parse(fake.http.sent('POST', joinPath)[0]!.body!)).toEqual({ wifi_ssid: 'Hidden', wifi_psk: '' });
  fake.ws.last.sendInfo(networkInfo({ join: { join: 1, state: 'failed', reason: 'wrong_password' } }));
  await advance(0);
  expect(screen.getByText('If the network is protected, enter its password.')).toBeTruthy();
});

it('scenario_join_while_nova_is_busy', async () => {
  fake.http.on('POST', joinPath, apiError(503, 'busy'), apiError(503, 'busy'), json(202, { join: 1 }));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
  await fireEvent.submit(password().form!);
  await advance(0);
  expect(screen.getByText('Nova is busy, waiting…')).toBeTruthy();
  expect(password().value).toBe('');
  await advance(2999);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(1);
  await advance(1);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(2);
  await advance(3000);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(3);
  expect(JSON.parse(fake.http.sent('POST', joinPath)[2]!.body!)).toEqual({ wifi_ssid: 'Cafe', wifi_psk: 'FreshSecret42' });
  expect(screen.getByText('Connecting…')).toBeTruthy();
});

it('stops waiting for a busy Nova after 30 s and offers to try again', async () => {
  fake.http.on('POST', joinPath, apiError(503, 'busy'));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
  await fireEvent.submit(password().form!);
  await wait(30_000);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(11);
  expect(screen.getByText('Nova stayed busy. Try again.')).toBeTruthy();
  expect(button('Try again').disabled).toBe(false);
  await wait(30_000);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(11);
});

it('scenario_nova_not_back_after_a_change_through_the_station', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  await start();
  await fireEvent.input(ssid(), { target: { value: 'Cafe' } });
  await fireEvent.input(password(), { target: { value: 'FreshSecret42' } });
  await fireEvent.submit(password().form!);
  await wait(55_000);
  expect(screen.queryByText(/not answered for 60 seconds/)).toBeNull();
  await wait(5000);
  expect(screen.getByText(/Nova has not answered for 60 seconds.*Cafe.*http:\/\/nova-a1b2c3\.local/)).toBeTruthy();
  expect(screen.queryByText(/did not apply|could not join/)).toBeNull();
  fake.ws.last.sendInfo(joined('Cafe', 1));
  await advance(0);
  expect(screen.getByText(/^Connected to Cafe/)).toBeTruthy();
  expect(screen.queryByText(/not answered for 60 seconds/)).toBeNull();
});

it('scenario_stored_network_joined_again_without_a_new_password', async () => {
  fake.http.on('POST', joinPath, json(202, { join: 1 }));
  await start();
  expect(ssid().value).toBe('home');
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(JSON.parse(fake.http.sent('POST', joinPath)[0]!.body!)).toEqual({ wifi_ssid: 'home' });
});

it('scenario_open_network_chosen', async () => {
  fake.http.on('POST', scan, json(200, { networks: [
    { ssid: 'Guest', rssi_dbm: -60, open: true }, { ssid: 'Maison', rssi_dbm: -50, open: false },
  ] })).on('POST', joinPath, json(202, { join: 1 }));
  await start();
  await fireEvent.click(button('Scan'));
  await advance(0);
  await fireEvent.click(button(/Maison/));
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(fake.http.sent('POST', joinPath)).toHaveLength(0);
  expect(screen.getByText('This network is secured. Enter its password.')).toBeTruthy();
  expect(password().getAttribute('aria-invalid')).toBe('true');
  await fireEvent.click(button(/Guest/));
  await fireEvent.submit(ssid().form!);
  await advance(0);
  expect(JSON.parse(fake.http.sent('POST', joinPath)[0]!.body!)).toEqual({ wifi_ssid: 'Guest', wifi_psk: '' });
});

it('shows invalid_field on the Wi-Fi password field and clears that password', async () => {
  fake.http.on('POST', joinPath, apiError(422, 'invalid_field', { field: 'wifi_psk' }));
  await start();
  await fireEvent.input(password(), { target: { value: 'short' } });
  await fireEvent.submit(password().form!);
  await advance(0);
  expect(password().value).toBe('');
  expect(password().getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText('Enter a valid Wi-Fi password.').id).toBe('wifi-join-error');
});

it('re-reads each revision, including a change during the read, and shows the stored network', async () => {
  const changed = { ...stored, hostname: 'new-host', wifi_ssid: 'updated' };
  await start({ reads: [
    json(200, stored), json(200, { ...stored, wifi_ssid: 'intermediate' }, 100), json(200, changed),
  ] });
  fake.ws.last.sendState(state(1));
  await advance(0);
  fake.ws.last.sendState(state(2));
  await advance(100);
  expect(fake.http.sent('GET', system)).toHaveLength(3);
  expect(ssid().value).toBe('updated');
  await fireEvent.input(ssid(), { target: { value: 'draft' } });
  expect(ssid().value).toBe('draft');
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
