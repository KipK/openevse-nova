import { cleanup, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { infoFixture, installFakeApi, json, stateFixture, type FakeApi } from './fake';

let fake: FakeApi;

beforeEach(async () => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')));
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('charging'));
  await tick();
});

afterEach(async () => {
  cleanup();
  await vi.advanceTimersByTimeAsync(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function navigate(hash: string) {
  history.replaceState(null, '', '#' + hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await tick();
}

function noExtraRequests() {
  expect(fake.http.requests.map(request => request.path)).toEqual(['/api/v1/state']);
  expect(fake.ws.sockets).toHaveLength(1);
  expect(fake.ws.last.sent).toEqual([]);
}

it('scenario_open_a_planned_section', async () => {
  const tabs = within(screen.getByRole('navigation')).getAllByRole('link');
  expect(tabs.map(tab => tab.getAttribute('href'))).toEqual(['#charge', '#history', '#settings']);
  for (const [hash, heading] of Object.entries({
    solar: 'Solar', shedding: 'Load shedding', mqtt: 'MQTT', home: 'Home Assistant', history: 'History',
  })) {
    await navigate('settings');
    expect(screen.getByRole('link', { name: heading }).getAttribute('href')).toBe('#' + hash);
    await navigate(hash);
    const main = within(screen.getByRole('main'));
    expect(main.getByRole('heading', { name: heading })).toBe(document.activeElement);
    expect(main.getByText('Planned for a later version.')).toBeTruthy();
    expect(main.queryByRole('button')).toBeNull();
    expect(main.queryByRole('combobox')).toBeNull();
    expect(main.queryByRole('slider')).toBeNull();
    expect(tabs[hash === 'history' ? 1 : 2].getAttribute('aria-current')).toBe('page');
  }
  noExtraRequests();
});

it('scenario_open_status', async () => {
  const info = infoFixture();
  fake.ws.last.sendInfo(info);
  await navigate('settings');
  expect(screen.getByRole('link', { name: 'Charger status' }).getAttribute('href')).toBe('#status');
  await navigate('status');
  for (const value of [info.hostname, info.device_id, info.firmware_version, info.build, info.controller.firmware,
    info.network.station.ssid, info.network.station.ipv4, '-61 dBm', 'Connected', 'Synchronized', '31.2 °C',
    '1,235 kWh', 'No warnings']) {
    expect(screen.getByText(value)).toBeTruthy();
  }
  expect(screen.queryByRole('button')).toBeNull();
  noExtraRequests();
});

it('scenario_network_changes_while_status_is_open', async () => {
  await navigate('status');
  const info = infoFixture();
  fake.ws.last.sendInfo(info);
  await tick();
  expect(screen.getByText('-61 dBm')).toBeTruthy();
  info.network.station.rssi_dbm = -78;
  info.network.access_point = { ssid: '<b>local</b>', clients: 3 };
  fake.ws.last.sendInfo(info);
  await tick();
  expect(screen.queryByText('-61 dBm')).toBeNull();
  expect(screen.getByText('-78 dBm')).toBeTruthy();
  expect(screen.getByText('<b>local</b>')).toBeTruthy();
  expect(screen.getByText('3')).toBeTruthy();
  info.network.station = null;
  info.controller = null;
  fake.ws.last.sendInfo(info);
  await tick();
  expect(screen.queryByText('-78 dBm')).toBeNull();
  expect(screen.queryByText('8.2.1')).toBeNull();
  expect(screen.getByText('<b>local</b>')).toBeTruthy();
  noExtraRequests();
});

it('reacts to clock, warning, link and stale measurement changes without polling', async () => {
  await navigate('status');
  const state = stateFixture('link_down');
  state.clock.state = 'unset';
  state.warnings = ['clock_jump', 'last_update_failed'];
  state.measurements.temperature_ddegc = { value: 315, age_ms: 30400, stale: true };
  state.measurements.lifetime_energy_wh = null;
  fake.ws.last.sendState(state);
  await tick();
  for (const value of ['Lost', 'Not set', 'Clock changed by over a minute', 'Update failed. Previous version running.', '31.5 °C']) {
    expect(screen.getByText(value)).toBeTruthy();
  }
  expect(screen.getByText('31.5 °C').closest('.old')?.textContent).toContain('0:30');
  expect(screen.queryByText('1,235 kWh')).toBeNull();
  fake.ws.last.sendState(stateFixture('stalled'));
  await tick();
  expect(screen.queryByText('31.5 °C')).toBeNull();
  expect(screen.queryByText('Connected')).toBeNull();
  await vi.advanceTimersByTimeAsync(6000);
  noExtraRequests();
});

it('shows only the last snapshot on losing the stream', async () => {
  await navigate('status');
  fake.ws.last.drop();
  await tick();
  expect(screen.getByText('31.2 °C').closest('.old')).toBeTruthy();
  expect(screen.getByText(/As of/i)).toBeTruthy();
  expect(document.querySelector('.good, .accent')).toBeNull();
  expect(fake.http.requests).toHaveLength(1);
});

it('renders stale readings separately and reports a late info message without refreshing', async () => {
  await navigate('status');
  const state = stateFixture('charging');
  state.measurements.temperature_ddegc = { value: 182, stale: true, age_ms: 71000 };
  fake.ws.last.sendState(state);
  await tick();
  expect(screen.getByText('18.2 °C').closest('.old')?.textContent).toContain('1:11');
  expect(screen.getByText('1,235 kWh').closest('.old')).toBeNull();
  const info = infoFixture();
  expect(screen.queryByText(info.device_id)).toBeNull();
  fake.ws.last.sendInfo(info);
  await tick();
  expect(screen.getByText(info.device_id)).toBeTruthy();
  noExtraRequests();
});

async function openDeveloper() {
  await navigate('settings');
  const details = screen.getByText('Developer').closest('details')!;
  details.open = true;
  details.dispatchEvent(new Event('toggle'));
  await tick();
  return within(details);
}

async function openConsole(developer: Awaited<ReturnType<typeof openDeveloper>>) {
  expect(fake.ws.last.sentFrames).toEqual([]);
  const dialog = document.querySelector<HTMLDialogElement>('dialog')!;
  dialog.showModal = () => { dialog.open = true; };
  dialog.close = () => { dialog.open = false; };
  developer.getByRole('button', { name: 'Open console' }).click();
  await tick();
  return within(screen.getByRole('dialog', { name: 'Console' }));
}

it('scenario_developer_zone_without_a_session', async () => {
  const developer = await openDeveloper();
  const info = { ...infoFixture(), flash_erases: { nvs: 12, otadata: 0, app: 4, other: 2 } };
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(stateFixture('link_down'));
  const log = await openConsole(developer);
  const line = '<img src=x onerror=alert(1)>';
  fake.ws.last.sendConsole(line);
  await tick();
  for (const text of [info.build, 'Settings 12', 'OTA state 0', 'App slots 4', 'Other 2']) {
    expect(developer.getByText(text)).toBeTruthy();
  }
  expect(log.getByText(line)).toBeTruthy();
  expect(log.getByText('Controller commands are locked without an installer session.')).toBeTruthy();
  expect(log.queryByRole('img')).toBeNull();
  fake.ws.last.sendInfo({ ...info, build: 'new-build' });
  await tick();
  expect(developer.getByText('new-build')).toBeTruthy();
  expect(developer.queryByText(info.build)).toBeNull();
});

it('scenario_console_without_polling', async () => {
  const developer = await openDeveloper();
  const log = await openConsole(developer);
  const boot = 'abba1234';
  const original = fake.ws.last;
  expect(original.sentFrames).toEqual([{ console: {} }]);
  original.sendConsole('First line', { boot, next: 42 });
  await tick();
  expect(log.getByText('First line')).toBeTruthy();
  for (let i = 0; i < 12; i++) {
    await vi.advanceTimersByTimeAsync(5000);
    if (i === 6) {
      original.drop();
      fake.ws.last.accept();
      expect(fake.ws.last.sentFrames).toEqual([{ console: { after: 42, boot } }]);
    }
    fake.ws.last.sendState(stateFixture('charging'));
  }
  expect(fake.ws.sockets).toHaveLength(2);
  history.replaceState(null, '', '#settings');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await tick();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(fake.ws.last.sentFrames.at(-1)).toEqual({ console: null });
  expect(fake.http.requests.map(request => request.path)).toEqual(['/api/v1/state']);
});
