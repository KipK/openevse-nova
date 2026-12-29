import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../src/lib/api';
import { createCommandRunner, mapCommandError } from '../src/lib/commands.svelte';
import type { Command, Control } from '../src/lib/commands.svelte';
import { createConnection } from '../src/lib/connection.svelte';
import { FakeFetch, apiError, json, networkError, outcomeUnknown, silence } from './fake/fetch';
import { infoFixture, stateFixture } from './fake/fixtures';
import { FakeWebSocketServer } from './fake/websocket';

const STATE = '/api/v1/state';
const LIMITS = '/api/v1/installer/limits';
const path = (kind: string) => `/api/v1/commands/${kind}`;
const accepted = (rev = 9, delay?: number) => json(200, { settings_rev: rev }, delay);
const pause: Command = { kind: 'pause' };
const resume: Command = { kind: 'resume' };
const advance = vi.advanceTimersByTimeAsync;

let fetcher: FakeFetch;
let server: FakeWebSocketServer;
let connection: ReturnType<typeof createConnection>;
let runner: ReturnType<typeof createCommandRunner>;
let reload: ReturnType<typeof vi.fn<() => void>>;

function send(name: string, rev?: number) {
  const state = stateFixture(name);
  if (rev !== undefined) state.settings_rev = rev;
  server.last.sendState(state);
  return state;
}

async function start(name = 'charging') {
  await connection.start();
  server.last.accept();
  send(name);
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.setSystemTime(1_800_000_000_000);
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  fetcher = new FakeFetch().on('GET', STATE, json(200, stateFixture('charging')));
  server = new FakeWebSocketServer();
  reload = vi.fn();
  connection = createConnection({ fetch: fetcher.fetch, WebSocket: server.WebSocket, reload });
  runner = createCommandRunner(connection);
});

