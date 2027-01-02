import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { answerFixture, apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Reply } from './fake';

const root = '/api/v1/installer/';
const limits = root + 'limits';
const system = root + 'system';
const voltage = root + 'voltage';
const hostNames = root + 'host-names';
const reset = root + 'factory-reset';
const restart = root + 'restart';
const ap = root + 'ap-password';
const limit = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
const settings = {
  hostname: 'nova-garage',
  wifi_ssid: 'home', sntp_server: 'pool.ntp.org',
};
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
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

function button(name: string | RegExp) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
async function go(page: string) {
  history.replaceState(null, '', '#' + page);
  await fireEvent(window, new HashChangeEvent('hashchange'));
  await advance(0);
}
function secretField() { return document.getElementById('action-secret') as HTMLInputElement; }
async function save(field: HTMLElement) {
  await fireEvent.click(within(field.closest('form')!).getByRole('button', { name: /^Save/ }));
  await advance(0);
}
/** The slider of the circuit: position 0 is 6 A, then one per ampere. */
function maximum() { return screen.getByRole<HTMLInputElement>('slider', { name: 'Maximum current of the circuit' }); }
const shown = () => maximum().getAttribute('aria-valuetext');
const choose = (amps: number) => fireEvent.input(maximum(), { target: { value: String(amps - 6) } });
function snapshot(revision = 0, name = 'charging') {
  const state = stateFixture(name);
  return { ...state, installer: { ...state.installer, limits_rev: revision, system_rev: revision } };
}
const set = (input: HTMLInputElement, value: string) => fireEvent.input(input, { target: { value } });
const writes = (method: string, path: string) => fake.http.sent(method, path);

async function start({ page = 'electrical', name = 'charging', reads = [json(200, limit)], stateReads = [] }:
  { page?: string; name?: string; reads?: Reply[]; stateReads?: Reply[] } = {}) {
  const state = snapshot(0, name);
  fake.http.on('GET', '/api/v1/state', json(200, state), ...stateReads)
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', limits, ...reads)
    .on('GET', root + 'controller', json(200, answerFixture(root + 'controller')))
    .on('GET', root + 'controller/display', json(200, answerFixture(root + 'controller/display')))
    .on('GET', root + 'controller/calibration', json(200, answerFixture(root + 'controller/calibration')))
    .on('GET', voltage, json(200, { nominal_voltage_mv: 230000 }))
    .on('GET', system, json(200, { ...settings, wifi_psk_set: true }))
    .on('GET', hostNames, json(200, { extra_host_names: ['evse.example.org'] }));
  history.replaceState(null, '', '#' + page);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
  fake.ws.last.sendInfo(infoFixture());
  await advance(0);
  const pin = screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  await set(pin, 'testlogin');
  await fireEvent.submit(pin.form!);
  await advance(0);
}

async function open(name: string) {
  await fireEvent.click(button(name));
  await advance(0);
}

function checkSecret(secret: string, consoles: ReturnType<typeof spies>) {
  expect(location.href).not.toContain(secret);
  expect(fake.http.requests.map(request => request.path).join()).not.toContain(secret);
  expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain(secret);
  expect(JSON.stringify(consoles.flatMap(spy => spy.mock.calls))).not.toContain(secret);
  expect(document.documentElement.outerHTML).not.toContain(secret);
  expect(Array.from(document.querySelectorAll('input'), input => input.value)).not.toContain(secret);
}

function spies() {
  return (['log', 'info', 'warn', 'error', 'debug'] as const).map(method => vi.spyOn(console, method));
}

