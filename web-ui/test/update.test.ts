import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { answerFixture, apiError, infoFixture, installFakeApi, json, networkError, silence, stateFixture, text, type FakeApi, type Reply } from './fake';
import { FakeUpload } from './fake/xhr';

const advance = vi.advanceTimersByTimeAsync;
const pin = ' installer42 ';
const oldInfo = () => ({ ...infoFixture(), firmware_version: '1.0', build: 'old' });
const accepted = { project: 'nova-esp32', version: '2.0+new', foreign: false };
let fake: FakeApi;
let uploads: FakeUpload[];
let visibility: DocumentVisibilityState;

beforeEach(() => {
  vi.useFakeTimers();
  setLang('en');
  history.replaceState(null, '', '#update');
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
  fake = installFakeApi();
  uploads = [];
  vi.stubGlobal('XMLHttpRequest', class extends FakeUpload {
    constructor() {
      super(request => {
        expect(fake.ws.last.readyState).toBe(WebSocket.CLOSED);
        expect(fake.ws.last.closedByClient).not.toBeNull();
        uploads.push(request);
      });
    }
  });
  // jsdom does not implement modal dialogs. Expose open and close, leaving the actual
  // component to choose showModal rather than setting the open attribute itself.
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.open = true; } },
    close: { configurable: true, value(this: HTMLDialogElement) {
      this.open = false;
      this.dispatchEvent(new Event('close'));
    } },
  });
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'close');
  vi.useRealTimers();
  history.replaceState(null, '', '/');
  localStorage.clear();
  sessionStorage.clear();
});

function button(name: string | RegExp) { return screen.getByRole<HTMLButtonElement>('button', { name }); }
function password() { return screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true }); }

function image(project = 'nova-esp32', version = '2.0+new') {
  const bytes = new Uint8Array(300);
  new DataView(bytes.buffer).setUint32(32, 0xabcd5432, true);
  bytes.set(new TextEncoder().encode(version), 48);
  bytes.set(new TextEncoder().encode(project), 80);
  return new File([bytes], 'image.bin');
}

function state(name = 'charging') {
  const snapshot = stateFixture(name);
  return { ...snapshot, limits: { ...snapshot.limits, controller_max_ma: 40000, installer_max_ma: 24000 } };
}

async function start(name = 'charging', login = true, info = oldInfo(), limits = json(200, {}), reads: Reply[] = []) {
  const snapshot = state(name);
  // The first reply answers the boot read, the others the reads during an upload.
  fake.http.on('GET', '/api/v1/state', json(200, snapshot), ...reads)
    .on('GET', '/api/v1/installer/limits', limits)
    .on('GET', '/api/v1/installer/controller/display', json(200, answerFixture('/api/v1/installer/controller/display')))
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  fake.ws.last.sendInfo(info);
  await advance(0);
  if (!login) return;
  password().value = 'login42';
  await fireEvent.submit(password().form!);
  await advance(0);
}

async function select(file: File) {
  await fireEvent.change(screen.getByLabelText('Firmware image'), { target: { files: [file] } });
  await vi.waitFor(() => expect(button('Review installation').disabled).toBe(false));
}

async function review() {
  await fireEvent.click(button('Review installation'));
  return screen.getByRole('dialog');
}

async function install() {
  // An open page has no field.
  const field = screen.queryByLabelText<HTMLInputElement>('Installer password', { exact: true });
  if (field) field.value = pin;
  await fireEvent.click(button('Install firmware'));
  await advance(0);
}

/** A state read that says how much of a 1,000,000 B image the charger has received. */
function received(bytes: number) {
  return json(200, { ...state(), firmware_update: { received_bytes: bytes, total_bytes: 1_000_000 } });
}

async function upload(...reads: Reply[]) {
  await start('charging', true, oldInfo(), json(200, {}), reads);
  await select(image());
  await review();
  await install();
}

const bar = () => screen.getByRole('progressbar').getAttribute('value');
const stateReads = () => fake.http.sent('GET', '/api/v1/state');
// The boot read is the first one.
const readCount = () => stateReads().length - 1;

it('scenario_browser_ahead_of_the_charger', async () => {
  await upload(received(400_000));
  uploads[0]!.progress(1_000_000, 1_000_000);
  await advance(0);
  expect(bar()).toBe('0');
  await advance(1000);
  expect(bar()).toBe('0.4');
  expect(screen.getByText('40%')).toBeTruthy();
  expect(stateReads()[1]!.headers).toEqual({});
});

