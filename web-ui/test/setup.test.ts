import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { navigation } from '../src/lib/portal';
import { setLang } from '../src/lib/i18n.svelte';
import { answerFixture, apiError, installFakeApi, json, networkError, networkInfo, setupInfoFixture, stubHostname, setupSystemFixture, stateFixture, type FakeApi, type Reply } from './fake';

const claim = '/api/v1/auth/pin';
const login = '/api/v1/auth/login';
const apPassword = '/api/v1/installer/ap-password';
const limits = '/api/v1/installer/limits';
const controller = '/api/v1/installer/controller';
const system = '/api/v1/installer/system';
const restart = '/api/v1/installer/restart';
const finishLabel = 'Finish: switch off the setup network and open Nova on my network';
const joinPath = '/api/v1/installer/wifi-join';
const info = setupInfoFixture();
const password = ' Nova42! ';
const token = '0123456789abcdef0123456789abcdef';
const advance = vi.advanceTimersByTimeAsync;
const emptyLimits = { max_current_ma: null, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
const storedLimits = { ...emptyLimits, max_current_ma: 16000 };
const takeover = 'Someone else may have claimed this charger.';
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
  fake.http.on('GET', controller, json(200, { ...answerFixture(controller), hardware_max_current_ma: { value: 32000, changeable: false } }));
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

function state(name: string) { return stateFixture(name); }
function joinedInfo(ssid: string, join: number) {
  return networkInfo({ station: { ssid, ipv4: '192.168.1.50', rssi_dbm: -50 }, join: { join, state: 'joined' } }, info);
}
function field(name: string) { return screen.getByLabelText<HTMLInputElement>(name, { exact: true }); }
function button(name: string) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
function heading(name: string) { return screen.getByRole('heading', { name, level: 1 }); }
function sent(method: string, path: string) { return fake.http.sent(method, path); }

async function start(name: string, loginReply: Reply = json(200, { token })) {
  fake.http.on('POST', login, loginReply);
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

async function beginClaim() {
  await click('Start setup');
  expect(heading('Installer password')).toBeTruthy();
  const credentials = [field('New password'), field('Confirm new password')];
  credentials.forEach(input => { input.value = password; });
  await fireEvent.submit(credentials[0]!.form!);
  expect(credentials.map(input => input.value)).toEqual(['', '']);
}

/** Position 0 is 6 A, then one per ampere. */
const circuit = () => screen.getByRole<HTMLInputElement>('slider', { name: 'Maximum current of the circuit' });

it('scenario_fresh_unit', async () => {
  const stored = setupSystemFixture();
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, json(200, {}, 100))
    .on('PUT', apPassword, json(200, { restart_required: true }))
    .on('GET', limits, json(200, emptyLimits))
    .on('PUT', limits, json(200, storedLimits))
    .on('GET', system, json(200, stored))
    .on('POST', joinPath, json(202, { join: 1 }))
    .on('POST', restart, json(202, {}));
  await start('unclaimed');
  expect(heading('Set up Nova')).toBeTruthy();
  expect(screen.getByText(info.hostname)).toBeTruthy();
  await beginClaim();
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
  await fireEvent.input(circuit(), { target: { value: '10' } });
  // scenario_commissioning_step: single-phase is preselected and three-phase can be chosen.
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Single-phase' }).checked).toBe(true);
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Three-phase' }).checked).toBe(false);
  expect(screen.getByText(/every phase of the charger with a balanced load.*per phase/)).toBeTruthy();
  expect(button('Save').disabled).toBe(true);
  await fireEvent.submit(circuit().form!);
  expect(sent('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  await click('Save');
  expect(JSON.parse(sent('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 16000, phases: 1 });
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(sent('GET', system)).toHaveLength(1);
  expect(sent('GET', system)[0]?.headers.authorization).toBe(`Bearer ${token}`);
  await fireEvent.input(field('Network name (SSID)'), { target: { value: 'Hidden network' } });
  const wifiPassword = field('Wi-Fi password');
  await fireEvent.input(wifiPassword, { target: { value: 'SecretWifi42' } });
  await click('Connect');
  expect(wifiPassword.value).toBe('');
  expect(JSON.parse(sent('POST', joinPath)[0]!.body!)).toEqual({ wifi_ssid: 'Hidden network', wifi_psk: 'SecretWifi42' });
  expect(sent('PUT', system)).toHaveLength(0);
  expect(screen.getByText('Connecting…')).toBeTruthy();
  fake.ws.last.sendInfo(joinedInfo('Hidden network', 1));
  await advance(0);
  // The end page shows the station address and the name before any restart is sent.
  expect(heading('Nova is on your network')).toBeTruthy();
  expect(screen.getByText('http://192.168.1.50/')).toBeTruthy();
  expect(screen.getByText(`http://${info.hostname}.local`)).toBeTruthy();
  expect(sent('POST', restart)).toHaveLength(0);
  expect(screen.queryByRole('link', { name: 'Open in browser' })).toBeNull();
  expect(screen.getByText(/The Wi-Fi change is already done.*within 5 minutes/)).toBeTruthy();
  await click(finishLabel);
  expect(sent('POST', restart)).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_reload_mid_setup', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('claimed_uncommissioned')), json(200, state('charging')))
    .on('GET', limits, json(200, emptyLimits))
    .on('PUT', limits, json(200, storedLimits))
    .on('GET', system, json(200, setupSystemFixture()));
  const first = await start('claimed_uncommissioned');
  expect(heading('Continue setup')).toBeTruthy();
  await logIn();
  expect(heading('Installer maximum')).toBeTruthy();
  await fireEvent.input(circuit(), { target: { value: '10' } });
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

it('scenario_reload_mid_setup_with_a_live_session', async () => {
  sessionStorage.setItem('nova.session', token);
  fake.http.on('GET', '/api/v1/state', json(200, state('charging'))).on('GET', system, json(200, setupSystemFixture()));
  await start('charging');
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(sent('POST', login)).toHaveLength(0);
  expect(screen.queryByRole('button', { name: 'Lock' })).toBeNull();
});

it('scenario_wifi_step_skipped', async () => {
  sessionStorage.setItem('nova.session', token);
  fake.http.on('GET', '/api/v1/state', json(200, state('charging'))).on('GET', system, json(200, setupSystemFixture()))
    .on('POST', '/api/v1/auth/logout', json(200, {})).on('POST', login, json(200, { token }));
  await start('charging');
  await click('Skip this step');
  expect(screen.getByRole('navigation')).toBeTruthy();
  expect(screen.getByRole('button', { name: 'Pause' })).toBeTruthy();
  // Locked, the normal pages stay. The setup comes back only when it is asked for.
  await click('Lock');
  expect(screen.getByRole('navigation')).toBeTruthy();
  await click('Continue setup');
  await logIn();
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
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

it('scenario_someone_claimed_first', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, apiError(409, 'pin_already_set'));
  await start('unclaimed', json(401, { error: { code: 'wrong_pin' } }, 200));
  await beginClaim();
  await advance(0);
  expect(JSON.parse(sent('POST', login)[0]!.body!)).toEqual({ pin: password });
  expect(screen.queryByText(takeover)).toBeNull();
  await advance(200);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  expect(screen.getByText(/connect Nova to a computer by USB, erase its flash memory/i)).toBeTruthy();
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(6000);
  expect(heading('Continue setup')).toBeTruthy();
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  expect(sent('POST', claim)).toHaveLength(1);
  expect(sent('POST', login)).toHaveLength(1);
  expect(sent('PUT', limits)).toHaveLength(0);
});

it('continues setup when the same password works after pin_already_set', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, apiError(409, 'pin_already_set'));
  await start('unclaimed');
  await beginClaim();
  await advance(0);
  expect(sent('POST', claim)).toHaveLength(1);
  expect(sent('POST', login).map(request => request.body)).toEqual([JSON.stringify({ pin: password })]);
  expect(heading('Access-point password')).toBeTruthy();
  expect(screen.queryByText(takeover)).toBeNull();
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(0);
  expect(heading('Access-point password')).toBeTruthy();
  expect(screen.queryByText(takeover)).toBeNull();
});

it('warns when the first claim answers 401 and the snapshot reports claimed', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, apiError(401, 'unauthorized'));
  await start('unclaimed');
  await beginClaim();
  await advance(0);
  expect(screen.queryByText(takeover)).toBeNull();
  expect(sent('POST', login)).toHaveLength(0);
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(0);
  expect(heading('Continue setup')).toBeTruthy();
  expect(screen.getByRole('alert').textContent).toContain(takeover);
});

it('warns when setup login answers 401 on a claimed unit', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('claimed_uncommissioned')));
  await start('claimed_uncommissioned', apiError(401, 'wrong_pin'));
  await logIn();
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  expect(sent('POST', claim)).toHaveLength(0);
  expect(sent('POST', login)).toHaveLength(1);
});

it('scenario_takeover_warning_survives_a_lockout_and_a_network_error', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, apiError(409, 'pin_already_set'))
    .on('POST', login, apiError(401, 'wrong_pin'), apiError(429, 'locked_out', { retry_after_s: 25 }), networkError(),
      json(200, { token }))
    .on('GET', system, json(200, setupSystemFixture('home')));
  await start('unclaimed');
  await beginClaim();
  await advance(0);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(0);
  expect(heading('Continue setup')).toBeTruthy();
  await logIn();
  expect(sent('POST', login)).toHaveLength(2);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  for (let i = 0; i < 3; i++) {
    await advance(10_000);
    fake.ws.last.sendState(state('claimed_uncommissioned'));
  }
  await logIn();
  expect(sent('POST', login)).toHaveLength(3);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  // The other party also commissioned: the warning must not give way to the normal UI.
  expect(state('charging').installer).toMatchObject({ pin_status: 'claimed', commissioned: true });
  fake.ws.last.sendState(state('charging'));
  await advance(0);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  await logIn();
  expect(sent('POST', login)).toHaveLength(4);
  expect(screen.queryByText(takeover)).toBeNull();
});

