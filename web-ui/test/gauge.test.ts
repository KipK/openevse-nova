// Change m3-charge-gauge: the status block shows the progress of the charge and the state.
import { cleanup, render } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { progress, scene, stateTone } from '../src/lib/charge';
import { setLang } from '../src/lib/i18n.svelte';
import { apiError, fixtures, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

type Over = Record<string, Json>;
const charging = (over: Over = {}) => ({ ...stateFixture('charging'), ...over });
const soc = { soc_pct: 62, soc_age_s: 30 };
const energy = { target_wh: 10000, used_wh: 4200, reached: false };

describe('progress', () => {
  it.each<[string, Over, ReturnType<typeof progress>]>([
    ['battery with a limit', { vehicle: soc, session_limit: { target_soc_pct: 80, reached: false } }, { percent: 62, mark: 80 }],
    ['battery above its limit', { vehicle: { soc_pct: 85 }, session_limit: { target_soc_pct: 80, reached: false } }, { percent: 85, mark: 80 }],
    ['battery without a limit', { vehicle: soc }, { percent: 62, mark: null }],
    ['battery and an energy limit', { vehicle: soc, session_limit: energy }, { percent: 62, mark: null }],
    ['energy limit without a battery value', { session_limit: energy }, { percent: 42, mark: null }],
    ['time limit', { session_limit: { target_s: 7200, used_s: 1800, reached: false } }, { percent: 25, mark: null }],
    ['range limit', { vehicle: { ...soc, range_km: 240 }, session_limit: { target_range_km: 300, reached: false } }, { percent: 80, mark: null }],
    ['range above its target', { vehicle: { range_km: 312 }, session_limit: { target_range_km: 300, reached: false } }, { percent: 100, mark: null }],
    ['range limit without the range', { vehicle: { ...soc, range_km: null }, session_limit: { target_range_km: 300, reached: false } }, null],
    ['nothing to follow', { vehicle: null }, null],
    ['only a range', { vehicle: { range_km: 240 } }, null],
    ['battery value lost', { vehicle: { soc_pct: null }, session_limit: { target_soc_pct: 80, reached: false } }, null],
    ['old battery value', { vehicle: { soc_pct: 62, soc_age_s: 10800 } }, { percent: 62, mark: null }],
    ['empty battery', { vehicle: { soc_pct: 0 } }, { percent: 0, mark: null }],
    ['target of zero', { session_limit: { target_wh: 0, used_wh: 0, reached: false } }, null],
    ['unplugged', { vehicle: soc, session_limit: energy, vehicle_connected: false }, null],
    ['vehicle unknown', { vehicle: soc, vehicle_connected: null }, null],
  ])('%s', (_, over, expected) => {
    expect(progress(charging({ vehicle_connected: true, ...over }))).toEqual(expected);
  });
});

describe('scene and tone', () => {
  // A state of the contract for each icon and colour.
  const expected: Record<string, string> = {
    charging: 'charge accent', vehicle: 'charge accent', cableLimited: 'charge warning', fresh: 'plug idle', claimed: 'plug idle',
    modeOff: 'pause idle', paused_mode_off: 'pause idle', paused_external: 'pause info', paused_user_pause: 'pause info',
    sheddingActive: 'shedding warning', sheddingFallback: 'shedding warning',
    solarHolding: 'solar accent', solarWaiting: 'solar info', solarNoData: 'solar warning',
    scheduleWaiting: 'schedule info', scheduleInSlot: 'charge accent', scheduleSunOutsideWaiting: 'solar info',
    boostTimed: 'boost accent', boostStarting: 'boost info', boostLimitReached: 'flag info',
    session_limit_reached_energy: 'flag info', vehicle_limit_reached: 'flag info', session_limit_waiting: 'plug idle',
    status_connected: 'vehicle info', status_disconnected: 'plug idle', status_disabled: 'pause info', fault: 'fault fault',
  };
  const hindered = ['cableLimited', 'sheddingActive', 'sheddingFallback', 'solarNoData'];
  it.each(Object.entries(expected))('%s: %s', (name, look) => {
    const state = stateFixture(name);
    expect(`${scene(state)} ${stateTone(state, hindered.includes(name))}`).toBe(look);
  });

  it('shows missing data without a live state', () => { expect(scene(null)).toBe('offline'); });

  it('a fault comes before an unplugged car, and an unplugged car before the mode', () => {
    expect(scene(charging({ status: stateFixture('fault').status, vehicle_connected: false }))).toBe('fault');
    const away = { ...stateFixture('solarWaiting'), vehicle_connected: false };
    expect([scene(away), stateTone(away, false)]).toEqual(['plug', 'idle']);
  });

  it('what hinders the charge leaves an unplugged car neutral, a fault does not', () => {
    const away = stateFixture('status_disconnected');
    expect(stateTone(away, true)).toBe('idle');
    expect(stateTone({ ...away, closed_gates: ['controller_fault'] }, true)).toBe('fault');
  });

  it('a closed fault gate is a fault, and the schedule icon needs the schedule alone', () => {
    const waiting = stateFixture('scheduleWaiting');
    expect(scene({ ...waiting, closed_gates: ['controller_fault'] })).toBe('fault');
    expect(scene({ ...waiting, closed_gates: ['schedule', 'heartbeat_unavailable'] })).toBe('pause');
  });

  it('scenario_mode_off_while_charging', () => {
    const state = charging({ mode: 'off' });
    expect([scene(state), stateTone(state, false)]).toEqual(['charge', 'accent']);
  });
});

describe('the status block', () => {
  let fake: FakeApi;
  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    setLang('en');
    fake = installFakeApi();
  });
  afterEach(async () => {
    cleanup();
    await vi.advanceTimersByTimeAsync(0);
    fake.uninstall();
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  const card = () => document.querySelector('.status-card')!;
  const widths = () => [...card().querySelectorAll<HTMLElement>('.fill')].map(fill => fill.style.width);
  const facts = () => document.querySelector('.facts')!.textContent!.replace(/\s/g, '');
  async function start(state: Json) {
    fake.http.on('GET', '/api/v1/state', json(200, state));
    render(App);
    await vi.advanceTimersByTimeAsync(0);
    fake.ws.last.accept();
    await send(state);
  }
  async function send(state: Json) {
    fake.ws.last.sendState(state);
    await tick();
  }

  it('scenario_battery_with_a_limit, then nothing to follow, unplugged and the link down', async () => {
    const battery = charging({ vehicle_connected: true, vehicle: soc, session_limit: { target_soc_pct: 80, reached: false } });
    await start(battery);
    expect(widths()).toEqual(['62%', '80%']);
    expect(facts()).toContain('62/80%');
    expect(card().classList.contains('partial')).toBe(true);

    await send({ ...battery, vehicle: null, session_limit: energy });
    expect(widths()).toEqual(['42%']);

    for (const plain of [
      charging(), { ...battery, status: stateFixture('status_disconnected').status, vehicle_connected: false },
      { ...battery, link: 'down' }, { ...battery, status: stateFixture('stalled').status },
    ]) {
      await send(plain);
      expect(widths()).toEqual([]);
      expect(card().classList.contains('partial')).toBe(false);
    }
    for (const [name, tone] of [['link_down', 'fault'], ['stalled', 'fault'], ['link_syncing', 'info']] as const) {
      await send(stateFixture(name));
      expect(card().classList.contains(tone), name).toBe(true);
    }
  });

  it('scenario_lasting_notice: the banner warns and the charge stays green, unless something limits or blocks it', async () => {
    const notice = { warnings: ['ap_password_default'] };
    const level = () => document.querySelector('.banner')!.classList.contains('warning');
    await start(charging(notice));
    expect([level(), card().classList.contains('accent')]).toEqual([true, true]);
    await send({ ...stateFixture('paused_user_pause'), ...notice });
    expect([level(), card().classList.contains('info')]).toEqual([true, true]);
    for (const state of [stateFixture('cableLimited'), stateFixture('sheddingActive'), stateFixture('solarNoData'),
      stateFixture('paused_gate'), charging({ closed_gates: ['heartbeat_unavailable'] })]) {
      await send(state);
      expect([level(), card().classList.contains('warning')]).toEqual([true, true]);
    }
  });

  it('scenario_connection_lost: no progress, and the icon of missing data', async () => {
    await start(charging({ vehicle_connected: true, vehicle: soc }));
    const icon = () => card().querySelector('.scene path')!.getAttribute('d');
    const charge = icon();
    expect(widths()).toEqual(['62%']);
    fake.ws.last.serverClose();
    await vi.advanceTimersByTimeAsync(0);
    expect(widths()).toEqual([]);
    expect(card().classList.contains('old')).toBe(true);
    expect(icon()).not.toBe(charge);
  });

  it('every state of the contract draws an icon hidden from screen readers', async () => {
    fake.http.on('GET', '/api/v1/schedule', apiError(503, 'busy'));
    await start(charging());
    for (const [name, state] of Object.entries(fixtures.states)) {
      if (state.installer.pin_status === 'unclaimed' || state.installer.commissioned === false) continue;
      await send(stateFixture(name));
      const icon = card().querySelector('.scene svg')!;
      expect(icon.getAttribute('aria-hidden'), name).toBe('true');
      expect(icon.querySelector('path')!.getAttribute('d'), name).toBeTruthy();
    }
  });
});
