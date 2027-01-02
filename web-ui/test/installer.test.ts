import { cleanup, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, infoFixture, installFakeApi, json, networkError, silence, stateFixture, text, type FakeApi, answerFixture } from './fake';

const login = '/api/v1/auth/login';
const change = '/api/v1/auth/pin';
const logout = '/api/v1/auth/logout';
const token = '0123456789abcdef0123456789abcdef';
const credentials = { token, idle_timeout_s: 600, expires_in_s: 3600 };
const session = json(200, credentials);
const current = '  4819 ';
const next = 'Pin x!92';
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  history.replaceState(null, '', '#access');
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

async function start(fixture = 'charging') {
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture(fixture)))
    .on('GET', '/api/v1/installer/host-names', json(200, { extra_host_names: [] }));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture(fixture));
  await tick();
}

async function go(hash: string) {
  history.replaceState(null, '', '#' + hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await tick();
}

// The login and password forms: the Access page holds other fields.
function fields() { return Array.from(document.querySelectorAll<HTMLInputElement>('.credentials input')); }
function button(name: string) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
function posts(path: string) { return fake.http.sent('POST', path); }

function submit(...values: string[]) {
  const inputs = fields();
  expect(inputs).toHaveLength(values.length);
  inputs.forEach((input, i) => { input.value = values[i]!; });
  const form = inputs[0]!.form!;
  expect(form.method).toBe('post');
  expect(form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))).toBe(false);
  return inputs;
}

async function unlock(label = 'Lock') {
  fake.http.on('POST', login, session);
  submit(current);
  await advance(0);
  expect(button(label)).toBeTruthy();
}

it('scenario_lockout', async () => {
  fake.http.on('POST', login, apiError(429, 'locked_out', { retry_after_s: 30 }), session);
  await start();
  submit(current);
  await advance(0);
  expect(screen.getByRole('timer').textContent).toContain('0:30');
  expect(fields()[0]!.disabled).toBe(true);
  expect(button('Unlock').disabled).toBe(true);
  await go('settings');
  for (let i = 0; i < 3; i++) {
    await advance(9000);
    fake.ws.last.sendState(stateFixture('charging'));
  }
  await go('access');
  expect(screen.getByRole('timer').textContent).toContain('0:03');
  await advance(3000);
  expect(screen.queryByRole('timer')).toBeNull();
  expect(button('Unlock').disabled).toBe(false);
  expect(posts(login)).toHaveLength(1);
});

it('scenario_recovery_required', async () => {
  await start('recovery_required');
  expect(screen.getByText(/Erase the charger.*button.*USB/)).toBeTruthy();
  expect(document.querySelector('form')).toBeNull();
});

it('never offers an installer login as a first claim', async () => {
  await start('unclaimed');
  expect(screen.getByRole('heading', { name: 'Set up Nova' })).toBeTruthy();
  expect(fields()).toHaveLength(0);
  expect(posts(change)).toHaveLength(0);
});

it('observes a server recovery refusal before the next snapshot', async () => {
  fake.http.on('POST', login, apiError(409, 'recovery_required'));
  await start();
  submit(current);
  await advance(0);
  expect(screen.getByText(/Erase the charger.*button.*USB/)).toBeTruthy();
  expect(fields()).toHaveLength(0);
});

it('scenario_token_never_persisted: nothing is left after Lock', async () => {
  const log: string[] = [];
  for (const method of ['log', 'info', 'warn', 'error', 'debug'] as const) {
    vi.spyOn(console, method).mockImplementation((...args) => void log.push(args.map(String).join(' ')));
  }
  fake.http.on('POST', logout, json(200, {}));
  await start();
  await unlock();
  await go('settings');
  await go('access');
  expect(posts(login)[0]!.body).toBe(JSON.stringify({ pin: current }));
  button('Lock').click();
  await advance(0);
  expect(posts(logout)[0]!.headers.authorization).toBe('Bearer ' + token);
  expect(button('Unlock')).toBeTruthy();
  const surface = [document.body.innerHTML, document.cookie, location.href, JSON.stringify(localStorage),
    JSON.stringify(sessionStorage), ...log].join(' ');
  for (const secret of [token, current]) expect(surface).not.toContain(secret);
});

