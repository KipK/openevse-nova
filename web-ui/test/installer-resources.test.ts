import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, installFakeApi, json, stateFixture, type FakeApi, type Reply } from './fake';

const root = '/api/v1/installer/';
const limits = root + 'limits';
const system = root + 'system';
const reset = root + 'factory-reset';
const restart = root + 'restart';
const ap = root + 'ap-password';
const limit = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
const settings = {
  nominal_voltage_mv: 230000, hostname: 'nova-garage', extra_host_names: ['evse.example.org'],
  wifi_ssid: 'home', sntp_server: 'pool.ntp.org',
};
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  setLang('en');
  history.replaceState(null, '', '#installer');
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
function section(name: 'limits' | 'system' | 'energy' | 'actions') { return within(document.getElementById('installer-' + name)!); }
function maximum() { return screen.getByLabelText<HTMLInputElement>('Maximum current (A)'); }
function snapshot(revision = 0, name = 'charging') {
  const state = stateFixture(name);
  return { ...state, installer: { ...state.installer, limits_rev: revision, system_rev: revision } };
}
const set = (input: HTMLInputElement, value: string) => fireEvent.input(input, { target: { value } });
const writes = (method: string, path: string) => fake.http.sent(method, path);

async function start({ name = 'charging', reads = [json(200, limit)], stateReads = [] }: { name?: string; reads?: Reply[]; stateReads?: Reply[] } = {}) {
  const state = snapshot(0, name);
  fake.http.on('GET', '/api/v1/state', json(200, state), ...stateReads)
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', limits, ...reads);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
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
  await start();
  await open('Access point and restart');
  await open('Factory reset');
  const phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  const secret = section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true });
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

it('requires explicit confirmation and clears the access-point password, including after a 422', async () => {
  fake.http.on('PUT', ap, apiError(422, 'invalid_field', { field: 'ap_psk' }), json(200, { restart_required: true }));
  const consoles = spies();
  await start();
  await open('Access point and restart');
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
  await start({ name });
  await open('Access point and restart');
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
  expect(writes('GET', limits)).toHaveLength(0);
  await open('Installer maximum');
  expect(maximum().value).toBe('32');
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(writes('GET', limits)).toHaveLength(2);
  expect(maximum().value).toBe('24');
  expect(screen.queryByRole('button', { name: /refresh/i })).toBeNull();
});

it('scenario_value_edited_while_it_changes_on_the_unit', async () => {
  await start({ reads: [json(200, limit), json(200, { ...limit, max_current_ma: 24000 })] });
  await open('Installer maximum');
  await set(maximum(), '20');
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(maximum().value).toBe('20');
  expect(screen.getByText('Changed on the charger: 24')).toBeTruthy();
  await open('Use the charger’s value');
  expect(maximum().value).toBe('24');
});

it('scenario_reconnect_with_an_installer_page_open', async () => {
  await start({ reads: [json(200, limit), apiError(401, 'unauthorized')] });
  await open('Installer maximum');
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
  await open('Installer maximum');
  await set(maximum(), '32');
  expect(screen.getByText(/Vehicle presence is unknown.*60 seconds after the controller answers again/)).toBeTruthy();
  await fireEvent.submit(maximum().form!);
  expect(writes('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  await open('Save');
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
  await open('Installer maximum');
  await set(maximum(), '20');
  await open('Save');
  expect(screen.getByText('Stored. Nova will apply it when it resumes updating.')).toBeTruthy();
  expect(writes('GET', limits)).toHaveLength(2);
  expect(maximum().value).toBe('20');
  fake.ws.last.sendState(snapshot(1));
  await advance(1000);
  expect(screen.queryByText(/will apply it when/)).toBeNull();
  expect(writes('PUT', limits)).toHaveLength(1);
});

it('shows applied, not saved yet for an unsaved decrease', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, max_current_ma: 16000, saved: false }));
  await start();
  await open('Installer maximum');
  await set(maximum(), '16');
  await open('Save');
  expect(screen.getByText('Applied, not saved yet.')).toBeTruthy();
});

it('shows the 422 invalid_field on the maximum current field', async () => {
  fake.http.on('PUT', limits, apiError(422, 'invalid_field', { field: 'max_current_ma', min: 6000, max: 80000 }));
  await start();
  await open('Installer maximum');
  await set(maximum(), '20');
  await open('Save');
  expect(maximum().getAttribute('aria-invalid')).toBe('true');
  const feedback = document.getElementById(maximum().getAttribute('aria-describedby')!)!;
  expect(feedback.textContent).toBe('Enter a current between 6 and 80 A.');
});

