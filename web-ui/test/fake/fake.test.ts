import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  apiError,
  fixtures,
  infoFixture,
  installFakeApi,
  json,
  networkError,
  outcomeUnknown,
  silence,
  stateFixture,
  tooManyClients,
  type FakeApi,
} from './index';
import openapi from '../../../api/openapi.yaml?raw';
import { parse } from 'yaml';

const doc = parse(openapi);
const enumOf = (schema: string): string[] => doc.components.schemas[schema].enum;

describe('fixtures', () => {
  it('derive from the contract: every sample has a schema and a name', () => {
    expect(fixtures.samples.length).toBeGreaterThan(30);
    for (const s of fixtures.samples) expect(doc.components.schemas).toHaveProperty([s.schema]);
  });

  it('cover every link state, controller status, paused_by, warning and PIN status', () => {
    const states = Object.values(fixtures.states);
    const seen = <T>(pick: (s: any) => T): Set<T> => new Set(states.map(pick));
    for (const link of enumOf('LinkStatus')) expect(seen((s) => s.link), link).toContain(link);
    for (const kind of doc.components.schemas.Status.properties.kind.enum) expect(seen((s) => s.status.kind), kind).toContain(kind);
    for (const reason of doc.components.schemas.Status.properties.paused_by.enum.filter((v: unknown) => v)) {
      expect(seen((s) => s.status.paused_by), reason).toContain(reason);
    }
    for (const warning of enumOf('StateWarning')) expect(new Set(states.flatMap((s) => s.warnings)), warning).toContain(warning);
    for (const pin of enumOf('PinStatus')) expect(seen((s) => s.installer.pin_status), pin).toContain(pin);
  });

  it('keeps the invariants the UI relies on', () => {
    for (const [name, s] of Object.entries<any>(fixtures.states)) {
      const caps = Object.values<number | null>(s.limits.caps).filter((c): c is number => c !== null);
      // permitted_ma is the minimum of the active caps (the contract's Caps description); a closed installer record has no cap
      if (s.vehicle_wake === 'short') caps.push(8000);
      if (caps.length) expect(Math.min(...caps), name).toBe(s.limits.permitted_ma);
      expect(['claimed', 'unclaimed', 'recovery_required']).toContain(s.installer.pin_status);
    }
  });

  it('returns a fresh copy each time', () => {
    stateFixture('charging').mode = 'off';
    expect(stateFixture('charging').mode).toBe('normal');
    expect(infoFixture().hostname).toBeTypeOf('string');
  });

  it('rejects an unknown fixture name', () => {
    expect(() => stateFixture('nope')).toThrow(/no state fixture 'nope'/);
  });
});