it('scenario_factory_reset', async () => {
  fake.http.on('POST', reset, json(202, {}, 200));
  const consoles = spies();
  await start({ page: 'firmware' });
  await open('Factory reset');
  const phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  const secret = secretField();
  const confirm = button('Erase settings and restart');
  await set(phrase, 'factory-reset');
  await fireEvent.submit(phrase.form!);
  expect(confirm.disabled).toBe(true);
  await set(secret, 'ResetPass42');
  for (const invalid of ['Factory-reset', 'factory-reset ', ' factory-reset', '']) {
    await set(phrase, invalid);
    await fireEvent.submit(phrase.form!);
    expect(confirm.disabled).toBe(true);
  }
  expect(writes('POST', reset)).toHaveLength(0);
  await set(phrase, 'factory-reset');
  expect(confirm.disabled).toBe(false);
  await fireEvent.click(confirm);
  expect(secret.value).toBe('');
  checkSecret('ResetPass42', consoles);
  expect(JSON.parse(writes('POST', reset)[0]!.body!)).toEqual({ confirm: 'factory-reset', current_pin: 'ResetPass42' });
  await advance(200);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('shows and hides the access-point password, and hides it again after a submit', async () => {
  fake.http.on('PUT', ap, apiError(422, 'invalid_field', { field: 'ap_psk' }));
  await start({ page: 'network' });
  await open('Change access-point password');
  await fireEvent.click(button('Show New access-point password'));
  expect(secretField().type).toBe('text');
  await fireEvent.click(button('Hide New access-point password'));
  expect(secretField().type).toBe('password');
  await fireEvent.click(button('Show New access-point password'));
  await set(secretField(), 'private');
  await fireEvent.click(button('Confirm password change'));
  await advance(0);
  expect(secretField().type).toBe('password');
});

it('requires explicit confirmation and clears the access-point password, including after a 422', async () => {
  fake.http.on('PUT', ap, apiError(422, 'invalid_field', { field: 'ap_psk' }), json(200, { restart_required: true }));
  const consoles = spies();
  await start({ page: 'network' });
  await open('Change access-point password');
  expect(writes('PUT', ap)).toHaveLength(0);
  const input = screen.getByLabelText<HTMLInputElement>('New access-point password');
  await set(input, 'private');
  expect(writes('PUT', ap)).toHaveLength(0);
  await fireEvent.click(button('Confirm password change'));
  expect(input.value).toBe('');
  await advance(0);
  expect(input.getAttribute('aria-invalid')).toBe('true');
  expect(screen.getByText('Use 8 to 63 printable ASCII characters.')).toBeTruthy();
  await set(input, 'APnewPassword42');
  await fireEvent.click(button('Confirm password change'));
  expect(input.value).toBe('');
  checkSecret('APnewPassword42', consoles);
  expect(writes('PUT', ap)).toHaveLength(2);
  expect(JSON.parse(writes('PUT', ap)[1]!.body!)).toEqual({ ap_psk: 'APnewPassword42' });
});

it.each(['link_down', 'stalled'])('requires restart confirmation with %s', async name => {
  fake.http.on('POST', restart, json(202, {}));
  await start({ page: 'network', name });
  await open('Restart Nova');
  expect(writes('POST', restart)).toHaveLength(0);
  await open('Cancel');
  expect(writes('POST', restart)).toHaveLength(0);
  await open('Restart Nova');
  await open('Confirm restart');
  expect(writes('POST', restart)).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_limits_changed_by_another_installer', async () => {
  await start({ reads: [json(200, limit), json(200, { ...limit, max_current_ma: 24000 })] });
  expect(shown()).toBe('32 A');
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(writes('GET', limits)).toHaveLength(2);
  expect(shown()).toBe('24 A');
  expect(screen.queryByRole('button', { name: /refresh/i })).toBeNull();
});

it('scenario_value_edited_while_it_changes_on_the_unit', async () => {
  await start({ reads: [json(200, limit), json(200, { ...limit, max_current_ma: 24000 })] });
  await choose(20);
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(shown()).toBe('20 A');
  expect(screen.getByText('Changed on the charger: 24 A')).toBeTruthy();
  await open('Use the charger’s value');
  expect(shown()).toBe('24 A');
});

it('scenario_reconnect_with_an_installer_page_open', async () => {
  await start({ reads: [json(200, limit), apiError(401, 'unauthorized')] });
  const first = fake.ws.last;
  first.drop();
  await advance(1500);
  expect(fake.ws.last).not.toBe(first);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot());
  await advance(0);
  expect(writes('GET', limits)).toHaveLength(2);
  expect(screen.getByText('Session ended. Log in again.')).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
});

it('scenario_commissioning_during_a_link_loss', async () => {
  fake.http.on('PUT', limits, json(200, limit));
  await start({ name: 'link_down', reads: [json(200, { ...limit, max_current_ma: null })] });
  await choose(32);
  expect(screen.getByText(/Vehicle presence is unknown.*60 seconds after the controller answers again/)).toBeTruthy();
  await fireEvent.submit(maximum().form!);
  expect(writes('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  await save(maximum());
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 32000, phases: 1 });
  expect(screen.getByText(/Saved.*will use this maximum when it answers again/)).toBeTruthy();
  history.replaceState(null, '', '#charge');
  await fireEvent(window, new HashChangeEvent('hashchange'));
  expect(screen.queryByText('Allowed maximum')).toBeNull();
  expect(document.querySelector('.hero')?.textContent).not.toMatch(/\d+\s*A/);
});

it('scenario_installer_maximum_stored_during_a_stall', async () => {
  fake.http.on('PUT', limits, apiError(504, 'stored_apply_pending'));
  const pending = { ...limit, max_current_ma: 20000, apply_pending: true };
  await start({ name: 'stalled', reads: [json(200, limit), json(200, pending), json(200, { ...pending, apply_pending: false })] });
  await choose(20);
  await save(maximum());
  expect(screen.getByText('Stored. Nova will apply it when it resumes updating.')).toBeTruthy();
  expect(writes('GET', limits)).toHaveLength(2);
  expect(shown()).toBe('20 A');
  fake.ws.last.sendState(snapshot(1));
  await advance(1000);
  expect(screen.queryByText(/will apply it when/)).toBeNull();
  expect(writes('PUT', limits)).toHaveLength(1);
});

it('shows applied, not saved yet for an unsaved decrease', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, max_current_ma: 16000, saved: false }));
  await start();
  await choose(16);
  await save(maximum());
  expect(screen.getByText('Applied, not saved yet.')).toBeTruthy();
});