it.each([
  ['a_lockout', apiError(429, 'locked_out', { retry_after_s: 25 })],
  ['a_network_error', networkError()],
] as const)('scenario_takeover_warning_after_a_claim_401_survives_%s', async (_, refusal) => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, apiError(401, 'unauthorized'))
    .on('POST', login, refusal, json(200, { token }))
    .on('GET', limits, json(200, emptyLimits));
  await start('unclaimed');
  await beginClaim();
  await advance(0);
  fake.ws.last.sendState(state('claimed_uncommissioned'));
  await advance(0);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  await logIn();
  expect(sent('POST', login)).toHaveLength(1);
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  for (let i = 0; i < 3; i++) {
    await advance(10_000);
    fake.ws.last.sendState(state('claimed_uncommissioned'));
  }
  expect(screen.getByRole('alert').textContent).toContain(takeover);
  await logIn();
  expect(sent('POST', login)).toHaveLength(2);
  expect(screen.queryByText(takeover)).toBeNull();
});

it('shows a lost first-claim outcome without automatically retrying or attempting login', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('unclaimed')))
    .on('POST', claim, networkError());
  await start('unclaimed');
  await beginClaim();
  await advance(6000);
  expect(screen.getByText(/The response was lost/)).toBeTruthy();
  expect(screen.queryByText(takeover)).toBeNull();
  expect(sent('POST', claim)).toHaveLength(1);
  expect(sent('POST', login)).toHaveLength(0);
});