describe('fake fetch', () => {
  let api: FakeApi;
  beforeEach(() => {
    api = installFakeApi();
  });
  afterEach(() => {
    vi.useRealTimers();
    api.uninstall();
  });

  it('answers a scripted GET with the fixture and records the request', async () => {
    api.http.on('GET', '/api/v1/state', json(200, stateFixture('charging')));
    const res = await fetch('/api/v1/state', { headers: { Accept: 'application/json' } });
    expect(res.status).toBe(200);
    expect((await res.json()).status.kind).toBe('charging');
    expect(api.http.requests).toEqual([{ method: 'GET', path: '/api/v1/state', headers: { accept: 'application/json' }, body: null }]);
  });

  it('plays replies in order and repeats the last', async () => {
    api.http.on('POST', '/api/v1/mode', json(202), outcomeUnknown());
    const statuses: number[] = [];
    for (let i = 0; i < 3; i++) statuses.push((await fetch('/api/v1/mode', { method: 'POST', body: '{}' })).status);
    expect(statuses).toEqual([202, 504, 504]);
  });

  it('scripts 503 too_many_clients, 504 and a network error', async () => {
    api.http.on('GET', '/a', tooManyClients()).on('GET', '/b', outcomeUnknown()).on('GET', '/c', networkError());
    const a = await fetch('/a');
    expect([a.status, (await a.json()).error.code]).toEqual([503, 'too_many_clients']);
    const b = await fetch('/b');
    expect([b.status, (await b.json()).error.code]).toEqual([504, 'outcome_unknown']);
    await expect(fetch('/c')).rejects.toThrow(TypeError);
    expect(apiError(409, 'busy', { retry_after_s: 2 })).toEqual({ kind: 'json', status: 409, body: { error: { code: 'busy', retry_after_s: 2 } }, delayMs: undefined });
  });

  it('delays a GET', async () => {
    vi.useFakeTimers();
    api.http.on('GET', '/slow', json(200, {}, 3000));
    let done = false;
    const pending = fetch('/slow').then(() => (done = true));
    await vi.advanceTimersByTimeAsync(2999);
    expect(done).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    await pending;
    expect(done).toBe(true);
  });

  it('keeps silent until the request is aborted', async () => {
    api.http.on('GET', '/quiet', silence()).on('GET', '/next', json(200, {}));
    const controller = new AbortController();
    const pending = fetch('/quiet', { signal: controller.signal });
    controller.abort();
    await expect(pending).rejects.toMatchObject({ name: 'AbortError' });
    // the abort freed the slot: no overlap with the next request
    expect((await fetch('/next')).status).toBe(200);
  });

  // I13: the fake API fails a test on two overlapping HTTP requests
  it('fails a test on two overlapping requests', async () => {
    api.http.on('GET', '/one', json(200, {}, 100)).on('GET', '/two', json(200, {}));
    vi.useFakeTimers();
    const first = fetch('/one');
    await expect(fetch('/two')).rejects.toThrow('overlapping');
    await vi.advanceTimersByTimeAsync(100);
    await first;
    expect(() => api.http.verify()).toThrow(/two requests in flight \(I13\): GET \/one and GET \/two/);
    api.http.violations.length = 0; // this test is the one that expects it
  });

  it('applies one at a time to Nova only: another host runs beside it, and two Nova requests still fail', async () => {
    const help = 'https://raw.githubusercontent.com/a.md';
    api.http.on('GET', help, silence()).on('GET', '/one', json(200, {}, 100)).on('GET', '/two', json(200, {}));
    vi.useFakeTimers();
    const controller = new AbortController();
    const away = fetch(help, { signal: controller.signal });
    const first = fetch('/one');
    expect(api.http.violations).toEqual([]);
    await expect(fetch('/two')).rejects.toThrow('overlapping');
    controller.abort();
    await expect(away).rejects.toMatchObject({ name: 'AbortError' });
    await vi.advanceTimersByTimeAsync(100);
    await first;
    expect(api.http.sent('GET', help)).toHaveLength(1);
    expect(api.http.violations).toHaveLength(1);
    api.http.violations.length = 0;
  });

  it('allows requests one after the other', async () => {
    api.http.on('GET', '/one', json(200, {})).on('GET', '/two', json(200, {}));
    await fetch('/one');
    await fetch('/two');
    expect(() => api.http.verify()).not.toThrow();
  });

  it('fails on a request nobody scripted', async () => {
    await expect(fetch('/api/v1/info')).rejects.toThrow('unscripted');
    expect(() => api.http.verify()).toThrow(/unscripted request GET \/api\/v1\/info/);
    api.http.violations.length = 0;
  });
});

