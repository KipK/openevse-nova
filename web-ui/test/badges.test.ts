import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { accessKey, mainAction } from '../src/lib/charge';
import type { State } from '../src/lib/connection.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, installFakeApi, json, stateFixture, type FakeApi, type Reply } from './fake';

const path = '/api/v1/installer/rfid';
const advance = vi.advanceTimersByTimeAsync;
const doc = (over: object = {}, scan: object = {}) => ({
  required: true, remote_start: false, reader_ok: true, record_ok: true, badges: ['Anna'],
  scan: { waiting: false, left_s: null, result: null, ...scan }, ...over,
});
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

async function open(...reads: Reply[]) {
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')))
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, ...reads);
  history.replaceState(null, '', '#access');
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture('charging'));
  await advance(0);
  const pin = screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  await fireEvent.input(pin, { target: { value: 'testlogin' } });
  await fireEvent.submit(pin.form!);
  await advance(0);
}
const box = (name: string) => screen.getByRole<HTMLInputElement>('checkbox', { name });
const required = () => box('Require a badge to charge');
const remote = () => box('Allow start without badge from the web page or MQTT');
const sent = (suffix = '', method = 'PUT') => fake.http.sent(method as 'PUT', path + suffix).map(request => JSON.parse(request.body!));
async function press(element: HTMLElement) {
  // fireEvent reaches a disabled control too.
  expect((element as HTMLButtonElement).disabled).toBe(false);
  await fireEvent.click(element);
  await advance(0);
}
const button = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name });
async function add(name: string) {
  const field = screen.getByLabelText<HTMLInputElement>('Badge name');
  expect(field.disabled).toBe(false);
  await fireEvent.input(field, { target: { value: name } });
  await fireEvent.submit(field.form!);
  await advance(0);
}

it('asks before remote start, and sends nothing when dismissed', async () => {
  fake.http.on('PUT', path, json(200, doc({ remote_start: true })));
  await open(json(200, doc()));
  await press(remote());
  expect(remote().checked).toBe(false);
  expect(screen.getByRole('alert').textContent).toBe(
    'Anyone on this network can start without a badge from the web page, and through MQTT if commands are enabled. At the charger, a badge is always needed.');
  await press(button('Cancel'));
  expect(screen.queryByRole('alert')).toBeNull();
  expect(sent()).toEqual([]);
  await press(remote());
  await press(button('Allow'));
  expect(sent()).toEqual([{ required: true, remote_start: true }]);
  expect(remote().checked).toBe(true);
  expect(screen.queryByRole('alert')).toBeNull();
});

it('keeps the box as Nova holds it when a change is refused, and says why', async () => {
  fake.http.on('PUT', path, apiError(409, 'image_not_confirmed'));
  await open(json(200, doc()));
  await press(required());
  expect(sent()).toEqual([{ required: false, remote_start: false }]);
  expect(required().checked).toBe(true);
  expect(screen.getByText(/until this firmware is confirmed/)).toBeTruthy();
});

it('cannot require a badge without one, or without a reader, and says why', async () => {
  await open(json(200, doc({ required: false, badges: [] })));
  expect(required().disabled).toBe(true);
  expect(remote().disabled).toBe(true);
  expect(screen.getByText('Add a badge first.')).toBeTruthy();
  cleanup();
  sessionStorage.clear();
  await advance(0);
  fake.uninstall();
  fake = installFakeApi();
  await open(json(200, doc({ required: false, reader_ok: false })));
  expect(required().disabled).toBe(true);
  expect(screen.getByText('The badge reader does not respond.')).toBeTruthy();
});

it('turns protection off with a failed reader', async () => {
  fake.http.on('PUT', path, json(200, doc({ required: false, reader_ok: false })));
  await open(json(200, doc({ reader_ok: false })));
  expect(screen.getByText('The badge reader does not respond.')).toBeTruthy();
  expect(button('Add badge').disabled).toBe(true);
  await press(required());
  expect(sent()).toEqual([{ required: false, remote_start: false }]);
});

