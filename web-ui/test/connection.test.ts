import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createConnection } from '../src/lib/connection.svelte';
import type { ConnectionOptions } from '../src/lib/connection.svelte';
import { measurementView } from '../src/lib/health';
import { FakeFetch, apiError, json, networkError } from './fake/fetch';
import type { Reply } from './fake/fetch';
import { infoFixture, stateFixture } from './fake/fixtures';
import { FakeWebSocketServer } from './fake/websocket';

const STATE = '/api/v1/state';
const COMMAND = '/api/v1/commands/mode';
const LIMITS = '/api/v1/installer/limits';
const NOW = 1_800_000_000_000;
const advance = vi.advanceTimersByTimeAsync;

let visibility: DocumentVisibilityState;
let fetcher: FakeFetch;
let server: FakeWebSocketServer;
let store: ReturnType<typeof createConnection>;

function setup(boot = json(200, stateFixture('charging')), options: ConnectionOptions = {}) {
  fetcher = new FakeFetch().on('GET', STATE, boot);
  server = new FakeWebSocketServer();
  store = createConnection({ fetch: fetcher.fetch, WebSocket: server.WebSocket, random: () => 0.5, ...options });
}

function visible(value: boolean) {
  visibility = value ? 'visible' : 'hidden';
  document.dispatchEvent(new Event('visibilitychange'));
}

function online() {
  window.dispatchEvent(new Event('online'));
}

async function live() {
  await store.start();
  server.last.accept();
  server.last.sendState(stateFixture('charging'));
}

function expectGreyed(at: number) {
  expect(store.health.layer).toBe('browser');
  expect(store.health.greyedAsOfMs).toBe(at);
  expect(store.health.chargeCommands).toBe(false);
  expect(store.health.installerActions).toBe(false);
  expect(measurementView(store.health, store.latest!.measurements.current_ma)).toMatchObject({ show: 'greyed' });
}

function expectOnlyBootRead() {
  expect(fetcher.requests.map(({ method, path }) => [method, path])).toEqual([['GET', STATE]]);
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(NOW);
  visibility = 'visible';
  vi.spyOn(document, 'visibilityState', 'get').mockImplementation(() => visibility);
  setup();
});