it('says the bounds after a 422 on the maximum current', async () => {
  fake.http.on('PUT', limits, apiError(422, 'invalid_field', { field: 'max_current_ma', min: 6000, max: 80000 }));
  await start();
  await choose(20);
  await save(maximum());
  expect(screen.getByText('Choose a current between 6 and 80 A.')).toBeTruthy();
});

it('validates D9 extra names and writes them alone on their own route', async () => {
  fake.http.on('PUT', hostNames, apiError(422, 'invalid_field', { field: 'extra_host_names' }), json(200, { restart_required: true }));
  await start({ page: 'network' });
  const names = screen.getByLabelText<HTMLTextAreaElement>('Extra host names');
  expect(names.value).toBe('evse.example.org');
  expect(screen.getByText(/Only add names you control/)).toBeTruthy();
  expect(screen.getByText(/nova-garage\.lan/)).toBeTruthy();
  expect(screen.getByText(/reverse proxy.*authentication/)).toBeTruthy();
  for (const invalid of [
    '*.lan', 'Bad.lan', 'sub.localhost.localdomain', 'sub.localhost4', 'localhost6',
    'ip6-localhost', 'sub.ip6-loopback', 'a.local', 'local', '192.168.1.1', 'a..lan',
    '-a.lan', 'a-.lan', 'a.lan.', 'a.123', 'name with space', 'a'.repeat(64), 'a'.repeat(60) + '.long',
    'a\nb\nc\nd\ne',
  ]) {
    await fireEvent.input(names, { target: { value: invalid } });
    await save(names);
    expect(names.getAttribute('aria-invalid')).toBe('true');
    expect(writes('PUT', hostNames)).toHaveLength(0);
  }
  const valid = ['garage', 'nova-garage.lan', '10.example.org', 'evse.example.org'];
  await fireEvent.input(names, { target: { value: valid.join('\n') } });
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  await save(names);
  expect(names.getAttribute('aria-invalid')).toBe('true');
  expect(document.getElementById(names.getAttribute('aria-describedby')!.split(' ').at(-1)!)!.textContent).toMatch(/Up to four/);
  expect(JSON.parse(writes('PUT', hostNames)[0]!.body!)).toEqual({ extra_host_names: valid });
  await save(names);
  expect(screen.getByText('Saved. Changes apply at the next restart.')).toBeTruthy();
});