it('validates D9 extra names and writes the latest system object with no Wi-Fi field', async () => {
  fake.http.on('GET', system, json(200, { ...settings, wifi_psk_set: true }),
    json(200, { ...settings, wifi_ssid: 'new network', wifi_psk_set: true }));
  fake.http.on('PUT', system, apiError(422, 'invalid_field', { field: 'extra_host_names' }), json(200, { restart_required: true }));
  await start();
  await open('System settings');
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
    await open('Save');
    expect(names.getAttribute('aria-invalid')).toBe('true');
    expect(writes('PUT', system)).toHaveLength(0);
  }
  const valid = ['garage', 'nova-garage.lan', '10.example.org', 'evse.example.org'];
  await fireEvent.input(names, { target: { value: valid.join('\n') } });
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  await open('Save');
  expect(names.getAttribute('aria-invalid')).toBe('true');
  expect(document.getElementById(names.getAttribute('aria-describedby')!.split(' ').at(-1)!)!.textContent).toMatch(/up to four/);
  const { wifi_ssid, ...fields } = settings;
  expect(JSON.parse(writes('PUT', system)[0]!.body!)).toEqual({ ...fields, extra_host_names: valid });
  await open('Save');
  expect(screen.getByText('Saved. Changes apply at the next restart.')).toBeTruthy();
});

it('returns to login with a specific notice if the factory reset password is refused', async () => {
  fake.http.on('POST', reset, apiError(401, 'wrong_pin'));
  await start();
  await open('Access point and restart');
  await open('Factory reset');
  await set(section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true }), 'badpassword');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await open('Erase settings and restart');
  expect(screen.getByText('Incorrect current password. Session ended. Log in again.')).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
});

it('requires a successful queued state read after a 504 before a factory reset can be explicitly retried', async () => {
  fake.http.on('POST', reset, apiError(504, 'outcome_unknown'), json(202, {}));
  await start({ stateReads: [apiError(503, 'busy'), json(200, snapshot(0, 'link_down'), 200)] });
  await open('Access point and restart');
  await open('Factory reset');
  let phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  let secret = section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  await set(phrase, 'factory-reset');
  await set(secret, 'ResetPass42');
  await open('Erase settings and restart');
  const written = () => writes('POST', reset).length;
  const read = () => writes('GET', '/api/v1/state').length;
  expect(written()).toBe(1);
  expect(read()).toBe(2);
  expect(screen.getByText(/Could not check charger state/)).toBeTruthy();
  await fireEvent.submit(phrase.form!);
  expect(written()).toBe(1);

  await open('Access point and restart');
  await open('Access point and restart');
  await open('Factory reset');
  phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  secret = section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  expect(read()).toBe(3);
  expect(phrase.disabled).toBe(true);
  await advance(200);
  expect(phrase.disabled).toBe(false);
  expect(written()).toBe(1);
  history.replaceState(null, '', '#charge');
  await fireEvent(window, new HashChangeEvent('hashchange'));
  expect(screen.getByText('Allowed maximum').closest('.allowed')!.textContent).toMatch(/\d+\s*A/);
  history.replaceState(null, '', '#installer');
  await fireEvent(window, new HashChangeEvent('hashchange'));
  await open('Access point and restart');
  await open('Factory reset');
  phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  secret = section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  await set(phrase, 'factory-reset');
  await set(secret, 'ResetPass42');
  await open('Erase settings and restart');
  expect(written()).toBe(2);
  expect(read()).toBe(3);
});

it('scenario_factory_reset_answered_after_20_s_is_accepted', async () => {
  fake.http.on('POST', reset, json(202, {}, 20_000));
  await start();
  await open('Access point and restart');
  await open('Factory reset');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await set(section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true }), 'ResetPass42');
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
  await start({ stateReads: [apiError(503, 'busy')] });
  await open('Access point and restart');
  await open('Factory reset');
  const phrase = screen.getByLabelText<HTMLInputElement>(/Type factory-reset/);
  await set(phrase, 'factory-reset');
  await set(section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true }), 'ResetPass42');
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
  expect(screen.getByText(/Could not check charger state/)).toBeTruthy();
  expect(phrase.disabled).toBe(true);
  expect(button('Erase settings and restart').disabled).toBe(true);
  await fireEvent.submit(phrase.form!);
  expect(writes('POST', reset)).toHaveLength(1);
});

