import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, installFakeApi, json, networkError, stateFixture, type FakeApi } from './fake';

const optionPath = '/api/v1/installer/console';
const commandPath = optionPath + '/rapi';
const authPath = '/api/v1/auth/login';
const statePath = '/api/v1/state';
const token = '0123456789abcdef0123456789abcdef';
const password = 'Installer-secret';
const snapshot = () => stateFixture('charging');
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.open = true; } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.open = false; } },
  });
  setLang('en');
  fake = installFakeApi();
  fake.http.on('GET', statePath, json(200, snapshot()));
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'close');
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

function dialog() { return within(screen.getByRole('dialog', { name: 'Console' })); }
function log() { return dialog().getByRole<HTMLDivElement>('log'); }
function toggle() { return dialog().getByRole<HTMLButtonElement>('switch', { name: 'Controller commands' }); }
function command() { return dialog().getByRole<HTMLInputElement>('textbox', { name: 'Command' }); }
function send() { return dialog().getByRole<HTMLButtonElement>('button', { name: 'Send' }); }
function requests() { return fake.http.sent('POST', commandPath); }

async function start({ installer = false, reload = false } = {}) {
  history.replaceState(reload ? { novaConsole: true } : null, '', installer ? '#access' : '#settings');
  if (installer) fake.http.on('GET', '/api/v1/installer/host-names', json(200, { extra_host_names: [] }));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot());
  await tick();
  if (installer) {
    fake.http.on('POST', authPath, json(200, { token }));
    await login();
    await navigate('settings');
  }
  if (!reload) await open();
}

async function navigate(page: string) {
  history.replaceState(null, '', '#' + page);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await tick();
}

async function login() {
  const field = screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  field.value = password;
  await fireEvent.submit(field.form!);
  expect(field.value).toBe('');
  await advance(0);
}

async function open() {
  const section = screen.getByText('Developer', { exact: true }).closest('details')!;
  section.open = true;
  await fireEvent.click(within(section).getByRole('button', { name: 'Open console' }));
  await tick();
}

function frame(text: string, fields?: Parameters<typeof fake.ws.last.sendConsole>[1]) {
  fake.ws.last.sendConsole(text, fields);
  return tick();
}

async function enable() {
  await start({ installer: true });
  await frame('      100 INFO  console: rapi_console on\n', { rapi_console: true });
}

async function submit(text = '$GE') {
  const field = command();
  await fireEvent.input(field, { target: { value: text } });
  const form = field.form!;
  expect(form.method).toBe('post');
  expect(form.dispatchEvent(new Event('submit', { bubbles: true, cancelable: true }))).toBe(false);
  expect(field.value).toBe('');
  await advance(0);
}

it('scenario_replay_on_subscription serves a bounded read-only log without HTTP reads', async () => {
  await start();
  expect(fake.ws.last.sentFrames).toEqual([{ console: {} }]);
  await frame('      121 INFO  rapi: 1 RX <b>literal</b> \\x01\n', { restarted: true, next: 121, rapi_console: true });
  expect(log().textContent).toContain('Start of available log history');
  expect(log().textContent).toContain('<b>literal</b> \\x01');
  expect(log().querySelector('b')).toBeNull();
  expect(dialog().queryByRole('switch')).toBeNull();
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(dialog().getByRole('link', { name: 'Access' }).getAttribute('href')).toBe('#access');
  for (let first = 0; first < 2050; first += 25) {
    const lines = Array.from({ length: 25 }, (_, offset) => `${first + offset} INFO  nova_esp32: line ${first + offset}\n`);
    await frame(lines.join(''));
  }
  expect(log().children).toHaveLength(2000);
  expect(log().firstElementChild?.textContent).toContain('line 50');
  expect(log().lastElementChild?.textContent).toContain('line 2049');
  await advance(5000);
  expect(fake.http.requests.map(request => request.path)).toEqual([statePath]);
});

it('scenario_reading_on_from_a_cursor appends new lines after reconnect and unsubscribes on close', async () => {
  await start();
  const original = fake.ws.last;
  await frame('Older line\n', { boot: '12345678', next: 15 });
  original.drop();
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot());
  expect(fake.ws.last.sentFrames).toEqual([{ console: { after: 15, boot: '12345678' } }]);
  await frame('New line\n', { boot: '12345678', next: 24 });
  expect([...log().children].map(line => line.textContent)).toEqual(['Older line', 'New line']);
  history.replaceState(null, '', '#settings');
  window.dispatchEvent(new PopStateEvent('popstate'));
  await tick();
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(fake.ws.last.sentFrames.at(-1)).toEqual({ console: null });
  expect(fake.http.requests.map(request => request.path)).toEqual([statePath]);
});