it('clears all credential fields immediately and locks after a successful change', async () => {
  fake.http.on('POST', login, json(200, credentials, 200))
    .on('POST', change, json(200, {}, 200));
  await start();
  const pin = submit(current);
  expect(pin[0]!.value).toBe('');
  await advance(200);
  const old = submit(current, next, next);
  expect(old.map(field => field.value)).toEqual(['', '', '']);
  expect(posts(change)[0]!.headers.authorization).toBe('Bearer ' + token);
  expect(JSON.parse(posts(change)[0]!.body!)).toEqual({ current_pin: current, new_pin: next });
  await advance(200);
  expect(screen.getByText(/Password changed/)).toBeTruthy();
  expect(button('Unlock')).toBeTruthy();
  expect(posts(login)).toHaveLength(1);
});

it('shows and hides the password, and hides it again after a submit', async () => {
  fake.http.on('POST', login, apiError(401, 'wrong_pin'));
  await start();
  const field = () => fields()[0]!;
  button('Show Installer password').click();
  await tick();
  expect(field().type).toBe('text');
  button('Hide Installer password').click();
  await tick();
  expect(field().type).toBe('password');
  button('Show Installer password').click();
  submit(current);
  await advance(200);
  expect(field().type).toBe('password');
});

it('checks new PIN format and repetition before sending, then handles a 422', async () => {
  fake.http.on('POST', change, apiError(422, 'invalid_field', { field: 'new_pin' }));
  await start();
  await unlock();
  submit(current, 'é123456', 'é123456');
  await tick();
  expect(fields()[1]!.getAttribute('aria-invalid')).toBe('true');
  submit(current, next, 'another');
  await tick();
  expect(screen.getByText(/do not match/)).toBeTruthy();
  expect(posts(change)).toHaveLength(0);
  submit(current, next, next);
  await advance(0);
  expect(fields()[1]!.getAttribute('aria-invalid')).toBe('true');
  expect(button('Lock')).toBeTruthy();
  expect(posts(change)).toHaveLength(1);
});

it.each(['unauthorized', 'wrong_pin'])('returns to login after installer 401 %s', async code => {
  fake.http.on('POST', change, apiError(401, code));
  await start();
  await unlock();
  submit(current, next, next);
  await advance(0);
  expect(screen.getByText(/Session ended/)).toBeTruthy();
  expect(button('Unlock')).toBeTruthy();
  expect(fields()[0]!.value).toBe('');
});

it('a proxy login at the password form is neither a wrong password nor an ended session', async () => {
  fake.http.on('POST', login, text(401, 'log in'));
  await start();
  submit(current);
  await advance(0);
  expect(screen.getByText('Request failed. Please try again later.')).toBeTruthy();
  expect(screen.queryByText(/Incorrect password|Session ended/)).toBeNull();
});

it('lost PIN change answer requires manual login with either PIN and warns about lockout', async () => {
  fake.http.on('POST', change, networkError());
  await start();
  await unlock();
  submit(current, next, next);
  await advance(1);
  expect(screen.getByText(/old or the new password.*lockout/)).toBeTruthy();
  expect(fields().map(field => field.value)).toEqual(['']);
  await go('charge');
  await go('access');
  expect(button('Unlock')).toBeTruthy();
  expect(posts(login)).toHaveLength(1);
  expect(posts(change)).toHaveLength(1);
  submit(next);
  await advance(0);
  expect(posts(login)[1]!.headers.authorization).toBeUndefined();
  expect(posts(login)[1]!.body).toBe(JSON.stringify({ pin: next }));
});

it.each([networkError(), silence()])('losing a logout response locks locally and reports the 10 minute limit ($kind)', async reply => {
  fake.http.on('POST', logout, reply);
  await start();
  await unlock();
  button('Lock').click();
  await advance(8000);
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(7000);
  expect(screen.getByText(/10 minutes at the latest/)).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
  expect(posts(logout)).toHaveLength(1);
});

it('shows a foreign host and keeps login available through controller trouble only', async () => {
  await start('link_down');
  const info = infoFixture();
  fake.ws.last.sendInfo(info);
  await tick();
  expect(screen.getByText(location.host)).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
  fake.ws.last.sendInfo({ ...info, hostname: location.hostname });
  fake.ws.last.sendState(stateFixture('stalled'));
  await tick();
  expect(screen.queryByText(location.host)).toBeNull();
  expect(button('Unlock').disabled).toBe(false);
  fake.ws.last.drop();
  await tick();
  expect(button('Unlock').disabled).toBe(true);
});