it('returns to login with a specific notice if the factory reset password is refused', async () => {
  fake.http.on('POST', reset, apiError(401, 'wrong_pin'));
  await start({ page: 'firmware' });
  await open('Factory reset');
  await set(secretField(), 'badpassword');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await open('Erase settings and restart');
  expect(screen.getByText('Incorrect current password. Session ended. Log in again.')).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
});

it('requires a successful queued state read after a 504 before a factory reset can be explicitly retried', async () => {
  fake.http.on('POST', reset, apiError(504, 'outcome_unknown'), json(202, {}));
  await start({ page: 'firmware', stateReads: [apiError(503, 'busy'), json(200, snapshot(0, 'link_down'), 200)] });
  await open('Factory reset');
  let phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  let secret = secretField();
  await set(phrase, 'factory-reset');
  await set(secret, 'ResetPass42');
  await open('Erase settings and restart');
  const written = () => writes('POST', reset).length;
  const read = () => writes('GET', '/api/v1/state').length;
  expect(written()).toBe(1);
  expect(read()).toBe(2);
  expect(screen.getByText(/Could not check the charger/)).toBeTruthy();
  await fireEvent.submit(phrase.form!);
  expect(written()).toBe(1);

  await open('Cancel');
  await open('Factory reset');
  phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  secret = secretField();
  expect(read()).toBe(3);
  expect(phrase.disabled).toBe(true);
  await advance(200);
  expect(phrase.disabled).toBe(false);
  expect(written()).toBe(1);
  history.replaceState(null, '', '#charge');
  await fireEvent(window, new HashChangeEvent('hashchange'));
  expect(screen.getByText('Allowed maximum').closest('.allowed')!.textContent).toMatch(/\d+\s*A/);
  await go('firmware');
  await open('Factory reset');
  phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  secret = secretField();
  await set(phrase, 'factory-reset');
  await set(secret, 'ResetPass42');
  await open('Erase settings and restart');
  expect(written()).toBe(2);
  expect(read()).toBe(3);
});

it('scenario_factory_reset_answered_after_20_s_is_accepted', async () => {
  fake.http.on('POST', reset, json(202, {}, 20_000));
  await start({ page: 'firmware' });
  await open('Factory reset');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await set(secretField(), 'ResetPass42');
  await open('Erase settings and restart');
  for (let i = 0; i < 2; i++) {
    await advance(10_000);
    fake.ws.last.sendState(snapshot());
  }
  await advance(0);
  expect(writes('POST', reset)).toHaveLength(1);
  expect(writes('GET', '/api/v1/state')).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_factory_reset_without_an_answer_requires_a_state_read', async () => {
  fake.http.on('POST', reset, { kind: 'silence' });
  await start({ page: 'firmware', stateReads: [apiError(503, 'busy')] });
  await open('Factory reset');
  const phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  await set(phrase, 'factory-reset');
  await set(secretField(), 'ResetPass42');
  await open('Erase settings and restart');
  for (let i = 0; i < 2; i++) {
    await advance(10_000);
    fake.ws.last.sendState(snapshot());
  }
  await advance(4_999);
  expect(writes('GET', '/api/v1/state')).toHaveLength(1);
  await advance(1);
  expect(writes('POST', reset)).toHaveLength(1);
  expect(writes('GET', '/api/v1/state')).toHaveLength(2);
  expect(screen.getByText(/Could not check the charger/)).toBeTruthy();
  expect(phrase.disabled).toBe(true);
  expect(button('Erase settings and restart').disabled).toBe(true);
  await fireEvent.submit(phrase.form!);
  expect(writes('POST', reset)).toHaveLength(1);
});