it('turns protection off over a damaged record', async () => {
  fake.http.on('PUT', path, json(200, doc({ required: false, badges: [] })));
  await open(json(200, doc({ record_ok: false, badges: [] })));
  expect(screen.getByText('Badge settings are damaged: turn protection off.')).toBeTruthy();
  expect(screen.queryByRole('checkbox', { name: 'Require a badge to charge' })).toBeNull();
  await press(button('Turn protection off'));
  expect(sent()).toEqual([{ required: false, remote_start: false }]);
  expect(required().checked).toBe(false);
});

it('adds a badge: name, seconds left, then the result read each second', async () => {
  fake.http.on('POST', path + '/scan', json(200, doc({}, { waiting: true, left_s: 60 })));
  await open(json(200, doc()), json(200, doc({}, { waiting: true, left_s: 59 })),
    json(200, doc({ badges: ['Anna', 'Bob'] }, { result: 'added' })));
  await add('Bob');
  expect(sent('/scan', 'POST')).toEqual([{ name: 'Bob' }]);
  expect(screen.getByRole('timer').textContent).toContain('60 s left');
  await advance(1000);
  expect(screen.getByRole('timer').textContent).toContain('59 s left');
  await advance(1000);
  expect(screen.queryByRole('timer')).toBeNull();
  expect(screen.getByText('Badge added.')).toBeTruthy();
  expect(button('Remove Bob')).toBeTruthy();
  expect(screen.getByLabelText<HTMLInputElement>('Badge name').value).toBe('');
});

it.each([
  ['already_known', 'This badge already exists.'], ['expired', 'No badge was presented in time.'],
  ['failed', 'The badge was not added.'],
])('tells the result %s and adds nothing', async (result, text) => {
  fake.http.on('POST', path + '/scan', json(200, doc({}, { waiting: true, left_s: 60 })));
  await open(json(200, doc()), json(200, doc({}, { result })));
  await add('Bob');
  await advance(1000);
  expect(screen.getByText(text)).toBeTruthy();
  expect(screen.queryByRole('button', { name: 'Remove Bob' })).toBeNull();
});

it('cancels a wait', async () => {
  fake.http.on('POST', path + '/scan', json(200, doc({}, { waiting: true, left_s: 60 })))
    .on('POST', path + '/cancel', json(200, doc({}, { result: 'cancelled' })));
  await open(json(200, doc()));
  await add('Bob');
  await press(button('Cancel'));
  expect(sent('/cancel', 'POST')).toEqual([{}]);
  expect(screen.getByText('Addition cancelled.')).toBeTruthy();
});

it.each([
  [409, 'name_taken', 'This name is already used.'], [409, 'list_full', 'The list is full.'],
  [409, 'scan_running', 'A badge is already being added.'], [400, 'invalid_body', 'This name is too long or not valid.'],
  [409, 'reader_unavailable', 'The badge reader does not respond.'],
] as const)('says the refusal %i %s of an addition, without an old result', async (status, code, text) => {
  fake.http.on('POST', path + '/scan', apiError(status, code));
  await open(json(200, doc({}, { result: 'added' })));
  expect(screen.queryByText('Badge added.')).toBeNull();
  await add('Bob');
  expect(screen.getByText(text)).toBeTruthy();
  expect(screen.queryByText('Badge added.')).toBeNull();
});

it('removes a badge by its name, and says why the last one stays', async () => {
  fake.http.on('POST', path + '/remove', apiError(409, 'badge_required'), json(200, doc({ badges: [] })));
  await open(json(200, doc()));
  await press(button('Remove Anna'));
  expect(screen.getByText('At least one badge is needed.')).toBeTruthy();
  await press(button('Remove Anna'));
  expect(sent('/remove', 'POST')).toEqual([{ name: 'Anna' }, { name: 'Anna' }]);
  expect(screen.queryByRole('button', { name: 'Remove Anna' })).toBeNull();
});

const state = (over: Partial<State>, name = 'charging') => ({ ...stateFixture(name), ...over }) as unknown as State;
const waiting = { rfid: 'waiting', remote_start: true, vehicle_connected: true, closed_gates: ['rfid'] } as const;
const paused = { kind: 'paused', paused_by: 'gate', fault_state: null } as const;