it.each(['', 'abc12', 'x'.repeat(33), 'abcdé1', 'a\tbcd1', 'abcd\x7f1'])(
  'rejects invalid login input locally without spending a login attempt (%j)', async value => {
    await start();
    submit(value);
    await tick();
    expect(screen.getByText(/6 to 32 printable ASCII/)).toBeTruthy();
    expect(fields()[0]!.getAttribute('aria-invalid')).toBe('true');
    expect(document.activeElement).toBe(fields()[0]);
    expect(posts(login)).toHaveLength(0);
  },
);

it('checks current and confirmation fields without trimming or sending an invalid change', async () => {
  await start();
  await unlock();
  submit('short', next, next);
  await tick();
  expect(fields()[0]!.getAttribute('aria-invalid')).toBe('true');
  submit(current, next, next + ' ');
  await tick();
  expect(screen.getByText(/do not match/)).toBeTruthy();
  expect(fields()[2]!.getAttribute('aria-invalid')).toBe('true');
  expect(posts(change)).toHaveLength(0);
});

it('uses the owner’s password wording in French for login, change and validation', async () => {
  setLang('fr');
  await start();
  expect(screen.getByLabelText('Mot de passe installateur').tagName).toBe('INPUT');
  await unlock('Verrouiller');
  expect(screen.getByLabelText('Mot de passe actuel').tagName).toBe('INPUT');
  expect(button('Modifier le mot de passe')).toBeTruthy();
  submit(current, 'abcdefé', 'abcdefé');
  await tick();
  expect(document.querySelector('.credentials [role=status]')!.textContent).toContain('6 à 32 caractères ASCII imprimables');
  expect(document.body.textContent).not.toMatch(/\bPIN\b/i);
});

it('scenario_reload_keeps_the_session', async () => {
  sessionStorage.setItem('nova.session', token);
  fake.http.on('POST', logout, json(200, {}));
  await start();
  expect(button('Lock')).toBeTruthy();
  expect(posts(login)).toHaveLength(0);
  button('Lock').click();
  await advance(0);
  expect(posts(logout)[0]!.headers.authorization).toBe('Bearer ' + token);
  expect(button('Unlock')).toBeTruthy();
  expect(sessionStorage.length).toBe(0);
});

it('scenario_reload_after_the_session_ended', async () => {
  sessionStorage.setItem('nova.session', token);
  fake.http.on('GET', '/api/v1/installer/limits', apiError(401, 'unauthorized'));
  await start();
  await go('electrical');
  await advance(0);
  expect(screen.getByText('Session ended. Log in again.')).toBeTruthy();
  expect(button('Unlock')).toBeTruthy();
  expect(sessionStorage.length).toBe(0);
});

it.each(['unclaimed', 'recovery_required'])('scenario_reload_on_a_unit_that_was_erased: %s drops the kept session', async (status) => {
  sessionStorage.setItem('nova.session', token);
  await start(status);
  expect(sessionStorage.length).toBe(0);
  expect(screen.queryByRole('button', { name: 'Lock' })).toBeNull();
});

it('scenario_lock_from_any_page', async () => {
  sessionStorage.setItem('nova.session', token);
  fake.http.on('POST', logout, json(200, {}));
  fake.http.on('GET', '/api/v1/history', json(200, answerFixture('/api/v1/history')));
  for (const name of ['system', 'measurements', 'shedding', 'solar']) fake.http.on('GET', '/api/v1/installer/' + name, apiError(503, 'busy'));
  await start();
  fake.ws.last.sendInfo(infoFixture());
  for (const page of ['charge', 'history', 'settings', 'status', 'network', 'measurements']) {
    await go(page);
    await advance(0);
    expect(button('Lock').title, page).toBe('Lock');
  }
  button('Lock').click();
  await advance(0);
  expect(posts(logout)[0]!.headers.authorization).toBe('Bearer ' + token);
  expect(screen.queryByRole('button', { name: 'Lock' })).toBeNull();
  expect(button('Unlock')).toBeTruthy();
  expect(document.activeElement).toBe(screen.getByRole('heading', { level: 1 }));
  expect(sessionStorage.length).toBe(0);
});