it('limits a factory-reset lockout to that action and keeps the AP password field usable', async () => {
  fake.http.on('POST', reset, apiError(429, 'locked_out', { retry_after_s: 30 }));
  fake.http.on('PUT', ap, json(200, { restart_required: true }));
  await start({ page: 'firmware' });
  await open('Factory reset');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await set(secretField(), 'ResetPass42');
  await open('Erase settings and restart');
  expect(screen.getByRole('timer').textContent).toContain('0:30');
  await open('Cancel');
  await go('network');
  await open('Change access-point password');
  const input = screen.getByLabelText<HTMLInputElement>('New access-point password');
  expect(input.disabled).toBe(false);
  expect(screen.queryByRole('timer')).toBeNull();
  await set(input, 'APnewPassword42');
  await open('Confirm password change');
  expect(writes('PUT', ap)).toHaveLength(1);
});

it('keeps the stored maximum and pending state when its follow-up GET fails', async () => {
  const pending = { ...limit, max_current_ma: 20000, apply_pending: true };
  fake.http.on('PUT', limits, apiError(504, 'stored_apply_pending'));
  await start({ name: 'stalled', reads: [
    json(200, { ...limit, saved: false }), apiError(503, 'busy'), json(200, { ...pending, apply_pending: false }),
  ] });
  await choose(20);
  await save(maximum());
  expect(shown()).toBe('20 A');
  expect(screen.getByText('Stored. Nova will apply it when it resumes updating.')).toBeTruthy();
  expect(screen.getByText('Could not read the settings.')).toBeTruthy();
  expect(screen.queryByText('Applied, not saved yet.')).toBeNull();
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(screen.queryByText(/will apply it when/)).toBeNull();
  expect(writes('PUT', limits)).toHaveLength(1);
});

it('scenario_system_form_carries_no_wi_fi_field', async () => {
  fake.http.on('PUT', system, json(200, { restart_required: true }));
  await start({ page: 'network' });
  const host = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(host, { target: { value: 'nova-shed' } });
  await fireEvent.submit(host.form!);
  await advance(0);
  const body = JSON.parse(writes('PUT', system)[0]!.body!);
  expect(Object.keys(body).sort()).toEqual(['hostname', 'sntp_server']);
  expect(body).not.toHaveProperty('wifi_ssid');
  expect(body).not.toHaveProperty('wifi_psk');
});

it('scenario_system_saved_offers_restart_now', async () => {
  fake.http.on('PUT', system, json(200, { restart_required: true }))
    .on('POST', restart, json(202, {}));
  await start({ page: 'network' });
  expect(screen.queryByRole('button', { name: 'Restart now' })).toBeNull();
  const host = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(host, { target: { value: 'nova-shed' } });
  await fireEvent.submit(host.form!);
  await advance(0);
  expect(screen.getByText(/Saved.*next restart/)).toBeTruthy();
  expect(writes('POST', restart)).toHaveLength(0);
  await open('Restart Nova');
  await open('Confirm restart');
  expect(writes('POST', restart)).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_installer_changes_the_phase_count sends phases 3 with the unchanged maximum', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, phases: 3 }));
  await start();
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Single-phase' }).checked).toBe(true);
  expect(screen.getByText(/limits stay per phase/)).toBeTruthy();
  await fireEvent.click(screen.getByRole('radio', { name: 'Three-phase' }));
  await save(maximum());
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 32000, phases: 3 });
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Three-phase' }).checked).toBe(true);
});

