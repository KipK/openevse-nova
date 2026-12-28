import { cleanup, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import axe from 'axe-core';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { answerFixture, apiError, installFakeApi, json, stateFixture, type FakeApi } from './fake';

const path = '/api/v1/history';
type Sessions = { started_at_s: (number | null)[]; charge_time_s: number[]; energy_wh: number[] };
const none: Sessions = { started_at_s: [], charge_time_s: [], energy_wh: [] };
const one = (energy_wh: number, started_at_s: number | null = null, charge_time_s = 75): Sessions =>
  ({ started_at_s: [started_at_s], charge_time_s: [charge_time_s], energy_wh: [energy_wh] });

let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
});

afterEach(async () => {
  cleanup();
  await vi.advanceTimersByTimeAsync(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.unstubAllEnvs();
  vi.useRealTimers();
});

const state = (session_open: boolean, session_wh: number) => {
  const value = stateFixture('charging');
  Object.assign(value.energy, { session_open, session_wh });
  return value;
};

async function send(value = state(true, 5000)) {
  fake.ws.last.sendState(value);
  await vi.advanceTimersByTimeAsync(0);
}

/** The History tab, connected. */
async function show() {
  history.replaceState(null, '', '#history');
  fake.http.on('GET', '/api/v1/state', json(200, state(true, 5000)));
  render(App);
  await vi.advanceTimersByTimeAsync(0);
  fake.ws.last.accept();
  await send();
}

const reads = () => fake.http.requests.filter(request => request.path === path).length;
const main = () => within(screen.getByRole('main'));
const rows = () => main().queryAllByRole('listitem').map(row => row.textContent!.replace(/\s+/g, ' ').trim());

it('lists the sessions of the contract, newest first, under the note', async () => {
  fake.http.on('GET', path, json(200, answerFixture(path)));
  await show();
  expect(rows()).toEqual([expect.stringMatching(/^Unknown date ?0\.12 kWh Charging time ?1:15$/), expect.stringMatching(/12\.4 kWh Charging time ?2:05:10$/)]);
  expect(main().getByText('Charges under 0.1 kWh are left out. Time without the pauses.')).toBeTruthy();
  expect(main().queryByText('No charge yet')).toBeNull();
  expect(main().queryByRole('button')).toBeNull();
  vi.useRealTimers();
  expect((await axe.run(document.body, { rules: { 'color-contrast': { enabled: false } } })).violations).toEqual([]);
  vi.useFakeTimers();
});

it('scenario_narrow_phone_in_french', async () => {
  // The width is checked in a real browser: e2e/history.spec.ts.
  setLang('fr');
  fake.http.on('GET', path, json(200, one(12400, null, 90000)));
  await show();
  for (const text of ['Date inconnue', '12,4 kWh', '25:00:00']) expect(main().getByText(text)).toBeTruthy();
});

it('scenario_date_in_the_zone_of_the_browser', async () => {
  vi.stubEnv('TZ', 'Europe/Paris');
  fake.http.on('GET', path, json(200, one(5000, Date.UTC(2027, 4, 3, 23, 30) / 1000)));
  await show();
  expect(main().getByText('5/4/27, 1:30 AM')).toBeTruthy();
  setLang('fr');
  await tick();
  expect(main().getByText('04/05/2027 01:30')).toBeTruthy();
  expect(reads()).toBe(1);
});

it('scenario_no_session_yet', async () => {
  fake.http.on('GET', path, json(200, none));
  await show();
  expect(main().getByText('No charge yet')).toBeTruthy();
  expect(main().queryByRole('list')).toBeNull();
});

it('scenario_failed_read', async () => {
  fake.http.on('GET', path, apiError(503, 'busy'), json(200, none), apiError(503, 'busy'));
  await show();
  const failure = 'Request failed. Please try again later.';
  expect(main().getByText(failure)).toBeTruthy();
  expect(main().queryByText('No charge yet')).toBeNull();
  await send(state(false, 5000));
  expect(main().queryByText(failure)).toBeNull();
  // A later failure takes the place of the empty text too.
  await send(state(true, 6000));
  await send(state(false, 6000));
  expect(main().getByText(failure)).toBeTruthy();
  expect(main().queryByText('No charge yet')).toBeNull();
});

it('scenario_session_that_ends_while_the_tab_is_shown', async () => {
  fake.http.on('GET', path, json(200, none), json(200, one(5000)));
  await show();
  await send(state(false, 5000));
  expect(rows()).toEqual([expect.stringContaining('5 kWh')]);
  expect(reads()).toBe(2);
});

it('scenario_next_vehicle_at_once', async () => {
  fake.http.on('GET', path, json(200, none), json(200, one(5000)));
  await show();
  await send(state(true, 0));
  expect(rows()).toHaveLength(1);
  expect(reads()).toBe(2);
});

it('reads on opening and after a reconnection, never on a timer or for another state', async () => {
  fake.http.on('GET', path, json(200, none));
  await show();
  for (let wh = 5000; wh < 5010; wh++) {
    await vi.advanceTimersByTimeAsync(5000);
    await send(state(true, wh));
  }
  expect(reads()).toBe(1);
  fake.ws.last.drop();
  await vi.advanceTimersByTimeAsync(1000);
  fake.ws.last.accept();
  await send(state(true, 5010));
  expect(reads()).toBe(2);
  // Opened again.
  for (const hash of ['charge', 'history']) {
    history.replaceState(null, '', '#' + hash);
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await vi.advanceTimersByTimeAsync(0);
  }
  expect(reads()).toBe(3);
});