it('scenario_state_read_fails_during_an_upload', async () => {
  await upload(received(400_000), networkError(), apiError(503, 'too_many_clients'), text(200, 'junk'), received(600_000));
  await advance(1000);
  for (let failed = 0; failed < 3; failed++) {
    await advance(1001);
    expect(readCount()).toBe(2 + failed);
    expect(bar()).toBe('0.4');
  }
  await advance(1001);
  expect(bar()).toBe('0.6');
  expect(uploads).toHaveLength(1);
  expect(fake.ws.sockets).toHaveLength(1);
});

it('keeps the progress for a state without a running update', async () => {
  const { firmware_update: _, ...without } = { firmware_update: null, ...state() };
  await upload(received(400_000), json(200, { ...state(), firmware_update: null }), json(200, without));
  await advance(3100);
  expect(readCount()).toBe(3);
  expect(bar()).toBe('0.4');
});

it('reads one state at a time, the next one second after the previous ended', async () => {
  await upload(json(200, state(), 3000));
  await advance(1000);
  expect(readCount()).toBe(1);
  await advance(3999);
  expect(readCount()).toBe(1);
  await advance(1);
  expect(readCount()).toBe(2);
});

it('gives up a state read that gets no answer, and reads again', async () => {
  await upload(received(400_000), silence(), received(600_000));
  await advance(2000);
  await advance(4999);
  expect(readCount()).toBe(2);
  expect(bar()).toBe('0.4');
  await advance(1002);
  expect(stateReads()[2]!.aborted).toBe(true);
  expect(bar()).toBe('0.6');
});

it.each([
  ['accepted', () => uploads[0]!.respond(202, accepted)],
  ['refused', () => uploads[0]!.respond(409, { error: { code: 'charge_in_progress' } })],
  ['cut by a network error', () => uploads[0]!.resetConnection()],
  ['stopped by the page', () => cleanup()],
])('scenario_upload_ended: no state read once the upload is %s, and a pending one is dropped', async (_, end) => {
  await upload(silence());
  await advance(1500);
  expect(readCount()).toBe(1);
  end();
  await advance(0);
  expect(stateReads()[1]!.aborted).toBe(true);
  await advance(20_000);
  expect(readCount()).toBe(1);
});

it('sends no state read for an upload that ends before the first one', async () => {
  await upload();
  uploads[0]!.respond(409, { error: { code: 'charge_in_progress' } });
  await advance(20_000);
  expect(readCount()).toBe(0);
});

it('starts the progress of the retry again at zero', async () => {
  await upload(received(400_000), json(200, state()));
  await advance(1000);
  expect(bar()).toBe('0.4');
  uploads[0]!.respond(503, { error: { code: 'too_many_clients' } });
  await advance(999);
  expect(readCount()).toBe(1);
  await advance(1);
  expect(uploads).toHaveLength(2);
  expect(bar()).toBe('0');
  await advance(1000);
  expect(readCount()).toBe(2);
});

it('scenario_update_through_the_access_point', async () => {
  await start();
  const file = image();
  await select(file);
  expect(screen.getByText('Image: nova-esp32 · 2.0+new')).toBeTruthy();
  const old = fake.ws.last;
  const close = old.close.bind(old);
  vi.spyOn(old, 'close').mockImplementation(() => { old.readyState = WebSocket.CLOSING; });
  await review();
  expect(uploads).toHaveLength(0);
  await install();
  expect(uploads).toHaveLength(0);
  old.readyState = WebSocket.OPEN;
  close();
  await advance(0);
  expect(uploads).toHaveLength(1);
  expect(uploads[0]!.body).toBe(file);
  expect(uploads[0]!.method).toBe('POST');
  expect(uploads[0]!.headers.get('Content-Type')).toBe('application/octet-stream');
  expect(uploads[0]!.path).toBe('/api/v1/installer/firmware');
  expect(screen.queryByRole('button', { name: 'Lock' })).toBeNull();
});

it('scenario_phone_back_online_during_an_upload', async () => {
  await start();
  await select(image());
  await review();
  await install();
  visibility = 'hidden';
  await fireEvent(document, new Event('visibilitychange'));
  visibility = 'visible';
  await fireEvent(document, new Event('visibilitychange'));
  await fireEvent(window, new Event('online'));
  await fireEvent(window, new Event('pageshow'));
  await advance(12000);
  expect(fake.ws.sockets).toHaveLength(1);
  uploads[0]!.resetConnection();
  await advance(0);
  expect(fake.ws.sockets).toHaveLength(2);
  expect(screen.getByText('Connection lost. Checking the charger…')).toBeTruthy();
});