it('scenario_defaulted_phase_count asks for a confirmation before saving', async () => {
  fake.http.on('PUT', limits, json(200, limit));
  // The installer record is unreadable: no maximum either, so this is a commissioning too.
  await start({ reads: [json(200, { ...limit, max_current_ma: null, phases_defaulted: true })] });
  expect(screen.getByText(/cannot read the saved limits/)).toBeTruthy();
  await choose(32);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  expect(within(maximum().form!).getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);
  await fireEvent.submit(maximum().form!);
  expect(writes('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm the phase count.' }));
  await save(maximum());
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 32000, phases: 1 });
});

it('regression: a stored three-phase unit shows Three-phase and saving the maximum keeps phases 3', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, phases: 3, max_current_ma: 24000 }));
  await start({ reads: [json(200, { ...limit, phases: 3 })] });
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Three-phase' }).checked).toBe(true);
  await choose(24);
  await save(maximum());
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 24000, phases: 3 });
});

it('labels the nominal voltage as the voltage per phase', async () => {
  await start();
  expect(screen.getByLabelText('Voltage per phase (V, line to neutral in three-phase)')).toBeTruthy();
});

it('explains a refusal before the image mark and an invalid phase count', async () => {
  fake.http.on('PUT', limits, apiError(409, 'image_not_confirmed'), apiError(422, 'invalid_field', { field: 'phases', allowed: [1, 3] }));
  await start();
  await fireEvent.click(screen.getByRole('radio', { name: 'Three-phase' }));
  await save(maximum());
  expect(screen.getByText(/^Not possible until this firmware is confirmed/)).toBeTruthy();
  await save(maximum());
  expect(screen.getByText('The phase count must be single-phase or three-phase.')).toBeTruthy();
});

const energy = root + 'energy';
const meter = { total_wh: 0, import_allowed: true, controller_total_wh: 400000, import_wh: 1200000 };

async function openEnergy(read: Reply | Reply[] = json(200, meter)) {
  fake.http.on('GET', energy, ...(Array.isArray(read) ? read : [read]));
  await start({ page: 'energy' });
}