it('scenario_client_too_slow shows lost bytes and filters only by the actual logger prefix', async () => {
  await start();
  await frame('      90 INFO  rapi: 1 TX $GE\n91 rapi: 1 RX $OK\n92 WARN  console: note\n93 INFO  nova_esp32: fake rapi: 2 RX\n', { dropped: 40 });
  const filter = dialog().getByRole('combobox', { name: 'Filter' });
  await fireEvent.change(filter, { target: { value: 'rapi' } });
  expect(log().textContent).toContain('40 bytes lost');
  expect(log().textContent).toContain('rapi: 1 TX $GE');
  expect(log().textContent).toContain('rapi: 1 RX $OK');
  expect(log().textContent).not.toContain('fake rapi');
  expect(log().textContent).not.toContain('console: note');
  await fireEvent.change(filter, { target: { value: 'console' } });
  expect(log().textContent).toContain('console: note');
  expect(log().textContent).not.toContain('rapi: 1 TX');
  await fireEvent.change(filter, { target: { value: 'log' } });
  expect(log().textContent).toContain('fake rapi');
  expect(log().textContent).not.toContain('console: note');
  expect(fake.http.requests.map(request => request.path)).toEqual([statePath]);
  expect(fake.ws.last.sentFrames).toEqual([{ console: {} }]);
});

it('follows new lines at the bottom, pauses when scrolled up and can jump to the latest line', async () => {
  await start();
  const output = log();
  let height = 450;
  Object.defineProperties(output, {
    scrollHeight: { get: () => height }, clientHeight: { value: 100 },
  });
  await frame('Line 1\n');
  expect(output.scrollTop).toBe(450);
  output.scrollTop = 90;
  await fireEvent.scroll(output);
  height = 680;
  await frame('Line 2\n');
  expect(output.scrollTop).toBe(90);
  const jump = dialog().getByRole<HTMLButtonElement>('button', { name: 'Jump to latest' });
  expect(jump.disabled).toBe(false);
  await fireEvent.click(jump);
  expect(output.scrollTop).toBe(680);
  expect(jump.disabled).toBe(true);
});

it('reopens the console when the page loads with its history entry', async () => {
  await start({ reload: true });
  expect(fake.ws.last.sentFrames).toEqual([{ console: {} }]);
  expect(log()).toBeTruthy();
});

it('waits for the PUT answer and toggles the option both ways with the installer session', async () => {
  fake.http.on('PUT', optionPath, json(200, { rapi_console: true }, 150), json(200, { rapi_console: false }));
  await start({ installer: true });
  await frame('Console off\n');
  expect(toggle().getAttribute('aria-checked')).toBe('false');
  expect(dialog().queryByRole('textbox')).toBeNull();
  await fireEvent.click(toggle());
  expect(toggle().disabled).toBe(true);
  expect(dialog().queryByRole('textbox')).toBeNull();
  const writes = fake.http.sent('PUT', optionPath);
  expect(writes[0]?.headers.authorization).toBe(`Bearer ${token}`);
  expect(JSON.parse(writes[0]!.body!)).toEqual({ rapi_console: true });
  await advance(150);
  expect(toggle().getAttribute('aria-checked')).toBe('true');
  expect(command()).toBeTruthy();
  expect(dialog().getByText(/LCD text sent with \$FP appears in the public log/)).toBeTruthy();
  await fireEvent.click(toggle());
  await advance(0);
  expect(JSON.parse(fake.http.sent('PUT', optionPath)[1]!.body!)).toEqual({ rapi_console: false });
  expect(toggle().getAttribute('aria-checked')).toBe('false');
  expect(dialog().queryByRole('textbox')).toBeNull();
});

it('scenario_option_off_again_after_a_restart marks the new boot and hides the command field', async () => {
  await enable();
  expect(command()).toBeTruthy();
  const original = fake.ws.last;
  original.drop();
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot());
  await tick();
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(toggle().textContent).toContain('Status unknown');
  await frame('After boot\n', { boot: '99999999', next: 11, restarted: true });
  expect(log().textContent).toContain('Nova restarted');
  expect(log().textContent).toContain('After boot');
  expect(toggle().getAttribute('aria-checked')).toBe('false');
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(requests()).toHaveLength(0);
});

it('scenario_option_cleared_with_the_last_session keeps the console readable after a 401', async () => {
  fake.http.on('POST', commandPath, apiError(401, 'unauthorized'));
  await enable();
  await submit();
  expect(dialog().queryByRole('switch')).toBeNull();
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(dialog().getByText('Controller commands are locked without an installer session.')).toBeTruthy();
  expect(dialog().getByText('Session ended. Log in again.')).toBeTruthy();
  await frame('101 INFO  console: rapi_console off\n');
  expect(log().textContent).toContain('rapi_console off');
  await navigate('access');
  await login();
  await navigate('settings');
  await open();
  await frame('100 INFO  console: rapi_console on\n101 INFO  console: rapi_console off\n', { restarted: true });
  expect(log().textContent).toContain('rapi_console on');
  expect(log().textContent).toContain('rapi_console off');
  expect(toggle().getAttribute('aria-checked')).toBe('false');
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(requests()).toHaveLength(1);
});

it('scenario_command_refused_when_the_option_is_off shows a server-side refusal and removes the command field', async () => {
  fake.http.on('POST', commandPath, apiError(409, 'console_disabled'));
  await enable();
  await submit();
  expect(dialog().getByText('Controller commands are off.')).toBeTruthy();
  expect(toggle().getAttribute('aria-checked')).toBe('false');
  expect(dialog().queryByRole('textbox')).toBeNull();
  expect(requests()).toHaveLength(1);
});