it('scenario_rolled_back', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(202, accepted);
  await advance(2999);
  expect(screen.getByText('Restarting…')).toBeTruthy();
  expect(fake.ws.sockets).toHaveLength(1);
  expect(screen.queryByText(/Running version/)).toBeNull();
  await advance(1);
  fake.ws.last.accept();
  fake.ws.last.sendState(state('warning_last_update_failed'));
  fake.ws.last.sendInfo(oldInfo());
  await advance(0);
  expect(screen.getByText('Running version: 1.0 · old')).toBeTruthy();
  expect(screen.getByText('Update failed. Previous version running.')).toBeTruthy();
  expect(screen.queryByText('Restarting…')).toBeNull();
  expect(fake.http.requests.some(request => request.path === '/api/v1/info')).toBe(false);
});

it('shows the running version after a reload and session loss', async () => {
  await start('charging', false, { ...oldInfo(), firmware_version: '2.0', build: 'new' });
  expect(screen.getByText('Running version: 2.0 · new')).toBeTruthy();
  expect(button('Unlock').disabled).toBe(false);
});

it('keeps waiting on an old build that reconnects without a rollback warning', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(202, accepted);
  await advance(3000);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  fake.ws.last.sendInfo(oldInfo());
  await advance(0);
  expect(screen.getByText('Restarting…')).toBeTruthy();
  expect(screen.queryByText(/Running version/)).toBeNull();
});

it('recognizes a rollback warning arriving after the reconnect info', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(202, accepted);
  await advance(3000);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  fake.ws.last.sendInfo(oldInfo());
  await advance(0);
  expect(screen.getByText('Restarting…')).toBeTruthy();
  fake.ws.last.sendState(state('warning_last_update_failed'));
  await advance(0);
  expect(screen.getByText('Update failed. Previous version running.')).toBeTruthy();
});

it('shows both maximums and sends the foreign query only after explicit dialog confirmation', async () => {
  await start();
  await select(image('openevse-nova'));
  const dialog = within(await review());
  expect(dialog.getByText('Confirm firmware from another project')).toBeTruthy();
  expect(dialog.getByText('Controller maximum')).toBeTruthy();
  expect(dialog.getByText('Installer maximum')).toBeTruthy();
  expect(dialog.getByText('40 A')).toBeTruthy();
  expect(dialog.getByText('24 A')).toBeTruthy();
  expect(dialog.getByText(/take over.*settings will not be kept.*Disconnect the vehicle/)).toBeTruthy();
  await fireEvent.click(dialog.getByRole('button', { name: 'Cancel' }));
  expect(uploads).toHaveLength(0);
  expect(password().value).toBe('');
  await review();
  await install();
  expect(uploads[0]!.path).toBe('/api/v1/installer/firmware?confirm=foreign-image');
});

it.each(['link_down', 'stalled'])('keeps upload available with %s and shows a server vehicle refusal', async name => {
  await start(name);
  await select(image('upstream'));
  await review();
  await install();
  uploads[0]!.respond(409, { error: { code: 'vehicle_connected' } });
  await advance(0);
  expect(screen.getByText('Disconnect the vehicle before installing this image.')).toBeTruthy();
  expect(fake.ws.sockets).toHaveLength(2);
  expect(uploads).toHaveLength(1);
});

it('scenario_upload_refused_during_a_charge', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(409, { error: { code: 'charge_in_progress' } });
  await advance(0);
  expect(screen.getByText(/A charge is in progress.*Pause or end the charge.*try again/)).toBeTruthy();
  await advance(5000);
  expect(uploads).toHaveLength(1);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  await advance(0);
  expect(button('Review installation').disabled).toBe(false);
  await review();
  await install();
  expect(uploads).toHaveLength(2);
});

it('retries 503 too_many_clients only once after one second and never reconnects between attempts', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(503, { error: { code: 'too_many_clients' } });
  await advance(999);
  expect(uploads).toHaveLength(1);
  expect(fake.ws.sockets).toHaveLength(1);
  await advance(1);
  expect(uploads).toHaveLength(2);
  expect(uploads[1]!.body).toBe(uploads[0]!.body);
  expect(uploads[1]!.headers.get('Nova-Installer-Pin')).toBe(btoa(pin));
  uploads[1]!.respond(503, { error: { code: 'too_many_clients' } });
  await advance(2000);
  expect(uploads).toHaveLength(2);
  expect(fake.ws.sockets).toHaveLength(2);
  expect(screen.getByText(/Too many connections/)).toBeTruthy();
});