it('offers a start without a badge only with remote start, a car and a wait', () => {
  const action = (over: Partial<State>) => mainAction(state({ status: paused, ...waiting, closed_gates: ['rfid'], ...over }))?.key ?? null;
  expect(action({})).toBe('charge.action.badge_free');
  expect(action({ rfid: 'unknown_badge' })).toBe('charge.action.badge_free');
  expect(action({ closed_gates: ['schedule', 'rfid'], mode: 'scheduled' })).toBe('charge.action.badge_free');
  expect(action({ session_limit: { target_s: 60, used_s: 60, reached: true } })).toBe('charge.action.badge_free_unlimited');
  for (const over of [{ remote_start: false }, { vehicle_connected: false }, { rfid: 'reader_error' }, { rfid: 'settings_error' }] as const) {
    expect(action(over)).toBeNull();
    expect(action({ ...over, session_limit: { target_s: 60, used_s: 60, reached: true } })).toBeNull();
  }
  for (const paused_by of ['user_pause', 'external'] as const) {
    expect(action({ remote_start: false, status: { kind: 'paused', paused_by, fault_state: null } })).toBeNull();
  }
  expect(action({ mode: 'off' })).toBe('charge.action.normal');
});

it('names what access says, and nothing of a wait without a car', () => {
  expect(accessKey(state({ rfid: 'waiting', vehicle_connected: true }))).toBe('rfid.waiting');
  expect(accessKey(state({ rfid: 'waiting', vehicle_connected: false }))).toBeNull();
  for (const rfid of ['off', 'granted', undefined] as const) expect(accessKey(state({ rfid }))).toBeNull();
});

it('does not offer a remote start that shedding would refuse, but does one that waits for the sun', () => {
  const action = (name: string, binding: 'load_shedding' | 'solar') => {
    const base = stateFixture(name);
    const limits = { ...base.limits, binding, caps: { ...base.limits.caps, [binding]: 0 } };
    return mainAction(state({ ...waiting, limits, closed_gates: ['below_minimum', 'rfid'], mode: 'solar' }))?.key ?? null;
  };
  expect(action('charging', 'load_shedding')).toBeNull();
  expect(action('charging', 'solar')).toBe('charge.action.badge_free');
});

async function charge(over: Partial<State>) {
  const snapshot = state({ ...waiting, closed_gates: ['rfid'], status: paused, warnings: [], ...over });
  fake.http.on('GET', '/api/v1/state', json(200, snapshot));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(snapshot);
  await tick();
}

it.each([{ vehicle_connected: false }, { mode: 'off' as const }])('counts no other item for a badge wait with %o', async over => {
  await charge(over);
  expect(document.querySelector('.banner')!.classList.contains('warning')).toBe(false);
  expect(document.querySelector('.banner-count')).toBeNull();
});

it('hides Boost during a badge wait', async () => {
  await charge({ mode: 'scheduled' });
  expect(screen.queryByRole('button', { name: 'Boost' })).toBeNull();
});

it('reads again, without an error, when the badge to remove is gone', async () => {
  fake.http.on('POST', path + '/remove', apiError(404, 'not_found'));
  await open(json(200, doc()), json(200, doc({ badges: [] })));
  await press(button('Remove Anna'));
  expect(screen.queryByRole('button', { name: 'Remove Anna' })).toBeNull();
  expect(document.querySelector('.card [data-error]:not([data-error=""])')).toBeNull();
  expect(screen.queryByText('Could not save the settings.')).toBeNull();
});

it('tells the result of a wait whose first answer was lost', async () => {
  fake.http.on('POST', path + '/scan', apiError(504, 'outcome_unknown'));
  await open(json(200, doc()), json(200, doc({}, { waiting: true, left_s: 59 })), json(200, doc({}, { result: 'added' })));
  await add('Bob');
  expect(screen.getByRole('timer')).toBeTruthy();
  await advance(1000);
  expect(screen.getByText('Badge added.')).toBeTruthy();
});
