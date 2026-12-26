// @vitest-environment jsdom
import { cleanup, fireEvent, render } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { quantities } from '../src/lib/mqtt';
import { infoFixture, installFakeApi, json, stateFixture, type FakeApi } from './fake';

const advance = vi.advanceTimersByTimeAsync;
const READ_EVERY = 5000;
// The page opens between two ticks of the page's clock, and states arrive at a pace of their own.
const OPENED_AT = 300;
const STATE_EVERY = 1700;
let fake: FakeApi;
let startedAt = 0;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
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
});

/** The true age of every value: 2 s when the application starts. */
const age = () => 2000 + Date.now() - startedAt;

function state() {
  const snapshot = stateFixture('sheddingActive');
  for (const field of ['current_ma', 'power_w', 'temperature_ddegc']) {
    snapshot.measurements[field] = { value: 1000, age_ms: age(), stale: true };
  }
  snapshot.shedding.inputs = { grid_power: { status: 'live', value_milli: 3_000_000, age_ms: age(), retained: false } };
  return snapshot;
}

function readings(age_ms: number) {
  return {
    ...Object.fromEntries(quantities.map(quantity => [`${quantity}_topic`, ''])), grid_power_topic: 'meter/power', use_retained: false,
    mqtt_state: 'connected',
    readings: { ...Object.fromEntries(quantities.map(quantity => [quantity, null])), grid_power: { value_milli: 3_000_000, age_ms } },
  };
}

function mqtt(age_ms: number) {
  return {
    enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova', home_assistant: false, accept_commands: false, password_set: false,
    status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: age_ms, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
  };
}

async function open(hash: string) {
  startedAt = Date.now();
  // The age that Nova would give at each read of the page.
  const reads = [0, 1, 2, 3].map(n => 2000 + OPENED_AT + n * READ_EVERY);
  fake.http.on('GET', '/api/v1/state', json(200, state()))
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', '/api/v1/installer/measurements', ...(hash === '#mqtt' ? [json(200, readings(0))] : reads.map(ms => json(200, readings(ms)))))
    .on('GET', '/api/v1/installer/mqtt', ...reads.map(ms => json(200, mqtt(ms))))
    .on('GET', '/api/v1/installer/shedding',
      json(200, { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 }))
    .on('GET', '/api/v1/installer/solar', json(200, { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 90 }))
    .on('GET', '/api/v1/installer/limits', json(200, { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false }));
  history.replaceState(null, '', '#installer');
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state());
  fake.ws.last.sendInfo(infoFixture());
  await advance(0);
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await advance(OPENED_AT);
  history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  for (let i = 0; i < 4; i++) await advance(0);
}

/** The first age on the page, in seconds. */
function shown() {
  const [, minutes, seconds] = document.querySelector('main')!.textContent!.match(/(\d+):(\d\d) (?:ago|old)/)!;
  return Number(minutes) * 60 + Number(seconds);
}

describe('ages of values', () => {
  it.each(['#charge', '#status', '#measurements', '#mqtt', '#shedding'])('go up by one every second, whenever answers arrive (%s)', async hash => {
    await open(hash);
    const changes: { at: number; value: number }[] = [];
    let last = shown();
    for (let ms = 100; ms <= 12_000; ms += 100) {
      if (ms % STATE_EVERY === 0) fake.ws.last.sendState(state());
      await advance(100);
      const value = shown();
      expect(Math.abs(value * 1000 - age())).toBeLessThanOrEqual(2000);
      if (value !== last) changes.push({ at: Date.now() - startedAt, value });
      last = value;
    }
    expect(changes).toHaveLength(12);
    for (const [i, change] of changes.entries()) {
      expect(change).toEqual({ at: (i + 1) * 1000, value: changes[0]!.value + i });
    }
  });

  it.each(['#measurements', '#mqtt', '#shedding'])('stand still once Nova is lost, without a jump back (%s)', async hash => {
    await open(hash);
    await advance(3700);
    fake.ws.last.sendState(state());
    await advance(100);
    const before = shown();
    fake.ws.last.drop();
    await advance(0);
    const frozen = shown();
    expect(Math.abs(frozen - before)).toBeLessThanOrEqual(1);
    await advance(5000);
    expect(shown()).toBe(frozen);
  });
});
