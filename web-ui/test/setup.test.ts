import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { installFakeApi, json, setupInfoFixture, setupSystemFixture, stateFixture, type FakeApi } from './fake';

const claim = '/api/v1/auth/pin';
const login = '/api/v1/auth/login';
const apPassword = '/api/v1/installer/ap-password';
const limits = '/api/v1/installer/limits';
const system = '/api/v1/installer/system';
const restart = '/api/v1/installer/restart';
const info = setupInfoFixture();
const password = ' Nova42! ';
const token = '0123456789abcdef0123456789abcdef';
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
  fake.http.on('POST', login, json(200, { token }));
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
});

function state(name: string) { return stateFixture(name); }
function field(name: string) { return screen.getByLabelText<HTMLInputElement>(name, { exact: true }); }
function button(name: string) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
function heading(name: string) { return screen.getByRole('heading', { name, level: 1 }); }
function sent(method: string, path: string) { return fake.http.sent(method, path); }

async function start(name: string) {
  const app = render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(info);
  fake.ws.last.sendState(state(name));
  await advance(0);
  return app;
}

async function click(name: string) {
  await fireEvent.click(button(name));
  await advance(0);
}

async function logIn() {
  const input = field('Installer password');
  input.value = password;
  await fireEvent.submit(input.form!);
  expect(input.value).toBe('');
  await advance(0);
}

it('scenario_fresh_unit', async () => {
  const stored = setupSystemFixture();
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, json(200, {}, 100))
    .on('PUT', apPassword, json(200, { restart_required: true }))
    .on('GET', limits, json(200, { max_current_ma: null, saved: true, apply_pending: false }))
    .on('PUT', limits, json(200, { max_current_ma: 16000, saved: true, apply_pending: false }))
    .on('GET', system, json(200, stored))
    .on('PUT', system, json(200, { restart_required: true }))
    .on('POST', restart, json(202, {}));
  await start('unclaimed');
  expect(heading('Set up Nova')).toBeTruthy();
  expect(screen.getByText(info.hostname)).toBeTruthy();
  await click('Start setup');
  expect(heading('Installer password')).toBeTruthy();
  const credentials = [field('New password'), field('Confirm new password')];
  credentials.forEach(input => { input.value = password; });
  await fireEvent.submit(credentials[0]!.form!);
  expect(credentials.map(input => input.value)).toEqual(['', '']);
  expect(sent('POST', claim).map(request => request.body)).toEqual([JSON.stringify({ new_pin: password })]);
  expect(sent('POST', login)).toHaveLength(0);
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(100);
  expect(sent('POST', login).map(request => request.body)).toEqual([JSON.stringify({ pin: password })]);
  expect(heading('Access-point password')).toBeTruthy();
  const ap = field('New access-point password');
  await fireEvent.input(ap, { target: { value: 'AccessPoint42' } });
  await click('Confirm password change');
  expect(ap.value).toBe('');
  expect(sent('PUT', apPassword)[0]?.headers.authorization).toBe(`Bearer ${token}`);
  expect(heading('Installer maximum')).toBeTruthy();
  expect(screen.getByText(/Hardware maximum.* A/)).toBeTruthy();
  await fireEvent.input(field('Maximum current (A)'), { target: { value: '16' } });
  expect(button('Save').disabled).toBe(true);
  await fireEvent.submit(field('Maximum current (A)').form!);
  expect(sent('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  await click('Save');
  expect(JSON.parse(sent('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 16000 });
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(sent('GET', system)).toHaveLength(1);
  expect(sent('GET', system)[0]?.headers.authorization).toBe(`Bearer ${token}`);
  await fireEvent.input(field('Network name (SSID)'), { target: { value: 'Hidden network' } });
  const wifiPassword = field('Wi-Fi password');
  await fireEvent.input(wifiPassword, { target: { value: 'SecretWifi42' } });
  await click('Save');
  expect(wifiPassword.value).toBe('');
  const { wifi_psk_set, ...fields } = stored;
  expect(JSON.parse(sent('PUT', system)[0]!.body!)).toEqual({ ...fields, wifi_ssid: 'Hidden network', wifi_psk: 'SecretWifi42' });
  expect(heading('Ready to restart')).toBeTruthy();
  expect(screen.getByText(`http://${stored.hostname}.local`)).toBeTruthy();
  expect(screen.getByText(/return after 60 seconds/)).toBeTruthy();
  expect(sent('POST', restart)).toHaveLength(0);
  await click('Restart now');
  expect(sent('POST', restart)).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_reload_mid_setup', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('claimed_uncommissioned')), json(200, state('charging')))
    .on('GET', limits, json(200, { max_current_ma: null, saved: true, apply_pending: false }))
    .on('PUT', limits, json(200, { max_current_ma: 16000, saved: true, apply_pending: false }))
    .on('GET', system, json(200, setupSystemFixture()));
  const first = await start('claimed_uncommissioned');
  expect(heading('Continue setup')).toBeTruthy();
  await logIn();
  expect(heading('Installer maximum')).toBeTruthy();
  await fireEvent.input(field('Maximum current (A)'), { target: { value: '16' } });
  await fireEvent.click(screen.getByRole('checkbox'));
  await click('Save');
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  first.unmount();

  await start('charging');
  expect(sent('GET', system)).toHaveLength(1);
  await click('Continue setup');
  expect(heading('Continue setup')).toBeTruthy();
  await logIn();
  expect(sent('GET', system)).toHaveLength(2);
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(field('Network name (SSID)').value).toBe('');
  expect(sent('PUT', apPassword)).toHaveLength(0);
  expect(sent('GET', limits)).toHaveLength(1);
  expect(sent('PUT', system)).toHaveLength(0);
});

it('a claimed and commissioned unit with a stored SSID shows the normal UI', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('charging')))
    .on('GET', system, json(200, setupSystemFixture('Home')));
  await start('charging');
  expect(screen.getByRole('navigation')).toBeTruthy();
  expect(sent('GET', system)).toHaveLength(0);
  await click('Continue setup');
  await logIn();
  expect(sent('GET', system)).toHaveLength(1);
  expect(screen.getByRole('navigation')).toBeTruthy();
  expect(heading('Charging')).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Continue setup' })).toBeNull();
  expect(screen.queryByRole('heading', { name: 'Connect to Wi-Fi' })).toBeNull();
});