it('limits a factory-reset lockout to that action and keeps the AP password field usable', async () => {
  fake.http.on('POST', reset, apiError(429, 'locked_out', { retry_after_s: 30 }));
  fake.http.on('PUT', ap, json(200, { restart_required: true }));
  await start();
  await open('Access point and restart');
  await open('Factory reset');
  await set(screen.getByLabelText<HTMLInputElement>(/Type factory-reset/), 'factory-reset');
  await set(section('actions').getByLabelText<HTMLInputElement>('Installer password', { exact: true }), 'ResetPass42');
  await open('Erase settings and restart');
  expect(screen.getByRole('timer').textContent).toContain('0:30');
  await open('Cancel');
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
  await open('Installer maximum');
  await set(maximum(), '20');
  await open('Save');
  expect(maximum().value).toBe('20');
  expect(screen.getByText('Stored. Nova will apply it when it resumes updating.')).toBeTruthy();
  expect(screen.getByText('Could not read the settings.')).toBeTruthy();
  expect(screen.queryByText('Applied, not saved yet.')).toBeNull();
  fake.ws.last.sendState(snapshot(1));
  await advance(0);
  expect(screen.queryByText(/will apply it when/)).toBeNull();
  expect(writes('PUT', limits)).toHaveLength(1);
});

it('scenario_system_form_carries_no_wi_fi_field', async () => {
  fake.http.on('GET', system, json(200, { ...settings, wifi_psk_set: true }))
    .on('PUT', system, json(200, { restart_required: true }));
  await start();
  await open('System settings');
  const host = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(host, { target: { value: 'nova-shed' } });
  await fireEvent.submit(host.form!);
  await advance(0);
  const body = JSON.parse(writes('PUT', system)[0]!.body!);
  expect(Object.keys(body).sort()).toEqual(['extra_host_names', 'hostname', 'nominal_voltage_mv', 'sntp_server']);
  expect(body).not.toHaveProperty('wifi_ssid');
  expect(body).not.toHaveProperty('wifi_psk');
});

it('scenario_system_saved_offers_restart_now', async () => {
  const stored = { ...settings, wifi_psk_set: true };
  fake.http.on('GET', system, json(200, stored)).on('PUT', system, json(200, { restart_required: true }))
    .on('POST', restart, json(202, {}));
  await start();
  await open('System settings');
  expect(screen.queryByRole('button', { name: 'Restart now' })).toBeNull();
  const host = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(host, { target: { value: 'nova-shed' } });
  await fireEvent.submit(host.form!);
  await advance(0);
  expect(screen.getByText(/Saved.*next restart/)).toBeTruthy();
  expect(writes('POST', restart)).toHaveLength(0);
  await open('Restart now');
  expect(writes('POST', restart)).toHaveLength(1);
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('scenario_installer_changes_the_phase_count sends phases 3 with the unchanged maximum', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, phases: 3 }));
  await start();
  await open('Installer maximum');
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Single-phase' }).checked).toBe(true);
  expect(screen.getByText(/limits stay per phase/)).toBeTruthy();
  await fireEvent.click(screen.getByRole('radio', { name: 'Three-phase' }));
  await open('Save');
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 32000, phases: 3 });
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Three-phase' }).checked).toBe(true);
});

it('scenario_defaulted_phase_count asks for a confirmation before saving', async () => {
  fake.http.on('PUT', limits, json(200, limit));
  // The installer record is unreadable: no maximum either, so this is a commissioning too.
  await start({ reads: [json(200, { ...limit, max_current_ma: null, phases_defaulted: true })] });
  await open('Installer maximum');
  expect(screen.getByText(/cannot read the saved limits/)).toBeTruthy();
  await set(maximum(), '32');
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm commissioning.' }));
  expect(button('Save').disabled).toBe(true);
  await fireEvent.submit(maximum().form!);
  expect(writes('PUT', limits)).toHaveLength(0);
  await fireEvent.click(screen.getByRole('checkbox', { name: 'I confirm the phase count.' }));
  await open('Save');
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 32000, phases: 1 });
});

it('regression: a stored three-phase unit shows Three-phase and saving the maximum keeps phases 3', async () => {
  fake.http.on('PUT', limits, json(200, { ...limit, phases: 3, max_current_ma: 24000 }));
  await start({ reads: [json(200, { ...limit, phases: 3 })] });
  await open('Installer maximum');
  expect(screen.getByRole<HTMLInputElement>('radio', { name: 'Three-phase' }).checked).toBe(true);
  await set(maximum(), '24');
  await open('Save');
  expect(JSON.parse(writes('PUT', limits)[0]!.body!)).toEqual({ max_current_ma: 24000, phases: 3 });
});

it('labels the nominal voltage as the voltage per phase', async () => {
  fake.http.on('GET', system, json(200, { ...settings, wifi_psk_set: true }));
  await start();
  await open('System settings');
  expect(screen.getByLabelText('Voltage per phase (V, line to neutral in three-phase)')).toBeTruthy();
});