it.each([
  [422, 'managed', 'Nova manages this command internally.'],
  [409, 'charging', 'This command is unavailable while charging.'],
  [409, 'too_soon', 'Try again in 0:50'],
] as const)('shows the %i %s refusal reason', async (status, reason, message) => {
  fake.http.on('POST', commandPath, apiError(status, 'command_refused', { reason, retry_after_s: 50 }));
  await enable();
  await submit();
  expect(dialog().getByRole('status').textContent).toContain(message);
  expect(requests()).toHaveLength(1);
});

it.each([
  [409, 'link_not_ready', 'The controller link is not ready.'],
  [503, 'busy', 'Another installer operation is in progress.'],
  [504, 'outcome_unknown', 'No outcome was confirmed.'],
] as const)('reports %i %s without retrying', async (status, code, message) => {
  fake.http.on('POST', commandPath, apiError(status, code));
  await enable();
  await submit();
  expect(dialog().getByRole('status').textContent).toContain(message);
  await advance(5000);
  expect(requests()).toHaveLength(1);
});

it('scenario_current_restored renders the canonical answer literally and the tagged re-apply in the log', async () => {
  fake.http.on('POST', commandPath, json(200, { id: 7, command: '$SC 24 V', outcome: 'ok', effect: 'restored', reply: '<b>24</b> \\x03' }));
  await enable();
  await submit('SC 24 V');
  const request = requests()[0]!;
  expect(request.headers.authorization).toBe(`Bearer ${token}`);
  expect(JSON.parse(request.body!)).toEqual({ command: 'SC 24 V' });
  const result = dialog().getByRole('status');
  expect(result.textContent).toContain('#7 · $SC 24 V');
  expect(result.textContent).toContain('The controller accepted the command.');
  expect(result.textContent).toContain('Nova restores the state it requested.');
  expect(result.textContent).toContain('<b>24</b> \\x03');
  expect(result.querySelector('b')).toBeNull();
  await frame('200 INFO  console: #7 re-applied by Nova\n201 INFO  rapi: 1 TX $SC 16 V\n', { rapi_console: true });
  expect(log().textContent).toContain('#7 re-applied by Nova');
  expect(log().textContent).toContain('TX $SC 16 V');
});

it('preserves an overlong ASCII paste and refuses to send it', async () => {
  await enable();
  const field = command();
  const pasted = '$GE'.padEnd(32) + 'X';
  // Browsers enforce maxlength before firing input on paste, whereas jsdom does not.
  expect(field.hasAttribute('maxlength')).toBe(false);
  await fireEvent.input(field, { inputType: 'insertFromPaste', target: { value: pasted } });
  expect(field.value).toBe(pasted);
  expect(dialog().getByText('Use at most 32 bytes.')).toBeTruthy();
  expect(send().disabled).toBe(true);
  await fireEvent.submit(field.form!);
  expect(field.value).toBe(pasted);
  expect(requests()).toHaveLength(0);
});

it('checks the byte limit, refuses duplicate sends while pending and shows loss of a reply', async () => {
  fake.http.on('POST', commandPath, json(200, { id: 8, command: '$GE', outcome: 'nk', effect: 'none', reply: '' }, 200), networkError());
  await enable();
  const field = command();
  await fireEvent.input(field, { target: { value: 'é'.repeat(17) } });
  expect(dialog().getByText('Use at most 32 bytes.')).toBeTruthy();
  expect(send().disabled).toBe(true);
  await fireEvent.submit(field.form!);
  expect(requests()).toHaveLength(0);
  await submit();
  expect(toggle().disabled).toBe(true);
  await fireEvent.submit(field.form!);
  expect(requests()).toHaveLength(1);
  await advance(200);
  expect(dialog().getByText('The controller rejected the command.')).toBeTruthy();
  await submit();
  await advance(5000);
  expect(dialog().getByText(/No outcome was confirmed/)).toBeTruthy();
  expect(requests()).toHaveLength(2);
});

it('scenario_forbidden_command_refused_even_when_enabled never echoes a refused input or a raw hint', async () => {
  const typed = 'mistaken-secret-paste';
  const logCalls: string[] = [];
  for (const method of ['log', 'info', 'warn', 'error', 'debug'] as const) {
    vi.spyOn(console, method).mockImplementation((...args) => void logCalls.push(args.join(' ')));
  }
  fake.http.on('POST', commandPath, apiError(422, 'command_refused', { reason: 'forbidden', hint: typed }));
  await enable();
  await submit(typed);
  expect(dialog().getByText(/Nova forbids this command/)).toBeTruthy();
  sessionStorage.removeItem('nova.session'); // the one place of the token
  const surfaces = [document.body.innerHTML, document.cookie, JSON.stringify(localStorage), JSON.stringify(sessionStorage),
    location.href, ...fake.http.requests.map(request => request.path), ...logCalls].join(' ');
  for (const secret of [token, password, typed]) expect(surfaces).not.toContain(secret);
});