async function openCommissioning(name: string, result: Reply, ...rereads: Reply[]) {
  fake.http.on('GET', '/api/v1/state', json(200, state(name)))
    .on('GET', limits, json(200, emptyLimits), ...rereads)
    .on('PUT', limits, result);
  await start(name);
  await logIn();
  expect(heading('Installer maximum')).toBeTruthy();
  const maximum = circuit();
  await fireEvent.input(maximum, { target: { value: '10' } });
  return maximum;
}

it('scenario_vehicle_plugged_during_setup', async () => {
  fake.http.on('GET', system, json(200, setupSystemFixture()));
  const maximum = await openCommissioning('claimed_uncommissioned', json(200, storedLimits));
  const warning = screen.getByText(/A vehicle is plugged in.*60 seconds/);
  const confirm = screen.getByRole('checkbox', { name: 'I confirm commissioning.' });
  expect(warning.getAttribute('data-warning')).toBe('vehicle');
  expect(warning.compareDocumentPosition(confirm) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  expect(button('Save').disabled).toBe(true);
  await fireEvent.submit(maximum.form!);
  expect(sent('PUT', limits)).toHaveLength(0);
  await fireEvent.click(confirm);
  await click('Save');
  expect(sent('PUT', limits)).toHaveLength(1);
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
});

it('shows unknown vehicle presence and confirms storage during a controller link loss', async () => {
  const name = 'claimed_uncommissioned_link_down';
  expect(state(name).vehicle_connected).toBe(true);
  const maximum = await openCommissioning(name, json(200, storedLimits));
  const warning = screen.getByText(/Vehicle presence is unknown.*60 seconds after the controller answers again/);
  const confirm = screen.getByRole('checkbox', { name: 'I confirm commissioning.' });
  expect(warning.hasAttribute('data-warning')).toBe(false);
  expect(warning.compareDocumentPosition(confirm) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
  await fireEvent.submit(maximum.form!);
  expect(sent('PUT', limits)).toHaveLength(0);
  await fireEvent.click(confirm);
  await click('Save');
  expect(screen.getByText(/Saved.*will use this maximum when it answers again/)).toBeTruthy();
  expect(heading('Installer maximum')).toBeTruthy();
  expect(maximum.disabled).toBe(true);
  expect(button('Continue').disabled).toBe(false);
  expect(sent('PUT', limits)).toHaveLength(1);
});

it('scenario_first_commissioning: starts at 6 A, and a move takes the confirmation back', async () => {
  fake.http.on('GET', '/api/v1/state', json(200, state('claimed_uncommissioned')))
    .on('GET', limits, json(200, emptyLimits)).on('PUT', limits, json(200, storedLimits));
  await start('claimed_uncommissioned');
  await logIn();
  expect(circuit().getAttribute('aria-valuetext')).toBe('6 A');
  // scenario_circuit_slider: up to the hardware maximum of the charger, 32 A here.
  expect(circuit().max).toBe(String(32 - 6));
  expect(button('Save').disabled).toBe(true);
  const confirm = screen.getByRole<HTMLInputElement>('checkbox', { name: 'I confirm commissioning.' });
  await fireEvent.click(confirm);
  await fireEvent.input(circuit(), { target: { value: '10' } });
  expect([confirm.checked, button('Save').disabled]).toEqual([false, true]);
  await fireEvent.submit(circuit().form!);
  expect(sent('PUT', limits)).toHaveLength(0);
});

it('scenario_commissioning_warning_changes_after_confirmation', async () => {
  fake.http.on('GET', system, json(200, setupSystemFixture()));
  const maximum = await openCommissioning('claimed_uncommissioned', json(200, storedLimits));
  const confirm = () => screen.getByRole<HTMLInputElement>('checkbox', { name: 'I confirm commissioning.' });
  const unplugged = state('claimed_uncommissioned');
  unplugged.vehicle_connected = false;
  for (const [next, wording] of [
    [state('claimed_uncommissioned_link_down'), /Vehicle presence is unknown/],
    [unplugged, /^If a vehicle is plugged in/],
    [state('claimed_uncommissioned'), /A vehicle is plugged in/],
  ] as const) {
    await fireEvent.click(confirm());
    expect(confirm().checked).toBe(true);
    fake.ws.last.sendState(next);
    await advance(0);
    expect(screen.getByText(wording)).toBeTruthy();
    expect(confirm().checked).toBe(false);
    expect(button('Save').disabled).toBe(true);
    await fireEvent.submit(maximum.form!);
    expect(sent('PUT', limits)).toHaveLength(0);
  }
  await fireEvent.click(confirm());
  await click('Save');
  expect(sent('PUT', limits)).toHaveLength(1);
});

it('reports a stored but pending maximum and re-reads without retrying its PUT', async () => {
  await openCommissioning('claimed_uncommissioned', apiError(504, 'stored_apply_pending'),
    json(200, { ...storedLimits, apply_pending: true }));
  await fireEvent.click(screen.getByRole('checkbox'));
  await click('Save');
  await advance(6000);
  expect(heading('Installer maximum')).toBeTruthy();
  expect(screen.getByText(/Stored. Nova will apply it when it resumes updating/)).toBeTruthy();
  expect(sent('GET', limits)).toHaveLength(2);
  expect(sent('PUT', limits)).toHaveLength(1);
});

async function toWifiStep() {
  fake.http.on('GET', '/api/v1/state', json(200, state('charging')))
    .on('GET', system, json(200, setupSystemFixture()))
    .on('POST', joinPath, json(202, { join: 1 }));
  await start('charging');
  await click('Continue setup');
  await logIn();
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  await fireEvent.input(field('Network name (SSID)'), { target: { value: 'Hidden network' } });
  await fireEvent.input(field('Wi-Fi password'), { target: { value: 'SecretWifi42' } });
  await click('Connect');
}

it('scenario_wrong_wi_fi_password_during_setup', async () => {
  await toWifiStep();
  fake.ws.last.sendInfo(networkInfo({ join: { join: 1, state: 'failed', reason: 'wrong_password' } }, info));
  await advance(0);
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(screen.getByText('The Wi-Fi password was refused. Enter it again.')).toBeTruthy();
  expect(field('Network name (SSID)').value).toBe('Hidden network');
  expect(field('Wi-Fi password').value).toBe('');
  expect(button('Try again').disabled).toBe(false);
  expect(sent('PUT', system)).toHaveLength(0);
});

it('scenario_nova_gone_after_a_join_on_the_access_point', async () => {
  await toWifiStep();
  await advance(60_000);
  expect(screen.getByText(/Nova has not answered for 60 seconds.*Hidden network.*http:\/\/nova-a1b2c3\.local/)).toBeTruthy();
  expect(heading('Connect to Wi-Fi')).toBeTruthy();
  expect(screen.queryByText(/did not apply|could not join|refused/)).toBeNull();
});

it('scenario_browser_opened_after_the_join', async () => {
  stubHostname('192.168.4.1', vi);
  fake.http.on('GET', '/api/v1/info', json(200, info))
    .on('GET', '/api/v1/state', json(200, state('charging')))
    .on('GET', system, json(200, setupSystemFixture('Hidden network')))
    .on('POST', restart, json(202, {}));
  const app = render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(joinedInfo('Hidden network', 1));
  fake.ws.last.sendState(state('charging'));
  await advance(0);
  expect(heading('Nova is on your network')).toBeTruthy();
  expect(screen.getByText('http://192.168.1.50/')).toBeTruthy();
  expect(screen.queryByLabelText('Installer password')).toBeNull();
  await click(finishLabel);
  expect(sent('POST', restart)).toHaveLength(0);
  expect(screen.getByText('Enter the installer password to restart Nova.')).toBeTruthy();
  fake.http.on('POST', login, json(200, { token }));
  await logIn();
  await advance(0);
  expect(sent('POST', restart)).toHaveLength(1);
  app.unmount();
});

describe('following Nova to its new address', () => {
  const home = 'http://192.168.1.50/';

  async function restartNova(...checks: Reply[]) {
    fake.http.on('GET', '/', ...checks);
    await toWifiStep();
    fake.ws.last.sendInfo(joinedInfo('Hidden network', 1));
    await advance(0);
    fake.http.on('POST', restart, json(202, {}));
    await click(finishLabel);
    expect(sent('POST', restart)).toHaveLength(1);
  }

  it('scenario_back_on_the_home_network (I12: navigates only after an answer)', async () => {
    const go = vi.spyOn(navigation, 'go').mockImplementation(() => {});
    const check = vi.spyOn(globalThis, 'fetch');
    await restartNova(networkError(), networkError(), json(200));
    await advance(2500);
    expect(sent('GET', '/')).toHaveLength(0);
    await advance(1000);
    expect(sent('GET', '/')).toHaveLength(1);
    await advance(2000);
    expect(sent('GET', '/')).toHaveLength(2);
    expect(go).not.toHaveBeenCalled();
    await advance(2000);
    expect(sent('GET', '/')).toHaveLength(3);
    expect(go).toHaveBeenCalledExactlyOnceWith(home);
    expect(check).toHaveBeenCalledWith(home, expect.objectContaining({ mode: 'no-cors', cache: 'no-store' }));
    await advance(10_000);
    expect(go).toHaveBeenCalledTimes(1);
  });

  it('does not follow an answer that comes before any failed check, until 20 s', async () => {
    const go = vi.spyOn(navigation, 'go').mockImplementation(() => {});
    await restartNova(json(200));
    await advance(15_000);
    expect(sent('GET', '/').length).toBeGreaterThan(3);
    expect(go).not.toHaveBeenCalled();
    await advance(6000);
    expect(go).toHaveBeenCalledExactlyOnceWith(home);
  });

  it('scenario_phone_does_not_return_to_the_home_network', async () => {
    const go = vi.spyOn(navigation, 'go').mockImplementation(() => {});
    await restartNova(networkError());
    await advance(55_000);
    expect(screen.queryByText(/Nova has not answered yet/)).toBeNull();
    await advance(5000);
    expect(screen.getByText(/Nova has not answered yet.*Hidden network.*nova-a1b2c3.*http:\/\/192\.168\.1\.50\/.*http:\/\/nova-a1b2c3\.local/)).toBeTruthy();
    const checks = sent('GET', '/').length;
    await advance(4000);
    expect(sent('GET', '/').length).toBeGreaterThan(checks);
    expect(go).not.toHaveBeenCalled();
  });
});

it('commissioning with Three-phase sends phases 3', async () => {
  fake.http.on('GET', system, json(200, setupSystemFixture()));
  await openCommissioning('claimed_uncommissioned', json(200, { ...storedLimits, phases: 3 }));
  await fireEvent.click(screen.getByRole('radio', { name: 'Three-phase' }));
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  await click('Save');
  expect(JSON.parse(sent('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 16000, phases: 3 });
});