afterEach(async () => {
  store.teardown();
  await advance(0);
  fetcher.verify();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

describe('OpenSpec 5.2 scenarios', () => {
  it('scenario_normal_start', async () => {
    setup(json(200, stateFixture('charging'), 500));
    const boot = store.start();
    window.dispatchEvent(new Event('pageshow'));
    online();
    visible(true);
    await advance(499);
    expectOnlyBootRead();
    expect(server.sockets).toHaveLength(0);
    await advance(1);
    await boot;
    expect(store.latest).toEqual(stateFixture('charging'));
    expect(store.latestAtMs).toBe(NOW + 500);
    expect(server.last.url).toMatch(/^ws:\/\/localhost(?::\d+)?\/api\/v1\/events$/);
    expect(store.info).toBeNull();

    server.last.accept();
    const update = stateFixture('link_down');
    const info = infoFixture();
    server.last.sendState(update);
    server.last.sendInfo(info);
    expect(store.latest).toEqual(update);
    expect(store.info).toEqual(info);
    await advance(5000);
    expectOnlyBootRead();
  });

  it('scenario_page_served_behind_a_tls_proxy', async () => {
    vi.stubGlobal('location', new URL('https://charger.local:8443/settings?lang=fr'));
    await store.start();
    expect(server.last.url).toBe('wss://charger.local:8443/api/v1/events');
  });

  it('scenario_resync_state_after_a_slow_period', async () => {
    await live();
    const before = store.latest;
    server.last.sendEvent(5000, { kind: 'controller_link_down' });
    expect(store.latest).toBe(before);
    await advance(8000);
    const resync = { ...stateFixture('link_down'), seq: 1 };
    server.last.sendState(resync, true);
    expect(store.latest).toEqual(resync);
    expect(store.latest).not.toBe(before);
    expect(store.latestAtMs).toBe(NOW + 8000);
    expect(store.health.layer).toBe('controller');
    const next = { ...stateFixture('modeOff'), seq: 0 };
    server.last.sendState(next);
    expect(store.latest).toEqual(next);
  });

  it('scenario_late_boot_response', async () => {
    setup(json(200, stateFixture('charging'), 500));
    const boot = store.start();
    expect(server.sockets).toHaveLength(0);
    document.dispatchEvent(new Event('freeze'));
    document.dispatchEvent(new Event('resume'));
    server.last.accept();
    const first = stateFixture('modeOff');
    server.last.sendState(first);
    expect(store.latest).toEqual(first);
    await advance(500);
    await boot;
    expect(store.latest).toEqual(first);
    expect(store.latestAtMs).toBe(NOW);
    expect(server.sockets).toHaveLength(1);
    expectOnlyBootRead();
  });

  it('scenario_nova_restarts_silently', async () => {
    await live();
    const original = server.last;
    await advance(11_999);
    expect(store.health.layer).toBe('charger');
    expect(server.sockets).toHaveLength(1);
    await advance(1);
    expectGreyed(NOW);
    expect(store.health.banner?.key).toBe('health.no_connection');
    expect(original.closedByClient).not.toBeNull();
    expect(server.sockets).toHaveLength(2);
    expectOnlyBootRead();
  });

  it('scenario_live_after_a_keepalive', async () => {
    await live();
    for (let i = 1; i <= 5; i++) {
      await advance(5000);
      expect(store.health.layer).toBe('charger');
      server.last.sendState(stateFixture('charging'));
      expect(store.latestAtMs).toBe(NOW + i * 5000);
      expect(store.health.chargeCommands).toBe(true);
      expect(store.health.banner).toBeNull();
    }
    expect(server.sockets).toHaveLength(1);
    expectOnlyBootRead();
  });

  it('scenario_reconnect_after_a_nova_restart', async () => {
    await live();
    let seen = store.streamGeneration;
    const resetPending = vi.fn();
    const observe = () => {
      if (seen !== store.streamGeneration) {
        seen = store.streamGeneration;
        resetPending();
      }
    };
    server.last.drop();
    expect(store.health.chargeCommands).toBe(false);
    server.last.accept();
    observe();
    expect(resetPending).not.toHaveBeenCalled();
    const restarted = { ...stateFixture('modeOff'), seq: 0 };
    server.last.sendState(restarted);
    observe();
    expect(store.latest).toEqual(restarted);
    expect(resetPending).toHaveBeenCalledTimes(1);
    server.last.sendState(restarted);
    observe();
    expect(resetPending).toHaveBeenCalledTimes(1);
    expectOnlyBootRead();
  });

  it('scenario_forgotten_tab', async () => {
    await live();
    const original = server.last;
    visible(false);
    for (let i = 0; i < 11; i++) {
      await advance(5000);
      original.sendState(stateFixture('charging'));
    }
    await advance(4999);
    expect(server.live).toEqual([original]);
    await advance(1);
    expect(original.closedByClient).not.toBeNull();
    expect(server.live).toHaveLength(0);
    online();
    await advance(60_000);
    expect(server.sockets).toHaveLength(1);
    visible(true);
    expect(server.sockets).toHaveLength(2);
    expectOnlyBootRead();
  });

  it.each([
    ['freeze', 'resume', () => document],
    ['pagehide', 'pageshow', () => window],
  ] as const)('suspends immediately on %s and reopens on %s', async (hide, show, target) => {
    await live();
    const original = server.last;
    target().dispatchEvent(new Event(hide));
    expect(original.closedByClient).not.toBeNull();
    online();
    await advance(60_000);
    expect(server.live).toHaveLength(0);
    expect(server.sockets).toHaveLength(1);
    target().dispatchEvent(new Event(show));
    expect(server.sockets).toHaveLength(2);
  });

  it('scenario_fifth_viewer', async () => {
    await store.start();
    const closed = vi.fn();
    server.last.addEventListener('close', closed);
    server.last.refuse();
    expect(closed.mock.calls[0]?.[0]).toMatchObject({ code: 1006, reason: '' });
    expectGreyed(NOW);
    expect(store.health.banner?.key).toBe('health.stream_refused');
    expect(server.sockets).toHaveLength(2);

    server.mode = 'refuse';
    server.last.refuse();
    await advance(15_000);
    expect(store.reason).toBe('refused');
    expectOnlyBootRead();
    server.mode = 'manual';
    online();
    server.last.accept();
    expect(store.reason).not.toBe('refused');
    expect(store.health.banner).toBeNull();
  });

  it('scenario_unit_down_at_reconnect', async () => {
    await live();
    await advance(5001);
    server.last.serverClose();
    server.last.refuse();
    expectGreyed(NOW);
    expect(store.health.banner?.key).toBe('health.no_connection');
    expect(store.retryAtMs).toBe(NOW + 6001);
    expectOnlyBootRead();
  });

  it('scenario_reopen_after_an_upload_refusal', async () => {
    await live();
    const ready = store.beginUpload();
    expect(server.last.closedByClient).not.toBeNull();
    await ready;
    store.endUpload('response');
    const reopening = server.last;
    await advance(1000);
    reopening.refuse();
    await advance(0);
    expect(server.sockets).toHaveLength(3);
    expect(server.last).not.toBe(reopening);
    expect(store.health.banner).toBeNull();
    expectGreyed(NOW);
    server.last.accept();
    server.last.sendState(stateFixture('charging'));
    expect(store.health.chargeCommands).toBe(true);
  });

  it('scenario_console_without_polling', async () => {
    const onConsole = vi.fn();
    const removeListener = store.onConsole(onConsole);
    await live();
    const boot = 'abba1234';
    const original = server.last;
    store.subscribe(null);
    expect(original.sentFrames).toEqual([{ console: {} }]);
    original.sendConsole('First line\n', { boot, next: 42 });
    expect(onConsole).toHaveBeenLastCalledWith(expect.objectContaining({ text: 'First line\n', boot, next: 42 }));
    for (let i = 0; i < 12; i++) {
      await advance(5000);
      if (i === 6) {
        original.drop();
        server.last.accept();
        expect(server.last.sentFrames).toEqual([{ console: { after: 42, boot } }]);
      }
      server.last.sendState(stateFixture('charging'));
    }
    expect(server.sockets).toHaveLength(2);
    store.unsubscribe();
    expect(server.last.sentFrames.at(-1)).toEqual({ console: null });
    server.last.sendConsole('Unsubscribed\n');
    expect(onConsole).toHaveBeenCalledTimes(1);
    removeListener();
    store.subscribe(null);
    server.last.sendConsole('Listener removed\n');
    expect(onConsole).toHaveBeenCalledTimes(1);
    expectOnlyBootRead();
  });

  it('scenario_before_the_first_stream_state', async () => {
    await store.start();
    expectGreyed(NOW);
    await advance(1000);
    server.last.accept();
    server.last.sendInfo(infoFixture());
    server.last.sendEvent(17, {});
    expectGreyed(NOW);
    expect(store.connection.lastMessageAtMs).toBeNull();
    await expect(store.api.get(STATE)).rejects.toMatchObject({ code: 'not_sent' });
    await expect(store.api.command(COMMAND)).rejects.toMatchObject({ code: 'not_sent' });
    await expect(store.api.installer('GET', LIMITS)).rejects.toMatchObject({ code: 'not_sent' });
    expectOnlyBootRead();
    server.last.sendState(stateFixture('charging'));
    expect(store.health.chargeCommands).toBe(true);
    expect(store.health.installerActions).toBe(true);
  });

  it('scenario_phone_back_online_during_an_upload', async () => {
    await live();
    visible(false);
    const ready = store.beginUpload();
    online();
    visible(true);
    window.dispatchEvent(new Event('pageshow'));
    await ready;
    online();
    visible(true);
    await advance(30_000);
    expect(server.sockets).toHaveLength(1);
    expect(server.live).toHaveLength(0);
    expect(store.health.chargeCommands).toBe(false);
    store.endUpload();
    store.endUpload();
    online();
    expect(server.sockets).toHaveLength(2);
    expectOnlyBootRead();
  });
});

describe('connection boundaries and races', () => {
  it.each([
    [4999, 'refused'],
    [5000, 'lost'],
  ])('classifies a failed attempt started %i ms after the last HTTP response', async (age, reason) => {
    await live();
    await advance(age);
    server.last.drop();
    await advance(1000); // Measure freshness at the start of the attempt, not at the error.
    server.last.refuse();
    expect(store.reason).toBe(reason);
  });

  it.each([
    [apiError(503, 'busy'), 'refused'],
    [networkError(), 'lost'],
  ] as [Reply, string][])('uses any HTTP response as reachability evidence (%j)', async (answer, reason) => {
    fetcher.on('GET', LIMITS, answer);
    await live();
    await advance(5001);
    const request = store.api.installer('GET', LIMITS).catch(() => undefined);
    await advance(0);
    await request;
    server.last.drop();
    server.last.refuse();
    expect(store.reason).toBe(reason);
  });

  it('clears refusal after a network failure during a pending upgrade', async () => {
    fetcher.on('GET', LIMITS, { kind: 'network_error' });
    await live();
    const request = store.api.installer('GET', LIMITS).catch(() => undefined);
    server.last.drop();
    server.last.refuse();
    expect(store.reason).toBe('refused');
    const revalidate = vi.spyOn(store.api, 'revalidate');
    await advance(0);
    await request;
    expect(store.reason).toBe('lost');
    // The health change revalidates immediately, and the API queue revalidates again when the request settles.
    expect(revalidate).toHaveBeenCalledTimes(2);
    await advance(1000);
    server.last.refuse();
    expect(store.reason).toBe('lost');
  });

  it('keeps refusal across suspension until a socket opens', async () => {
    await store.start();
    server.last.refuse();
    server.last.refuse();
    window.dispatchEvent(new Event('pagehide'));
    await advance(6000);
    window.dispatchEvent(new Event('pageshow'));
    server.last.refuse();
    expect(store.reason).toBe('refused');
    online();
    server.last.accept();
    expect(store.reason).toBe('waiting');
  });

  it('sends a supplied console cursor on first open and does not resubscribe after unsubscribe', async () => {
    const cursor = { after: 12, boot: '0123abcd', extra: 'ignored' };
    store.subscribe(cursor);
    await store.start();
    expect(server.last.sentFrames).toEqual([]);
    server.last.accept();
    expect(server.last.sentFrames).toEqual([{ console: { after: 12, boot: '0123abcd' } }]);
    store.unsubscribe();
    expect(server.last.sentFrames.at(-1)).toEqual({ console: null });
    server.last.drop();
    server.last.accept();
    expect(server.last.sentFrames).toEqual([]);
  });

  it('uses the single silent retry after a quick resume, then applies backoff', async () => {
    await live();
    document.dispatchEvent(new Event('freeze'));
    await advance(100);
    document.dispatchEvent(new Event('resume'));
    server.last.refuse();
    expect(store.health.banner).toBeNull();
    await advance(0);
    expect(server.sockets).toHaveLength(3);
    server.last.refuse();
    expect(store.health.banner?.key).toBe('health.stream_refused');
    await advance(999);
    expect(server.sockets).toHaveLength(3);
    await advance(1);
    expect(server.sockets).toHaveLength(4);
  });

  it.each([
    [2999, null],
    [3000, 'health.stream_refused'],
  ])('evaluates a failure %i ms after the deliberate close', async (delay, key) => {
    await live();
    await store.beginUpload();
    store.endUpload('response');
    await advance(delay);
    server.last.refuse();
    expect(store.health.banner?.key ?? null).toBe(key);
  });

  it('uses the one-shot grace for a page reloaded a moment ago', async () => {
    vi.stubGlobal('performance', {
      timeOrigin: NOW - 500,
      getEntriesByType: () => [{ type: 'reload' }],
    });
    await store.start();
    server.last.refuse();
    expect(store.health.banner).toBeNull();
    await advance(0);
    expect(server.sockets).toHaveLength(2);
    server.last.refuse();
    expect(store.health.banner?.key).toBe('health.stream_refused');
    expect(store.retryAtMs).toBe(NOW + 1000);
  });

  it('uses the retry ladder, clamps positive jitter at 10 s, and resets on open', async () => {
    setup(undefined, { random: () => 1 });
    await store.start();
    server.last.refuse();
    expect(server.sockets).toHaveLength(2);
    for (const [index, delay] of [1200, 2400, 4800, 9600, 10_000, 10_000].entries()) {
      server.last.refuse();
      expect(store.retryAtMs).toBe(Date.now() + delay);
      await advance(delay - 1);
      expect(server.sockets).toHaveLength(index + 2);
      await advance(1);
      expect(server.sockets).toHaveLength(index + 3);
    }
    server.last.accept();
    server.last.serverClose();
    expect(server.sockets).toHaveLength(9);
    server.last.refuse();
    expect(store.retryAtMs).toBe(Date.now() + 1200);
  });

  it('allows negative jitter on backoff', async () => {
    setup(undefined, { random: () => 0 });
    await store.start();
    server.last.refuse();
    server.last.refuse();
    expect(store.retryAtMs).toBe(NOW + 800);
    await advance(799);
    expect(server.sockets).toHaveLength(2);
    await advance(1);
    expect(server.sockets).toHaveLength(3);
  });

  it('does not interrupt the backoff with a delayed GET after resume', async () => {
    setup(json(200, stateFixture('charging'), 500));
    const boot = store.start();
    document.dispatchEvent(new Event('freeze'));
    document.dispatchEvent(new Event('resume'));
    server.last.refuse();
    server.last.refuse();
    expect(store.retryAtMs).toBe(NOW + 1000);
    await advance(500);
    await boot;
    expect(store.latest).toEqual(stateFixture('charging'));
    expect(server.sockets).toHaveLength(2);
    expect(store.retryAtMs).toBe(NOW + 1000);
    await advance(500);
    expect(server.sockets).toHaveLength(3);
  });

  it('expedites one pending retry on online or visibility, and cancels its original timer', async () => {
    await store.start();
    server.last.refuse();
    server.last.refuse();
    expect(store.retryAtMs).toBe(NOW + 1000);
    online();
    online();
    expect(server.sockets).toHaveLength(3);
    expect(store.retryAtMs).toBeNull();
    server.last.refuse();
    visible(false);
    visible(true);
    expect(server.sockets).toHaveLength(4);
    await advance(2100);
    expect(server.sockets).toHaveLength(4);
  });

  it.each([
    ['visible', () => { visible(false); visible(true); }],
    ['online', () => online()],
  ])('restarts the retry ladder at 1 s when the page is %s again after a long outage', async (_, wake) => {
    await store.start();
    server.last.refuse();
    for (const delay of [1000, 2000, 4000, 8000]) {
      server.last.refuse();
      expect(store.retryAtMs).toBe(Date.now() + delay);
      await advance(delay);
    }
    server.last.refuse();
    expect(store.retryAtMs).toBe(Date.now() + 10_000);
    const sockets = server.sockets.length;
    wake();
    expect(server.sockets).toHaveLength(sockets + 1);
    server.last.refuse();
    expect(store.retryAtMs).toBe(Date.now() + 1000);
    await advance(1000);
    server.last.refuse();
    expect(store.retryAtMs).toBe(Date.now() + 2000);
  });

  it('keeps transport live on info, events and console without changing the state timestamp', async () => {
    await live();
    store.subscribe(null);
    await advance(11_999);
    server.last.sendInfo(infoFixture());
    await advance(11_999);
    server.last.sendEvent(5, {});
    await advance(11_999);
    server.last.sendConsole('line\n');
    await advance(11_999);
    expect(store.health.chargeCommands).toBe(true);
    expect(store.latestAtMs).toBe(NOW);
    await advance(1);
    expectGreyed(NOW);
  });

  it('drops queued work on loss and keeps reads and installer actions on a controller fault', async () => {
    fetcher.on('GET', LIMITS, json(200, {}, 200));
    await live();
    const inFlight = store.api.installer('GET', LIMITS);
    const dropped = expect(store.api.command(COMMAND)).rejects.toMatchObject({ code: 'not_sent' });
    server.last.sendState(stateFixture('link_down'));
    await dropped;
    const stillAllowed = store.api.installer('GET', LIMITS);
    const losesStream = expect(stillAllowed).rejects.toMatchObject({ code: 'not_sent' });
    server.last.drop();
    await losesStream;
    await advance(200);
    await inFlight;
    expect(fetcher.sent('GET', LIMITS)).toHaveLength(1);
    expect(fetcher.sent('POST', COMMAND)).toHaveLength(0);
  });

  it('ignores a stale socket callback even before the old close event completes', async () => {
    await live();
    const old = server.last;
    document.dispatchEvent(new Event('freeze'));
    document.dispatchEvent(new Event('resume'));
    server.last.accept();
    const fresh = stateFixture('modeOff');
    server.last.sendState(fresh);
    old.sendState(stateFixture('link_down'));
    old.sendInfo({ build: 'stale' });
    await advance(0);
    expect(store.latest).toEqual(fresh);
    expect(store.info).toBeNull();
    expect(server.sockets).toHaveLength(2);
  });

  it('does not reopen until the closing socket finishes even if endUpload arrives first', async () => {
    await live();
    const original = server.last;
    const resolved = vi.fn();
    const ready = store.beginUpload();
    expect(store.beginUpload()).toBe(ready);
    void ready.then(resolved);
    store.endUpload('response');
    online();
    expect(server.sockets).toHaveLength(1);
    expect(resolved).not.toHaveBeenCalled();
    await ready;
    expect(original.readyState).toBe(original.CLOSED);
    expect(resolved).toHaveBeenCalledTimes(1);
    expect(server.sockets).toHaveLength(2);
  });

  it('waits for the HTTP request already sent and drops every queued request before uploading', async () => {
    fetcher.on('GET', LIMITS, json(200, {}, 200));
    await live();
    const inFlight = store.api.installer('GET', LIMITS);
    const queued = expect(store.api.installer('GET', LIMITS)).rejects.toMatchObject({ code: 'not_sent' });
    const resolved = vi.fn();
    const ready = store.beginUpload().then(resolved);
    await queued;
    await advance(199);
    expect(server.live).toHaveLength(0);
    expect(resolved).not.toHaveBeenCalled();
    await advance(1);
    await inFlight;
    await ready;
    expect(resolved).toHaveBeenCalledTimes(1);
    expect(fetcher.sent('GET', LIMITS)).toHaveLength(1);
  });

  it('cancels backoff for an upload and defers the reopen if suspended at upload completion', async () => {
    await live();
    server.last.drop();
    server.last.refuse();
    expect(store.retryAtMs).toBe(NOW + 1000);
    await store.beginUpload();
    window.dispatchEvent(new Event('pagehide'));
    await advance(30_000);
    expect(server.sockets).toHaveLength(2);
    store.endUpload('network_error');
    online();
    expect(server.sockets).toHaveLength(2);
    window.dispatchEvent(new Event('pageshow'));
    expect(server.sockets).toHaveLength(3);
  });

  it('cleans up timers and listeners on teardown while a GET is pending', async () => {
    setup(json(200, stateFixture('charging'), 500));
    visible(false);
    const boot = store.start();
    store.teardown();
    visible(true);
    online();
    document.dispatchEvent(new Event('resume'));
    window.dispatchEvent(new Event('pageshow'));
    await advance(65_000);
    await boot;
    expect(server.sockets).toHaveLength(0);
    expect(store.latest).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    expectOnlyBootRead();
  });

  it('feeds every info to the build check, closes the stream, and reloads once', async () => {
    const reload = vi.fn();
    setup(undefined, { reload });
    await live();
    const reference = infoFixture();
    server.last.sendInfo(reference);
    server.last.sendInfo({ ...reference, hostname: 'renamed' });
    expect(store.info?.hostname).toBe('renamed');
    expect(reload).not.toHaveBeenCalled();
    server.last.drop();
    server.last.accept();
    server.last.sendInfo(reference);
    expect(reload).not.toHaveBeenCalled();
    const changed = { ...reference, build: 'after-ota' };
    server.last.sendInfo(changed);
    expect(reload).toHaveBeenCalledTimes(1);
    expect(store.info).toEqual(changed);
    expect(server.last.closedByClient).not.toBeNull();
    server.last.sendInfo({ ...changed, build: 'later' });
    online();
    await advance(20_000);
    expect(server.sockets).toHaveLength(2);
    expect(reload).toHaveBeenCalledTimes(1);
    expectOnlyBootRead();
  });
});

describe('silent peer (review 9.3)', () => {
  it('scenario_silent_boot_read_does_not_hold_the_stream', async () => {
    setup({ kind: 'silence' });
    const started = store.start();
    await advance(14_999);
    expect(server.sockets).toHaveLength(0);
    await advance(1);
    await started;
    expect(server.sockets).toHaveLength(1);
    server.last.accept();
    server.last.sendState(stateFixture('charging'));
    expect(store.health.layer).toBe('charger');
    expectOnlyBootRead();
  });
});

describe('installer access across requests', () => {
  const credentials = { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 };
  const login = '/api/v1/auth/login';

  it('discards a late login success if the unit has since entered recovery', async () => {
    await live();
    fetcher.on('POST', login, json(200, credentials, 200));
    const pending = store.installer.submit('sample');
    server.last.sendState(stateFixture('recovery_required'));
    await advance(200);
    await pending;
    expect(store.installer.status).toBe('recovery_required');
    expect(store.installer.unlocked).toBe(false);
    expect(store.api.hasToken).toBe(false);
  });

  it('revokes access on a resource 401 and never sends its queued authenticated write', async () => {
    await live();
    fetcher.on('POST', login, json(200, credentials)).on('GET', LIMITS, apiError(401, 'unauthorized'));
    await store.installer.submit('sample');
    expect(store.installer.unlocked).toBe(true);
    const read = expect(store.api.installer('GET', LIMITS)).rejects.toMatchObject({ status: 401 });
    const queued = expect(store.api.installer('PUT', LIMITS, {})).rejects.toMatchObject({ code: 'not_sent' });
    await Promise.all([read, queued]);
    expect(fetcher.sent('PUT', LIMITS)).toHaveLength(0);
    expect(store.api.hasToken).toBe(false);
    expect(store.installer.unlocked).toBe(false);
    expect(store.installer.notice).toBe('ended');
  });

  it('forgets the token immediately on lock even when the answer is lost', async () => {
    await live();
    fetcher.on('POST', login, json(200, credentials)).on('POST', '/api/v1/auth/logout', networkError());
    await store.installer.submit('sample');
    const pending = store.installer.lock();
    expect(store.api.hasToken).toBe(false);
    await advance(1);
    await pending;
    expect(store.installer.notice).toBe('lock_failed');
    expect(store.api.hasToken).toBe(false);
  });
});