it('requires a valid descriptor and a newly typed password, and keeps the password only in the step-up header', async () => {
  const logs = (['log', 'info', 'warn', 'error', 'debug'] as const).map(method => vi.spyOn(console, method));
  await start();
  const input = screen.getByLabelText('Firmware image');
  await fireEvent.change(input, { target: { files: [new File(['junk'], 'broken.bin')] } });
  await vi.waitFor(() => expect(screen.getByText(/does not contain a valid ESP32 app descriptor/)).toBeTruthy());
  expect(button('Review installation').disabled).toBe(true);
  await select(image());
  expect(password().closest('dialog')!.open).toBe(false);
  const dialog = await review();
  // Refused before anything is sent, in the dialog that stays open.
  await fireEvent.click(button('Install firmware'));
  await advance(0);
  expect(uploads).toHaveLength(0);
  expect(within(dialog).getByText(/6 to 32 printable/)).toBeTruthy();
  expect(password().getAttribute('aria-invalid')).toBe('true');
  password().value = pin;
  await fireEvent.click(button('Cancel'));
  expect(password().value).toBe('');
  await review();
  expect(within(dialog).queryByText(/6 to 32 printable/)).toBeNull();
  const previous = password();
  await install();
  expect(previous.value).toBe('');
  const request = uploads[0]!;
  expect(request.headers.get('Nova-Installer-Pin')).toBe(btoa(pin));
  expect(request.headers.get('Authorization')).toBe('Bearer 0123456789abcdef0123456789abcdef');
  for (const secret of [pin, btoa(pin)]) {
    expect(request.path + location.href).not.toContain(secret);
    expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain(secret);
    expect(JSON.stringify(logs.flatMap(spy => spy.mock.calls))).not.toContain(secret);
    expect(document.documentElement.outerHTML).not.toContain(secret);
    expect(Array.from(document.querySelectorAll('input'), field => field.value)).not.toContain(secret);
  }
  request.respond(401, { error: { code: 'wrong_pin' } });
  await advance(0);
  expect(screen.getByText(/Incorrect installer password.*lockout/)).toBeTruthy();
  expect(button('Unlock')).toBeTruthy();
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  await advance(0);
  fake.http.on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }));
  password().value = 'login42';
  await fireEvent.submit(password().form!);
  await advance(0);
  expect(screen.getByLabelText('Firmware image')).toBeTruthy();
  expect(screen.queryByText(/Incorrect installer password.*lockout/)).toBeNull();
});

it('continues the same upload after leaving and returning to the update page', async () => {
  await start();
  await select(image());
  await review();
  await install();
  for (const page of ['#charge', '#update']) {
    history.replaceState(null, '', page);
    await fireEvent(window, new HashChangeEvent('hashchange'));
  }
  await fireEvent(window, new Event('online'));
  expect(fake.ws.sockets).toHaveLength(1);
  expect(screen.getByRole('progressbar')).toBeTruthy();
  expect(uploads).toHaveLength(1);
  uploads[0]!.resetConnection();
  await advance(0);
  expect(fake.ws.sockets).toHaveLength(2);
});

it('ends a lockout without reporting a connection failure or retrying the upload', async () => {
  await start();
  await select(image());
  await review();
  await install();
  uploads[0]!.respond(429, { error: { code: 'locked_out', retry_after_s: 2 } });
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  await advance(0);
  expect(screen.getByRole('timer')).toBeTruthy();
  const file = () => screen.getByLabelText<HTMLInputElement>('Firmware image');
  expect(file().disabled).toBe(true);
  await advance(3000);
  expect(file().disabled).toBe(false);
  expect(screen.queryByRole('timer')).toBeNull();
  expect(screen.queryByText(/Unexpected reply/)).toBeNull();
  expect(uploads).toHaveLength(1);
});

it('clears a refusal when a different image is selected', async () => {
  await start();
  await select(image('upstream'));
  await review();
  await install();
  uploads[0]!.respond(409, { error: { code: 'vehicle_connected' } });
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  await advance(0);
  expect(screen.getByText(/Disconnect the vehicle before installing this image/)).toBeTruthy();
  await select(image());
  expect(screen.queryByText(/Disconnect the vehicle before installing this image/)).toBeNull();
  expect(uploads).toHaveLength(1);
});

it('scenario_update_after_the_session_ended', async () => {
  sessionStorage.setItem('nova.session', '0123456789abcdef0123456789abcdef');
  await start('charging', false, oldInfo(), apiError(401, 'unauthorized'));
  await select(image());
  await review();
  await install();
  expect(uploads).toHaveLength(0);
  expect(screen.getByText('Session ended. Log in again to update the firmware.')).toBeTruthy();
  expect(button('Unlock')).toBeTruthy();
  expect(sessionStorage.length).toBe(0);
});