it('scenario_import_offered shows both totals and sends nothing before the confirmation', async () => {
  fake.http.on('POST', energy + '/import', json(200, { total_wh: 1200000 }));
  await openEnergy([json(200, meter), json(200, meter), json(200, { ...meter, total_wh: 1200000, import_allowed: false, controller_total_wh: 400000, import_wh: 1200000 })]);
  const page = within(screen.getByRole('main'));
  expect(page.getByText('0 kWh')).toBeTruthy();
  await open('Import the controller total');
  expect(page.getByText('400 kWh')).toBeTruthy();
  expect(page.getByText('1,200 kWh')).toBeTruthy();
  expect(writes('POST', energy + '/import')).toHaveLength(0);
  await open('Confirm import');
  expect(JSON.parse(writes('POST', energy + '/import')[0]!.body!)).toEqual({ controller_total_wh: 400000 });
  expect(page.getByText(/already imported.*meter reset allows an import/)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Import the controller total' })).toBeNull();
});

it('scenario_import_done: import unavailable when not allowed, or when the controller total is unreadable', async () => {
  await openEnergy(json(200, { ...meter, import_allowed: false }));
  expect(screen.queryByRole('button', { name: 'Import the controller total' })).toBeNull();
  expect(within(screen.getByRole('main')).getByText(/meter reset allows an import/)).toBeTruthy();
});

it('does not offer an import when the controller total is null', async () => {
  await openEnergy(json(200, { ...meter, controller_total_wh: null, import_wh: null }));
  expect(screen.queryByRole('button', { name: 'Import the controller total' })).toBeNull();
  expect(button('Read again')).toBeTruthy();
});

it('scenario_controller_total_changed re-reads and asks for the confirmation again with the new values', async () => {
  fake.http.on('POST', energy + '/import', apiError(409, 'controller_total_changed'));
  await openEnergy([json(200, meter), json(200, meter), json(200, { ...meter, controller_total_wh: 410000, import_wh: 1230000 })]);
  await open('Import the controller total');
  await open('Confirm import');
  expect(writes('GET', energy)).toHaveLength(3);
  const page = within(screen.getByRole('main'));
  expect(page.getByText(/controller total changed/)).toBeTruthy();
  expect(page.getByText('410 kWh')).toBeTruthy();
  expect(page.getByText('1,230 kWh')).toBeTruthy();
  expect(button('Confirm import')).toBeTruthy();
});

it.each([['session_changing', 409, /vehicle connection is changing/], ['busy', 503, /still reading the controller/]] as const)(
  'treats %s as retryable, not final', async (code, status, text) => {
    fake.http.on('POST', energy + '/import', apiError(status, code), json(200, { total_wh: 1200000 }));
    await openEnergy([json(200, meter), json(200, meter), json(200, meter), json(200, { ...meter, import_allowed: false })]);
    await open('Import the controller total');
    await open('Confirm import');
    expect(within(screen.getByRole('main')).getByText(text)).toBeTruthy();
    await open('Retry');
    expect(writes('POST', energy + '/import')).toHaveLength(2);
    expect(within(screen.getByRole('main')).getByText('Meter updated.')).toBeTruthy();
  });

it('image_not_confirmed on the energy page says once that it is not possible yet', async () => {
  fake.http.on('POST', energy + '/reset', apiError(409, 'image_not_confirmed'));
  await openEnergy([json(200, meter), json(200, meter)]);
  await open('Reset the meter');
  await open('Confirm: set the total to 0');
  expect(within(screen.getByRole('main')).getByText(/Not possible until this firmware is confirmed/)).toBeTruthy();
});

it('re-reads the energy resource when the import confirmation opens, and moves focus into the panel', async () => {
  await openEnergy([json(200, meter), json(200, { ...meter, controller_total_wh: 405000, import_wh: 1215000 })]);
  await open('Import the controller total');
  expect(writes('GET', energy)).toHaveLength(2);
  expect(within(screen.getByRole('main')).getByText('405 kWh')).toBeTruthy();
  expect(document.activeElement?.getAttribute('role')).toBe('group');
});

it('scenario_meter_reset sends nothing until the installer confirms the total goes to 0', async () => {
  fake.http.on('POST', energy + '/reset', json(200, { total_wh: 0 }));
  await openEnergy([json(200, { ...meter, total_wh: 1235000, import_allowed: false }), json(200, meter)]);
  await open('Reset the meter');
  expect(within(screen.getByRole('main')).getByText(/set to 0/)).toBeTruthy();
  expect(writes('POST', energy + '/reset')).toHaveLength(0);
  await open('Confirm: set the total to 0');
  expect(JSON.parse(writes('POST', energy + '/reset')[0]!.body!)).toEqual({ confirm: 'energy-reset' });
  expect(within(screen.getByRole('main')).getByRole('button', { name: 'Import the controller total' })).toBeTruthy();
});

it('scenario_installer_system_page_with_a_measured_voltage shows the measured value and the hint', async () => {
  await start();
  const state = snapshot(0);
  state.measurements.voltage_mv = { value: 236400, age_ms: 42000, stale: false };
  state.measurements.voltage_source = 'measured';
  fake.ws.last.sendState(state);
  await advance(0);
  expect(screen.getByText('Measured voltage in use: 236 V')).toBeTruthy();
  const hint = screen.getByText(/Used only while no measured voltage arrives/);
  expect(hint.textContent).toContain('One phase at the charger');
  expect(screen.getByLabelText<HTMLInputElement>(/Voltage per phase/, { selector: 'input' }).getAttribute('aria-describedby')).toContain('voltage-help');
});

it('shows no measured voltage on the system page when the voltage is the configured one', async () => {
  await start();
  const state = snapshot(0);
  state.measurements.voltage_source = 'nominal';
  fake.ws.last.sendState(state);
  await advance(0);
  expect(screen.queryByText(/Measured voltage in use/)).toBeNull();
  expect(screen.getByText(/Used only while no measured voltage arrives/)).toBeTruthy();
});