it('explains a refusal before the image mark and an invalid phase count', async () => {
  fake.http.on('PUT', limits, apiError(409, 'image_not_confirmed'), apiError(422, 'invalid_field', { field: 'phases', allowed: [1, 3] }));
  await start();
  await open('Installer maximum');
  await fireEvent.click(screen.getByRole('radio', { name: 'Three-phase' }));
  await open('Save');
  expect(screen.getByText(/^Cannot save until this firmware is confirmed/)).toBeTruthy();
  await open('Save');
  expect(screen.getByText('The phase count must be single-phase or three-phase.')).toBeTruthy();
});

const energy = root + 'energy';
const meter = { total_wh: 0, import_allowed: true, controller_total_wh: 400000, import_wh: 1200000 };

async function openEnergy(read: Reply | Reply[] = json(200, meter)) {
  fake.http.on('GET', energy, ...(Array.isArray(read) ? read : [read]));
  await start();
  await open('Energy meter');
}

it('scenario_import_offered shows both totals and sends nothing before the confirmation', async () => {
  fake.http.on('POST', energy + '/import', json(200, { total_wh: 1200000 }));
  await openEnergy([json(200, meter), json(200, meter), json(200, { ...meter, total_wh: 1200000, import_allowed: false, controller_total_wh: 400000, import_wh: 1200000 })]);
  const page = section('energy');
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
  expect(section('energy').getByText(/meter reset allows an import/)).toBeTruthy();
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
  const page = section('energy');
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
    expect(section('energy').getByText(text)).toBeTruthy();
    await open('Retry');
    expect(writes('POST', energy + '/import')).toHaveLength(2);
    expect(section('energy').getByText('Meter updated.')).toBeTruthy();
  });

it('image_not_confirmed on the energy page says the meter is not available yet, not that a setting cannot be saved', async () => {
  fake.http.on('POST', energy + '/reset', apiError(409, 'image_not_confirmed'));
  await openEnergy([json(200, meter), json(200, meter)]);
  await open('Reset the meter');
  await open('Confirm: set the total to 0');
  expect(section('energy').getByText(/Not available until this firmware is confirmed/)).toBeTruthy();
  expect(screen.queryByText(/Cannot save until this firmware/)).toBeNull();
});

it('re-reads the energy resource when the import confirmation opens, and moves focus into the panel', async () => {
  await openEnergy([json(200, meter), json(200, { ...meter, controller_total_wh: 405000, import_wh: 1215000 })]);
  await open('Import the controller total');
  expect(writes('GET', energy)).toHaveLength(2);
  expect(section('energy').getByText('405 kWh')).toBeTruthy();
  expect(document.activeElement?.getAttribute('role')).toBe('group');
});

it('scenario_meter_reset sends nothing until the installer confirms the total goes to 0', async () => {
  fake.http.on('POST', energy + '/reset', json(200, { total_wh: 0 }));
  await openEnergy([json(200, { ...meter, total_wh: 1235000, import_allowed: false }), json(200, meter)]);
  await open('Reset the meter');
  expect(section('energy').getByText(/set to 0/)).toBeTruthy();
  expect(writes('POST', energy + '/reset')).toHaveLength(0);
  await open('Confirm: set the total to 0');
  expect(JSON.parse(writes('POST', energy + '/reset')[0]!.body!)).toEqual({ confirm: 'energy-reset' });
  expect(section('energy').getByRole('button', { name: 'Import the controller total' })).toBeTruthy();
});

it('scenario_installer_system_page_with_a_measured_voltage shows the measured value and the hint', async () => {
  fake.http.on('GET', system, json(200, { ...settings, wifi_psk_set: true }));
  await start();
  const state = snapshot(0);
  state.measurements.voltage_mv = { value: 236400, age_ms: 42000, stale: false };
  state.measurements.voltage_source = 'measured';
  fake.ws.last.sendState(state);
  await advance(0);
  await open('System settings');
  expect(screen.getByText('Measured voltage in use: 236 V')).toBeTruthy();
  const hint = screen.getByText(/Used only while no measured voltage arrives/);
  expect(hint.textContent).toContain('voltage of one phase at the charger');
  expect(screen.getByLabelText<HTMLInputElement>(/Voltage per phase/).getAttribute('aria-describedby')).toContain('voltage-help');
});

it('shows no measured voltage on the system page when the voltage is the configured one', async () => {
  fake.http.on('GET', system, json(200, { ...settings, wifi_psk_set: true }));
  await start();
  const state = snapshot(0);
  state.measurements.voltage_source = 'nominal';
  fake.ws.last.sendState(state);
  await advance(0);
  await open('System settings');
  expect(screen.queryByText(/Measured voltage in use/)).toBeNull();
  expect(screen.getByText(/Used only while no measured voltage arrives/)).toBeTruthy();
});