describe('fake WebSocket', () => {
  let api: FakeApi;
  beforeEach(() => {
    api = installFakeApi();
  });
  afterEach(() => api.uninstall());

  const record = (socket: WebSocket): string[] => {
    const log: string[] = [];
    socket.addEventListener('open', () => log.push('open'));
    socket.addEventListener('error', () => log.push('error'));
    socket.addEventListener('close', (e) => log.push(`close ${(e as CloseEvent).code}`));
    socket.addEventListener('message', (e) => log.push(`message ${(e as MessageEvent).data}`));
    return log;
  };

  it('opens, delivers state, info and console messages and records the client frames', async () => {
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    const log = record(socket);
    const seen: unknown[] = [];
    socket.onmessage = (e) => seen.push(JSON.parse(e.data));
    api.ws.last.accept();
    api.ws.last.sendState(stateFixture('charging'));
    api.ws.last.sendInfo(infoFixture());
    api.ws.last.sendConsole('rapi: 12 TX $GS\n', { next: 17 });
    api.ws.last.sendEvent(43, { kind: 'status', status: { kind: 'connected', paused_by: null, fault_state: null } });
    socket.send('{"console":{}}');
    socket.send('{"console":null}');

    expect(log[0]).toBe('open');
    expect(seen.map((m: any) => m.type)).toEqual(['state', 'info', 'console', 'event']);
    expect(seen[2]).toMatchObject({ type: 'console', next: 17, text: 'rapi: 12 TX $GS\n' });
    expect(api.ws.last.sentFrames).toEqual([{ console: {} }, { console: null }]);
    expect(socket.readyState).toBe(WebSocket.OPEN);
  });

  it('stays silent when the test says nothing', () => {
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    const log = record(socket);
    api.ws.last.accept();
    expect(log).toEqual(['open']);
  });

  // F37: a refused upgrade is an `error` then `close` 1006, with no status the page could read
  it.each([['scripted refuse()', 'manual'], ['server mode refuse', 'refuse']] as const)('exposes a refused upgrade as error then close 1006 (%s)', async (_, mode) => {
    api.ws.mode = mode;
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    const log = record(socket);
    const stateAtError: number[] = [];
    socket.addEventListener('error', () => stateAtError.push(socket.readyState));
    let closeEvent: CloseEvent | undefined;
    socket.addEventListener('close', (e) => (closeEvent = e as CloseEvent));
    if (mode === 'manual') api.ws.last.refuse();
    else await Promise.resolve();
    expect(log).toEqual(['error', 'close 1006']);
    expect(closeEvent).toMatchObject({ code: 1006, reason: '', wasClean: false });
    expect('status' in closeEvent!).toBe(false);
    expect(stateAtError).toEqual([WebSocket.CLOSED]); // already CLOSED when `error` fires
    expect(socket.readyState).toBe(WebSocket.CLOSED);
  });

  it('exposes a lost connection and a clean server close', () => {
    const lost = new WebSocket('ws://nova.local/api/v1/events');
    const lostLog = record(lost);
    api.ws.sockets[0]!.accept();
    api.ws.sockets[0]!.drop();
    expect(lostLog).toEqual(['open', 'error', 'close 1006']);
    expect(lost.readyState).toBe(WebSocket.CLOSED);

    const closed = new WebSocket('ws://nova.local/api/v1/events');
    const closedLog = record(closed);
    api.ws.last.accept();
    api.ws.last.serverClose(1009, 'too big');
    expect(closedLog).toEqual(['open', 'close 1009']);
  });

  it('closes on the client side and refuses to send when not open', async () => {
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    expect(() => socket.send('x')).toThrow(expect.objectContaining({ name: 'InvalidStateError' }));
    api.ws.last.accept();
    const log = record(socket);
    socket.close(1000, 'bye');
    expect(socket.readyState).toBe(WebSocket.CLOSING);
    await Promise.resolve();
    expect(log).toEqual(['close 1000']);
    expect(api.ws.last.closedByClient).toEqual({ code: 1000, reason: 'bye' });
    expect(api.ws.live).toHaveLength(0);
  });

  it('discards a send while closing or closed, without throwing', async () => {
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    api.ws.last.accept();
    socket.send('before');
    socket.close();
    expect(socket.readyState).toBe(WebSocket.CLOSING);
    expect(() => socket.send('closing')).not.toThrow();
    await Promise.resolve();
    expect(socket.readyState).toBe(WebSocket.CLOSED);
    expect(() => socket.send('closed')).not.toThrow();
    expect(api.ws.last.sent).toEqual(['before']);
  });

  it('fails the connection when the client closes while connecting: error, then close 1006', async () => {
    const socket = new WebSocket('ws://nova.local/api/v1/events');
    const log = record(socket);
    socket.close(1000, 'bye');
    expect(socket.readyState).toBe(WebSocket.CLOSING);
    await Promise.resolve();
    expect(log).toEqual(['error', 'close 1006']);
    expect(socket.readyState).toBe(WebSocket.CLOSED);
  });
});