// The Firmware page while the installer left it open, in a browser without a token.
const openInfo = () => ({ ...oldInfo(), open_pages: ['schedule', 'firmware'] });
const reset = '/api/v1/installer/factory-reset';

async function installOpen(file: File) {
  await start('charging', false, openInfo());
  expect(screen.queryByLabelText('Installer password', { exact: true })).toBeNull();
  await select(file);
  await fireEvent.click(button('Review installation'));
  expect(uploads).toHaveLength(0);
  return within(screen.getByRole('dialog'));
}

it.each([
  ['a Nova image', 'nova-esp32', 'Confirm Nova firmware update', '/api/v1/installer/firmware'],
  ['another firmware', 'upstream', 'Confirm firmware from another project', '/api/v1/installer/firmware?confirm=foreign-image'],
])('installs %s from an open page without any password', async (_, project, title, path) => {
  const dialog = await installOpen(image(project));
  expect(dialog.getByText(title)).toBeTruthy();
  await install();
  const request = uploads[0]!;
  expect(request.path).toBe(path);
  expect(request.headers.get('Authorization')).toBeNull();
  expect(request.headers.get('Nova-Installer-Pin')).toBeNull();
  expect(fake.http.sent('GET', '/api/v1/installer/limits')).toHaveLength(0);
});

it('asks for the password before anything on a protected page without a token', async () => {
  await start('charging', false);
  expect(screen.queryByLabelText('Firmware image')).toBeNull();
  expect(button('Unlock')).toBeTruthy();
  expect(screen.getByText('Running version: 1.0 · old')).toBeTruthy();
  expect(fake.http.requests.map(request => request.path)).toEqual(['/api/v1/state']);
});

it('factory reset on an open page takes one password, and erases nothing with a wrong one', async () => {
  fake.http.on('POST', '/api/v1/auth/login', json(401, { error: { code: 'wrong_pin' } }));
  await start('charging', false, openInfo());
  await fireEvent.click(button('Factory reset'));
  expect(document.querySelectorAll('input[type=password]')).toHaveLength(1);
  const fill = async (value: string) => {
    await fireEvent.input(screen.getByLabelText(/Type factory-reset/), { target: { value: 'factory-reset' } });
    await fireEvent.input(password(), { target: { value } });
    await fireEvent.click(button('Erase settings and restart'));
    await advance(0);
  };
  await fill('wrong12');
  expect(screen.getByText('Incorrect password.')).toBeTruthy();
  expect(fake.http.sent('POST', reset)).toHaveLength(0);
});