afterEach(async () => {
  runner.teardown();
  connection.teardown();
  await advance(0);
  fetcher.verify();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

it('a 401 that is not from Nova (a proxy login) is an unknown outcome, not an ended session', () => {
  expect(mapCommandError(new ApiError('bad_response', 401))).toMatchObject({ key: 'command.error.outcome_unknown', needsPin: false });
  expect(mapCommandError(new ApiError('unauthorized', 401))).toMatchObject({ key: 'command.error.unauthorized', needsPin: true });
});

describe('OpenSpec 5.5 scenarios', () => {
  it('scenario_pause_confirmed', async () => {
    fetcher.on('POST', path('pause'), accepted(0, 100));
    await start();
    const command = runner.run(pause);
    expect(runner.states.main).toMatchObject({ phase: 'pending', accepted: false });
    send('paused_user_pause'); // Matching state arrived before the HTTP response.
    await advance(100);
    await command;
    expect(runner.states.main).toMatchObject({ phase: 'pending', accepted: true });
    send('paused_min_off_time');
    expect(runner.states.main.phase).toBe('pending');
    const wrongRequested = stateFixture('paused_user_pause');
    wrongRequested.requested = { kind: 'run', current_ma: 16000 };
    server.last.sendState(wrongRequested);
    expect(runner.states.main.phase).toBe('pending');
    send('paused_user_pause');
    expect(runner.states.main).toEqual({ phase: 'confirmed', command: pause });
    expect(connection.latest?.status.paused_by).toBe('user_pause');
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('scenario_change_made_by_another_client', async () => {
    fetcher.on('POST', path('permanent-limit'), accepted());
    await start();
    const command: Command = { kind: 'permanent-limit', limitMa: 10000 };
    await runner.run(command);
    const other = send('charging', 10);
    expect(other.limits.permanent_ma).not.toBe(command.limitMa);
    await advance(4999);
    expect(runner.states.limit.phase).toBe('pending');
    send('charging', 11);
    await advance(1);
    expect(runner.states.limit).toEqual({ phase: 'not_confirmed', key: 'command.not_confirmed' });
    expect(connection.latest?.limits.permanent_ma).toBe(other.limits.permanent_ma);
    expect(runner.enabled('limit')).toBe(true);
    expect(fetcher.sent('POST', path('permanent-limit'))).toHaveLength(1);
  });

  it('scenario_pause_times_out', async () => {
    fetcher.on('POST', path('pause'), outcomeUnknown(), accepted());
    await start();
    const received = send('charging');
    await runner.run(pause);
    expect(runner.states.main).toMatchObject({
      phase: 'failed', failure: { key: 'command.error.outcome_unknown', retryAfterState: true },
    });
    expect(runner.enabled('main')).toBe(false);
    await runner.run(pause);
    server.last.sendInfo(infoFixture());
    server.last.sendEvent(received.seq + 1, {});
    expect(runner.enabled('main')).toBe(false);
    server.last.sendState(received);
    expect(runner.enabled('main')).toBe(true);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(2);
  });

  it('scenario_resume_too_soon', async () => {
    fetcher.on('POST', path('resume'), apiError(409, 'too_soon', { retry_after_s: 42 }));
    await start('paused_user_pause');
    await runner.run(resume);
    expect(runner.states.main).toMatchObject({
      phase: 'failed', failure: { key: 'command.error.too_soon', retrySeconds: 42 },
    });
    expect(runner.enabled('main')).toBe(false);
    for (let second = 1; second <= 42; second++) {
      await advance(1000);
      if (second % 5 === 0) send('paused_user_pause');
      expect(runner.states.main).toMatchObject({ phase: 'failed', failure: { retrySeconds: 42 - second } });
    }
    expect(runner.enabled('main')).toBe(true);
    expect(fetcher.sent('POST', path('resume'))).toHaveLength(1);
  });

  it('scenario_off_while_charging', async () => {
    fetcher.on('POST', path('mode'), accepted());
    await start();
    const command: Command = { kind: 'mode', mode: 'off' };
    await runner.run(command);
    const stopping = stateFixture('charging');
    stopping.mode = 'off';
    stopping.settings_rev = 9;
    server.last.sendState(stopping);
    expect(runner.states.mode.phase).toBe('pending');
    expect(runner.stopping).toBe(true);
    expect(runner.enabled('main')).toBe(false);
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(0);

    const paused = stateFixture('modeOff');
    paused.settings_rev = 8;
    server.last.sendState(paused);
    expect(runner.states.mode.phase).toBe('pending');
    stopping.requested = paused.requested;
    server.last.sendState(stopping);
    expect(runner.states.mode).toEqual({ phase: 'confirmed', command });
    expect(runner.stopping).toBe(true);
    expect(runner.enabled('main')).toBe(false);
    send('modeOff', 9);
    expect(runner.stopping).toBe(false);
  });

  it('scenario_stay_paused_during_the_minimum_off_time', async () => {
    fetcher.on('POST', path('pause'), accepted());
    await start('paused_min_off_time');
    const command: Command = { kind: 'stay-paused' };
    await runner.run(command);
    const minOffTime = stateFixture('paused_min_off_time');
    minOffTime.requested = { kind: 'pause', current_ma: null };
    server.last.sendState(minOffTime);
    send('paused_gate_dwell');
    expect(runner.states.main.phase).toBe('pending');
    const changedReason = stateFixture('paused_user_pause');
    changedReason.requested = { kind: 'run', current_ma: 16000 };
    server.last.sendState(changedReason);
    expect(runner.states.main).toEqual({ phase: 'confirmed', command });
    expect(fetcher.sent('POST', path('pause'))[0]?.body).toBe('{}');
  });
});

describe('confirmation predicates', () => {
  it.each([
    {
      command: { kind: 'mode', mode: 'normal' },
      matchingState: () => stateFixture('charging'),
      conflictingState: () => stateFixture('modeOff'),
      body: { mode: 'normal' },
      control: 'mode',
    },
    {
      command: { kind: 'permanent-limit', limitMa: 10000 },
      matchingState: () => {
        const state = stateFixture('charging');
        state.limits.permanent_ma = 10000;
        return state;
      },
      conflictingState: () => stateFixture('charging'),
      body: { limit_ma: 10000 },
      control: 'limit',
    },
    {
      command: { kind: 'temporary-limit', limitMa: 10000, durationS: 3600 },
      matchingState: () => stateFixture('temporary_limit'),
      conflictingState: () => stateFixture('charging'),
      body: { limit_ma: 10000, duration_s: 3600 },
      control: 'limit',
    },
    {
      command: { kind: 'clear-temporary-limit' },
      matchingState: () => stateFixture('charging'),
      conflictingState: () => stateFixture('temporary_limit'),
      body: {},
      control: 'limit',
    },
  ] satisfies Array<{
    command: Command; matchingState: () => object; conflictingState: () => object; body: object; control: Control;
  }>)('checks both the value and revision for $command.kind', async ({ command, control, matchingState, conflictingState, body }) => {
    fetcher.on('POST', path(command.kind), accepted());
    await start();
    await runner.run(command);
    server.last.sendState({ ...matchingState(), settings_rev: 8 });
    expect(runner.states[control].phase).toBe('pending');
    server.last.sendState({ ...conflictingState(), settings_rev: 9 });
    expect(runner.states[control].phase).toBe('pending');
    server.last.sendState({ ...matchingState(), settings_rev: 10 });
    expect(runner.states[control].phase).toBe('confirmed');
    expect(JSON.parse(fetcher.sent('POST', path(command.kind))[0]!.body!)).toEqual(body);
  });

  it.each(['charging', 'paused_resuming'])('confirms resume on %s after acceptance', async (name) => {
    fetcher.on('POST', path('resume'), accepted());
    await start('paused_user_pause');
    await runner.run(resume);
    send('paused_user_pause', 9);
    expect(runner.states.main.phase).toBe('pending');
    const resumed = stateFixture(name);
    if (name === 'paused_resuming') resumed.requested = { kind: 'pause', current_ma: null };
    server.last.sendState(resumed);
    expect(runner.states.main.phase).toBe('confirmed');
  });

  it.each([null, {}, { settings_rev: -1 }, { settings_rev: 2 ** 32 }, { settings_rev: 0.5 }])(
    'does not confirm a command from a malformed acceptance (%j)', async (answer) => {
      fetcher.on('POST', path('pause'), json(200, answer));
      await start();
      await runner.run(pause);
      expect(runner.enabled('main')).toBe(false);
      send('paused_user_pause');
      expect(runner.states.main).toMatchObject({ phase: 'failed', failure: { code: 'bad_response' } });
      expect(runner.enabled('main')).toBe(true);
    },
  );

  it('expires a late matching state even when the confirmation timer has not run', async () => {
    fetcher.on('POST', path('pause'), accepted());
    await start();
    await runner.run(pause);
    vi.setSystemTime(Date.now() + 5001);
    expect(runner.states.main.phase).toBe('pending');
    send('paused_user_pause');
    expect(runner.states.main).toEqual({ phase: 'not_confirmed', key: 'command.not_confirmed' });
  });
});

describe('queue, failures and lifecycle', () => {
  it.each(['pause', 'stay-paused'] as const)('allows %s during a resume countdown and cancels its stale tick', async (kind) => {
    fetcher.on('POST', path('resume'), apiError(409, 'too_soon', { retry_after_s: 42 }));
    fetcher.on('POST', path('pause'), accepted(9, 2500));
    await start('paused_user_pause');
    await runner.run(resume);
    send(kind === 'pause' ? 'charging' : 'paused_min_off_time');
    expect(runner.enabled(resume)).toBe(false);
    expect(runner.enabled({ kind })).toBe(true);
    const newAction = runner.run({ kind });
    await advance(1000);
    expect(runner.states.main).toEqual({ phase: 'pending', command: { kind }, accepted: false });
    await advance(1500);
    await newAction;
    expect(runner.states.main).toEqual({ phase: 'pending', command: { kind }, accepted: true });
    send('paused_user_pause');
    expect(runner.states.main.phase).toBe('confirmed');
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('starts the confirmation window after HTTP acceptance and drops duplicate clicks while queued, sending and confirming', async () => {
    fetcher.on('GET', LIMITS, json(200, {}, 3500)).on('POST', path('pause'), accepted(9, 3500));
    await start();

    const inFlight = connection.api.installer('GET', LIMITS);
    const action = runner.run(pause);
    expect(runner.states.main).toMatchObject({ phase: 'pending', accepted: false });
    expect(runner.enabled('main')).toBe(false);
    await runner.run(pause);
    await runner.run(resume);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(0);

    await advance(3500);
    await inFlight;
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
    await advance(3500);
    await action;
    expect(runner.states.main).toMatchObject({ phase: 'pending', accepted: true });
    await runner.run(pause);
    await advance(4999);
    expect(runner.states.main.phase).toBe('pending');
    await advance(1);
    expect(runner.states.main.phase).toBe('not_confirmed');
    await advance(30_000);
    const commands = fetcher.requests.filter((request) => request.method === 'POST');
    expect(commands.map(({ path, body }) => [path, body])).toEqual([[path('pause'), '{}']]);
  });

  it('uses the same queue for distinct controls and treats all limit operations as one control', async () => {
    fetcher.on('POST', path('temporary-limit'), accepted(9, 100)).on('POST', path('pause'), accepted());
    await start();
    const first = runner.run({ kind: 'temporary-limit', limitMa: 10000, durationS: 3600 });
    const main = runner.run(pause);
    await runner.run({ kind: 'clear-temporary-limit' });
    await runner.run({ kind: 'permanent-limit', limitMa: 10000 });
    expect(runner.states.limit.phase).toBe('pending');
    expect(runner.states.main.phase).toBe('pending');
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(0);
    await advance(100);
    await Promise.all([first, main]);
    expect(fetcher.requests.filter(({ method }) => method === 'POST').map(({ path }) => path)).toEqual([
      path('temporary-limit'), path('pause'),
    ]);
  });

  it('reports not_sent when health drops while a command is queued', async () => {
    fetcher.on('GET', LIMITS, json(200, {}, 100));
    await start();
    const read = connection.api.installer('GET', LIMITS);
    const action = runner.run(pause);
    send('link_down');
    await action;
    expect(runner.states.main).toMatchObject({
      phase: 'failed', failure: { code: 'not_sent', retryAfterState: false },
    });
    expect(runner.enabled('main')).toBe(false);
    await advance(100);
    await read;
    send('charging');
    expect(runner.enabled('main')).toBe(true);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(0);
  });

  it.each([
    ['network failure', networkError(), 'network_error'],
    ['non-JSON 504', json(504), 'bad_response'],
  ] as const)('blocks retry after %s until a strictly later stream state', async (_, reply, code) => {
    fetcher.on('POST', path('pause'), reply);
    await start();
    const pending = runner.run(pause);
    const earlier = send('paused_user_pause');
    expect(runner.states.main.phase).toBe('pending');
    await advance(0);
    await pending;
    const receivedAt = connection.latestAtMs;
    expect(runner.states.main).toMatchObject({
      phase: 'failed', failure: { code, key: 'command.error.outcome_unknown', retryAfterState: true },
    });
    expect(runner.enabled('main')).toBe(false);
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
    server.last.sendEvent(earlier.seq + 50, {});
    server.last.sendInfo(infoFixture());
    expect(runner.enabled('main')).toBe(false);
    server.last.sendState(earlier);
    expect(connection.latestAtMs).toBe(receivedAt);
    expect(runner.enabled('main')).toBe(true);
    expect(runner.states.main.phase).toBe('failed');
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('allows manual retry on busy and resets a rejected draft from the latest state', async () => {
    fetcher
      .on('POST', path('temporary-limit'), apiError(422, 'limit_out_of_range', { min_ma: 6000, max_ma: 32000 }))
      .on('POST', path('pause'), apiError(503, 'busy'), accepted());
    await start('temporary_limit');
    await runner.run({ kind: 'temporary-limit', limitMa: 40000, durationS: 300 });
    expect(runner.states.limit).toMatchObject({
      phase: 'failed',
      failure: {
        key: 'command.error.limit_out_of_range', resetDraft: true, draftMa: 10000,
        bounds: { min: 6000, max: 32000, unit: 'mA' },
      },
    });
    await runner.run(pause);
    expect(runner.states.main).toMatchObject({ phase: 'failed', failure: { key: 'command.error.busy' } });
    expect(runner.enabled('main')).toBe(true);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(2);
  });

  it('invalidates an old HTTP callback after reconnect even while a replacement command waits', async () => {
    fetcher.on('POST', path('pause'), accepted(100, 800)).on('POST', path('resume'), accepted(0, 100));
    await start();
    const old = runner.run(pause);
    server.last.drop();
    server.last.accept();
    send('paused_user_pause', 0);
    expect(runner.states.main).toEqual({ phase: 'idle' });
    const next = runner.run(resume);
    await advance(800);
    await old;
    expect(runner.states.main).toEqual({ phase: 'pending', accepted: false, command: resume });
    await advance(100);
    await next;
    send('charging', 0);
    expect(runner.states.main).toEqual({ phase: 'confirmed', command: resume });
    await advance(5000);
    expect(runner.states.main).toEqual({ phase: 'confirmed', command: resume });
  });

  it('clears confirmation and countdown timers on reconnect', async () => {
    fetcher.on('POST', path('pause'), accepted())
      .on('POST', path('permanent-limit'), apiError(429, 'locked_out', { retry_after_s: 42 }));
    await start();
    await runner.run(pause);
    await runner.run({ kind: 'permanent-limit', limitMa: 12000 });
    expect(vi.getTimerCount()).toBe(3); // Watchdog and two command timers.
    server.last.drop();
    server.last.accept();
    send('paused_user_pause', 0);
    expect(runner.states.main.phase).toBe('idle');
    expect(runner.states.limit.phase).toBe('idle');
    expect(vi.getTimerCount()).toBe(1);
  });

  it('closes command observation on build reload and ignores a late HTTP answer', async () => {
    fetcher.on('POST', path('pause'), accepted(9, 500));
    await start();
    server.last.sendInfo(infoFixture());
    const old = runner.run(pause);
    server.last.sendInfo({ ...infoFixture(), build: 'new-build' });
    expect(reload).toHaveBeenCalledTimes(1);
    expect(runner.states.main.phase).toBe('idle');
    expect(runner.enabled('main')).toBe(false);
    await advance(500);
    await old;
    expect(runner.states.main.phase).toBe('idle');
    expect(vi.getTimerCount()).toBe(0);
  });

  it('detaches the runner and clears timers on teardown', async () => {
    fetcher.on('POST', path('pause'), accepted());
    const unsubscribe = vi.fn(connection.onStreamState);
    const observed = vi.spyOn(connection, 'onStreamState').mockImplementation((listener) => {
      const detach = unsubscribe(listener);
      return vi.fn(detach);
    });
    runner.teardown();
    runner = createCommandRunner(connection);
    await start();
    await runner.run(pause);
    expect(vi.getTimerCount()).toBe(2);
    runner.teardown();
    expect(observed.mock.results[0]?.value).toHaveBeenCalledOnce();
    expect(vi.getTimerCount()).toBe(1);
    send('paused_user_pause');
    await advance(5000);
    expect(runner.states.main.phase).toBe('idle');
    expect(runner.enabled('main')).toBe(false);
    await runner.run(pause);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });
});

describe('silent peer (review 9.3)', () => {
  const off: Command = { kind: 'mode', mode: 'off' };

  it('scenario_silent_command_ends_as_outcome_unknown_after_10_s', async () => {
    fetcher.on('POST', path('pause'), silence());
    await start();
    const pending = runner.run(pause);
    await advance(9_999);
    expect(runner.states.main).toMatchObject({ phase: 'pending', accepted: false });
    send('charging');
    await advance(1);
    await pending;
    expect(runner.states.main).toMatchObject({
      phase: 'failed', failure: { code: 'network_error', key: 'command.error.outcome_unknown', retryAfterState: true },
    });
    expect(runner.enabled('main')).toBe(false);
    send('charging');
    expect(runner.enabled('main')).toBe(true);
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('scenario_off_after_a_reconnect_is_not_held_behind_a_silent_pause', async () => {
    fetcher.on('POST', path('pause'), silence()).on('POST', path('mode'), accepted(10));
    await start();
    const dead = runner.run(pause);
    server.last.drop();
    server.last.accept();
    send('charging');
    expect(runner.states.main).toEqual({ phase: 'idle' });
    const stop = runner.run(off);
    expect(runner.states.mode).toMatchObject({ phase: 'pending', accepted: false });
    await advance(9_999);
    expect(fetcher.sent('POST', path('mode'))).toHaveLength(0);
    await advance(1);
    await Promise.all([dead, stop]);
    expect(fetcher.sent('POST', path('mode'))).toHaveLength(1);
    expect(runner.states.mode).toMatchObject({ phase: 'pending', accepted: true });
    expect(runner.states.main).toEqual({ phase: 'idle' });
    expect(fetcher.sent('POST', path('pause'))).toHaveLength(1);
  });

  it('scenario_command_queued_before_a_reconnect_is_never_sent', async () => {
    fetcher.on('POST', path('pause'), silence());
    await start();
    const dead = runner.run(pause);
    const queued = runner.run(off);
    server.last.drop();
    await queued;
    expect(runner.states.mode).toMatchObject({ phase: 'failed', failure: { code: 'not_sent' } });
    server.last.accept();
    send('charging');
    expect(runner.states.mode).toEqual({ phase: 'idle' });
    await advance(10_000);
    await dead;
    send('charging');
    expect(fetcher.sent('POST', path('mode'))).toHaveLength(0);
    expect(runner.states).toEqual({ mode: { phase: 'idle' }, main: { phase: 'idle' }, limit: { phase: 'idle' }, boost: { phase: 'idle' } });
  });
});

describe('refusal data for the UI', () => {
  it.each([
    [new ApiError('gate_closed', 409, { gates: ['mode_off', 'heartbeat_unavailable'] }),
      { key: 'command.error.gate_closed', gates: ['mode_off', 'heartbeat_unavailable'] }],
    [new ApiError('mode_off', 409), { key: 'command.error.mode_off' }],
    [new ApiError('clock_not_set', 409), { key: 'command.error.clock_not_set' }],
    [new ApiError('origin_rejected', 403), { key: 'command.error.origin_rejected' }],
    [new ApiError('unauthorized', 401), { key: 'command.error.unauthorized', needsPin: true }],
    [new ApiError('locked_out', 429, { retry_after_s: 123 }), { key: 'command.error.locked_out', retrySeconds: 123 }],
    [new ApiError('duration_out_of_range', 422, { min_s: 60, max_s: 86400 }),
      { key: 'command.error.duration_out_of_range', resetDraft: true, draftMa: 16000, bounds: { min: 60, max: 86400, unit: 's' } }],
    [new ApiError('controller_disabled', 409), { key: 'command.error.controller_disabled' }],
  ] as const)('maps %s into localized display data', (error, expected) => {
    expect(mapCommandError(error, 16000)).toMatchObject(expected);
  });
});