it('factory reset on an open page logs in with that password, then resets', async () => {
  fake.http.on('POST', reset, json(202, {}));
  await start('charging', false, openInfo());
  await fireEvent.click(button('Factory reset'));
  await fireEvent.input(screen.getByLabelText(/Type factory-reset/), { target: { value: 'factory-reset' } });
  await fireEvent.input(password(), { target: { value: 'ResetPass42' } });
  await fireEvent.click(button('Erase settings and restart'));
  await advance(0);
  expect(JSON.parse(fake.http.sent('POST', '/api/v1/auth/login')[0]!.body!)).toEqual({ pin: 'ResetPass42' });
  expect(fake.http.sent('POST', reset)[0]!.headers.authorization).toBe('Bearer 0123456789abcdef0123456789abcdef');
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

async function factoryReset(value: string) {
  await fireEvent.click(button('Factory reset'));
  await fireEvent.input(screen.getByLabelText(/Type factory-reset/), { target: { value: 'factory-reset' } });
  await fireEvent.input(document.getElementById('action-secret')!, { target: { value } });
  await fireEvent.click(button('Erase settings and restart'));
  await advance(0);
}
const fresh = 'Bearer fedcba9876543210fedcba9876543210';

it('factory reset on an open page replaces a session that ended, and the page stays open', async () => {
  sessionStorage.setItem('nova.session', '0123456789abcdef0123456789abcdef');
  fake.http.on('POST', '/api/v1/auth/login', json(200, { token: 'fedcba9876543210fedcba9876543210' }))
    .on('POST', reset, json(202, {}));
  await start('charging', false, openInfo());
  await factoryReset('ResetPass42');
  expect(fake.http.sent('POST', reset)[0]!.headers.authorization).toBe(fresh);
  expect(screen.queryByText(/now asks for the password/)).toBeNull();
  expect(screen.getByText('Restarting…')).toBeTruthy();
});

it('logs out after a factory reset that fails, when its password opened the session', async () => {
  fake.http.on('POST', '/api/v1/auth/login', json(200, { token: 'fedcba9876543210fedcba9876543210' }))
    .on('POST', reset, json(503, { error: { code: 'storage_error' } }))
    .on('POST', '/api/v1/auth/logout', json(200, {}));
  await start('charging', false, openInfo());
  await factoryReset('ResetPass42');
  expect(fake.http.sent('POST', '/api/v1/auth/logout')[0]!.headers.authorization).toBe(fresh);
  expect(sessionStorage.length).toBe(0);
  expect(screen.queryByRole('button', { name: 'Lock' })).toBeNull();
  expect(screen.getByLabelText('Firmware image')).toBeTruthy();
  expect(document.getElementById('action-error')).not.toBeNull();
});

it('keeps the session of the tab after a factory reset that fails', async () => {
  fake.http.on('POST', reset, json(503, { error: { code: 'storage_error' } }));
  await start('charging', true);
  await factoryReset('ResetPass42');
  expect(button('Lock')).toBeTruthy();
  expect(fake.http.sent('POST', '/api/v1/auth/logout')).toHaveLength(0);
});

describe('a published version', () => {
  const site = 'https://kipk.github.io/openevse-nova/latest.json';
  const download = '/api/v1/installer/firmware/download';
  const published = { ...oldInfo(), build: 'v1.9.0' };

  async function check(version = 'v1.10.0', info = published) {
    fake.http.on('GET', site, json(200, { stable: version }));
    await start('charging', true, info);
    expect(fake.http.sent('GET', site)).toHaveLength(0);
    await fireEvent.click(button('Check for updates'));
    await advance(0);
  }

  async function ask() {
    await check();
    expect(screen.getByRole('link', { name: 'What’s new' }).getAttribute('href'))
      .toBe('https://github.com/KipK/openevse-nova/releases/tag/v1.10.0');
    await fireEvent.click(button('Install v1.10.0'));
    expect(within(screen.getByRole('dialog')).getByText('Version: v1.10.0')).toBeTruthy();
    await install();
  }

  it('is named with its notes, then downloaded by Nova with the PIN', async () => {
    await ask();
    expect(uploads).toHaveLength(1);
    expect(uploads[0]!.path).toBe(download);
    expect(uploads[0]!.body).toBe('{"version":"v1.10.0"}');
    expect(uploads[0]!.headers.get('Content-Type')).toBe('application/json');
    expect(uploads[0]!.headers.get('Nova-Installer-Pin')).toBe(btoa(pin));
    expect(screen.getByText('Please wait…')).toBeTruthy();
    expect(screen.queryByText(/You can close this page/)).toBeNull();
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  const older = 'This version may be older. Check your limits and protections afterwards.';
  const trial = 'Test version, tried little or never on a real charger.';
  const versions = () => screen.getByLabelText<HTMLSelectElement>('Versions');
  const choose = (value: string) => fireEvent.change(versions(), { target: { value } });

  it.each([
    ['v1.2.0', 'stable'], ['v1.3.0-beta.2', 'beta'], ['1a2b3c4-dirty', 'development'],
  ])('%s: the page starts on the %s channel', async (build, channel) => {
    await start('charging', true, { ...published, build });
    expect(versions().value).toBe(channel);
  });

  it('of the channel already running, or a channel with nothing: nothing to install', async () => {
    await check('v1.9.0');
    expect(screen.getByText('No other version in this channel.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /^Install v/ })).toBeNull();
    await choose('beta');
    expect(screen.getByText('No other version in this channel.')).toBeTruthy();
  });

  it('is the only one published: stable and beta say so without an error, development offers it', async () => {
    fake.http.on('GET', site, json(200, { development: 'ccccccc' }));
    await start('charging', true, published);
    await fireEvent.click(button('Check for updates'));
    await advance(0);
    for (const channel of ['stable', 'beta']) {
      await choose(channel);
      expect(screen.getByText('No other version in this channel.')).toBeTruthy();
      expect(screen.queryByText(/Cannot check/)).toBeNull();
    }
    await choose('development');
    expect(fake.http.sent('GET', site)).toHaveLength(1);
    expect(screen.getByText(trial)).toBeTruthy();
    expect(screen.getByText(older)).toBeTruthy();
    expect(screen.getByRole('link', { name: 'What’s new' }).getAttribute('href'))
      .toBe('https://github.com/KipK/openevse-nova/commits/ccccccc');
    await fireEvent.click(button('Install ccccccc'));
    await install();
    expect(uploads[0]!.body).toBe('{"version":"ccccccc"}');
  });

  it.each([
    // running, channel, offered, test version, may be older
    ['v1.9.0', 'stable', 'v1.10.0', false, false],
    ['v1.3.0-beta.10', 'stable', 'v1.3.0', false, false],
    ['v1.3.0-beta.9', 'beta', 'v1.3.0-beta.10', true, false],
    ['v1.3.0-beta.2', 'stable', 'v1.2.0', false, true],
    ['v1.2.0', 'development', '1a2b3c4', true, true],
    ['1a2b3c4', 'stable', 'v1.2.0', false, true],
  ])('from %s, the %s channel offers %s with its warnings', async (build, channel, version, isTrial, isOlder) => {
    fake.http.on('GET', site, json(200, { [channel]: version }));
    await start('charging', true, { ...published, build });
    await choose(channel);
    await fireEvent.click(button('Check for updates'));
    await advance(0);
    expect(button(`Install ${version}`)).toBeTruthy();
    expect(screen.queryByText(trial) !== null).toBe(isTrial);
    expect(screen.queryByText(older) !== null).toBe(isOlder);
  });

  it('older than the one running is still offered', async () => {
    await check('v1.8.0');
    expect(button('Install v1.8.0')).toBeTruthy();
    expect(screen.getByText(older)).toBeTruthy();
  });

  it('that cannot be asked leaves the file', async () => {
    await check('unknown');
    expect(screen.getByText('Cannot check for updates. You can send a file.')).toBeTruthy();
    expect(screen.getByLabelText('Firmware image')).toBeTruthy();
  });

  it.each([
    ['dns', /cannot reach GitHub/],
    ['timeout', /cannot reach GitHub/],
    ['not_published', /ten minutes/],
    ['tls_certificate', /download failed/],
    ['http', /download failed/],
  ])('that fails with %s is told, and can be asked again', async (reason, text) => {
    await ask();
    uploads[0]!.respond(502, { error: { code: 'download_failed', reason } });
    await advance(0);
    expect(screen.getByText(text)).toBeTruthy();
    expect(button('Install v1.10.0')).toBeTruthy();
    // The channel is back: the file can be chosen and sent.
    fake.ws.last.accept();
    fake.ws.last.sendState(state());
    await advance(0);
    expect(screen.getByLabelText<HTMLInputElement>('Firmware image').disabled).toBe(false);
    await select(image());
  });

  it('refused during a charge is not asked again by the page', async () => {
    await ask();
    uploads[0]!.respond(409, { error: { code: 'charge_in_progress' } });
    await advance(5000);
    expect(screen.getByText(/A charge is in progress/)).toBeTruthy();
    expect(uploads).toHaveLength(1);
  });

  it('is not looked for before the press', async () => {
    await start('charging', true, published);
    await advance(20_000);
    expect(fake.http.requests.filter(request => request.path.startsWith('https:'))).toEqual([]);
    expect(screen.queryByText(/No other version|Version: /)).toBeNull();
  });

  it('is offered to a development image', async () => {
    await check('v1.2.0', { ...oldInfo(), firmware_version: '0.0.0', build: '9046623d' });
    await choose('stable');
    expect(button('Install v1.2.0')).toBeTruthy();
  });

  it.each([
    ['does not answer', silence()],
    ['cannot be reached', networkError()],
    ['answers junk', text(200, '<html>')],
    ['has none', text(404, 'Not found')],
  ])('site that %s: said within 10 s, and the file stays', async (_, reply) => {
    fake.http.on('GET', site, reply);
    await start('charging', true, published);
    await fireEvent.click(button('Check for updates'));
    await advance(10_000);
    expect(screen.getByText('Cannot check for updates. You can send a file.')).toBeTruthy();
    expect(screen.queryByRole('button', { name: /^Install v/ })).toBeNull();
    await select(image());
  });

  it('shows the progress, the restart, then the version that runs', async () => {
    const reading = (bytes: number) => json(200, { ...state(), closed_gates: ['firmware_update'], firmware_update: { received_bytes: bytes, total_bytes: 1_000_000 } });
    fake.http.on('GET', site, json(200, { stable: 'v1.10.0' }));
    await start('charging', true, published, json(200, {}), [reading(200_000), reading(700_000)]);
    await fireEvent.click(button('Check for updates'));
    await advance(0);
    await fireEvent.click(button('Install v1.10.0'));
    await install();
    await advance(1000);
    expect(bar()).toBe('0.2');
    // The stream is closed for the request: no alarm about old figures.
    expect(screen.queryByText('Waiting for charger data')).toBeNull();
    await advance(1001);
    expect(bar()).toBe('0.7');
    uploads[0]!.respond(202, { project: 'nova-esp32', version: '0.0.0+v1.10.0', foreign: false });
    await advance(0);
    expect(screen.getByText('Restarting…')).toBeTruthy();
    await advance(3000);
    fake.ws.last.accept();
    fake.ws.last.sendState(state());
    fake.ws.last.sendInfo({ ...published, firmware_version: '0.0.0', build: 'v1.10.0' });
    await advance(0);
    expect(screen.getByText('Running version: v1.10.0')).toBeTruthy();
    expect(screen.queryByText('Restarting…')).toBeNull();
    expect(screen.queryByRole('progressbar')).toBeNull();
  });

  it.each([
    [409, 'clock_not_set', /does not have the time yet/],
    [503, 'busy', /Nova is busy/],
    [409, 'update_in_progress', /already in progress/],
    [409, 'image_not_confirmed', /still checking/],
    [409, 'ota_unavailable', /unavailable on this unit/],
    [422, 'invalid_image', /refused the image/],
    [413, 'image_too_large', /exceeds/],
    [503, 'storage_error', /could not write/],
    [503, 'too_many_clients', /Too many connections/],
    [415, 'unsupported_media_type', /image format/],
    [400, 'invalid_body', /refused the request/],
    [401, 'pin_required', /Enter the installer password again/],
    [401, 'wrong_pin', /Incorrect installer password/],
  ])('refused with %i %s is told', async (status, code, message) => {
    await ask();
    uploads[0]!.respond(status, { error: { code } });
    // The page tries once more for a slot.
    await advance(1000);
    uploads[1]?.respond(status, { error: { code } });
    await advance(0);
    fake.ws.last.accept();
    fake.ws.last.sendState(state());
    await advance(0);
    // A lost session asks for the password again, and still says why.
    expect(screen.getByText(message)).toBeTruthy();
  });

  it.each([
    ['cut', () => uploads[0]!.resetConnection()],
    ['answered 504 by a proxy', () => uploads[0]!.respond(504, '<html>Gateway Timeout</html>')],
  ])('%s is followed to its progress, then told when it does not complete', async (_, end) => {
    await ask();
    await advance(60_000);
    end();
    await advance(0);
    expect(screen.getByText('Connection lost. Checking the charger…')).toBeTruthy();
    expect(fake.ws.sockets).toHaveLength(2);
    fake.ws.last.accept();
    fake.ws.last.sendState({ ...state(), closed_gates: ['firmware_update'], firmware_update: null });
    fake.ws.last.sendInfo(published);
    await advance(0);
    expect(screen.getByText('Update in progress. You can close this page.')).toBeTruthy();
    fake.ws.last.sendState({ ...state(), closed_gates: ['firmware_update'], firmware_update: { received_bytes: 900, total_bytes: 1000 } });
    await advance(0);
    expect(bar()).toBe('0.9');
    fake.ws.last.sendState(state());
    await advance(0);
    expect(screen.getByText('The update did not finish. Try again, or send a file.')).toBeTruthy();
    expect(screen.getByLabelText('Firmware image')).toBeTruthy();
    expect(uploads).toHaveLength(1);
  });

  it('that the charger never got is told, and can be asked again', async () => {
    await ask();
    uploads[0]!.resetConnection();
    await advance(0);
    fake.ws.last.accept();
    fake.ws.last.sendState(state());
    fake.ws.last.sendInfo(published);
    await advance(9_000);
    fake.ws.last.sendState(state());
    expect(screen.queryByText('No update is running. Try again.')).toBeNull();
    await advance(1_000);
    fake.ws.last.sendState(state());
    await advance(0);
    expect(screen.getByText('No update is running. Try again.')).toBeTruthy();
    expect(button('Check for updates')).toBeTruthy();
  });

  it('running since before the page opened is shown to everyone', async () => {
    await start('charging', false, published);
    fake.ws.last.sendState({ ...state(), closed_gates: ['firmware_update'], firmware_update: { received_bytes: 400, total_bytes: 1000 } });
    await advance(0);
    expect(bar()).toBe('0.4');
    expect(screen.queryByRole('button', { name: 'Unlock' })).toBeNull();
    fake.ws.last.sendState(state());
    await advance(0);
    expect(screen.getByText('The update did not finish. Try again, or send a file.')).toBeTruthy();
    expect(button('Unlock')).toBeTruthy();
  });
});
