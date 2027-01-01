// What the Firmware page concludes from the state (change `m6-github-update`, D3b).
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiClient, ApiError, type UpdateState } from '../src/lib/api';
import { createFirmware } from '../src/lib/firmware.svelte';

const advance = vi.advanceTimersByTimeAsync;
const info = (build = 'v1.1.0') => ({ build, firmware_version: '0.0.0' });
const open = { closed_gates: [], warnings: [] };
const closed = (received = 0, total = 0) =>
  ({ closed_gates: ['firmware_update'], warnings: [], firmware_update: total ? { received_bytes: received, total_bytes: total } : null });

let answer: { resolve: (version: string) => void; reject: (reason: ApiError) => void; seen: (state: UpdateState) => void };
const api = new ApiClient({ allows: () => true });
let firmware: ReturnType<typeof createFirmware>;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(api, 'updateFirmware').mockImplementation((_image, _pin, _signal, seen) =>
    new Promise((resolve, reject) => { answer = { resolve, reject, seen }; }));
  firmware = createFirmware({ api, beginUpload: async () => {}, endUpload: () => {}, expireSession: () => {} });
});

afterEach(() => {
  firmware.teardown();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

/** An installation of v1.2.0 from v1.1.0, whose request is then lost. */
async function lost(seen?: UpdateState, reason = new ApiError('network_error', 0)) {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  if (seen) answer.seen(seen);
  answer.reject(reason);
  await advance(0);
  expect(firmware.error).toBeUndefined();
}

describe('an update that this page did not start', () => {
  it('is shown with its progress once the state has one', () => {
    firmware.observe(info(), closed());
    expect([firmware.phase, firmware.progress]).toEqual(['running', 0]);
    firmware.observe(info(), closed(400, 1000));
    expect(firmware.progress).toBe(0.4);
    expect(firmware.active).toBe(true);
  });

  it('did not complete when the gate opens with the former build', () => {
    firmware.observe(info(), closed(400, 1000));
    firmware.observe(info(), open);
    expect([firmware.phase, firmware.outcome]).toEqual(['idle', 'incomplete']);
  });

  it('did not fail when another build answers', () => {
    firmware.observe(info(), closed());
    firmware.observe(info('v1.2.0'), open);
    expect([firmware.phase, firmware.outcome]).toEqual(['idle', undefined]);
  });

  it('says nothing about a gate never seen closed', async () => {
    firmware.observe(info(), open);
    await advance(20_000);
    firmware.observe(info(), open);
    expect([firmware.phase, firmware.outcome]).toEqual(['idle', undefined]);
  });
});

describe('a lost request', () => {
  it.each([
    ['cut', new ApiError('network_error', 0)],
    ['answered 504 by a proxy', new ApiError('bad_response', 504)],
  ])('%s is not a failure: the update runs', async (_, reason) => {
    await lost(undefined, reason);
    expect(firmware.phase).toBe('following');
    firmware.observe(info(), closed());
    expect(firmware.phase).toBe('running');
    await advance(60_000);
    firmware.observe(info(), closed(900, 1000));
    expect([firmware.phase, firmware.progress]).toEqual(['running', 0.9]);
  });

  it('that the charger never got is told after 10 s', async () => {
    await lost();
    await advance(9999);
    firmware.observe(info(), open);
    expect([firmware.phase, firmware.outcome]).toEqual(['following', undefined]);
    await advance(1);
    firmware.observe(info(), open);
    expect([firmware.phase, firmware.outcome]).toEqual(['idle', 'not_started']);
  });

  it('did not complete when the gate was seen closed during the request', async () => {
    await lost(closed(400, 1000));
    expect(firmware.phase).toBe('running');
    firmware.observe(info(), open);
    expect(firmware.outcome).toBe('incomplete');
  });

  it('succeeded when the version asked for runs', async () => {
    await lost(closed());
    firmware.observe(info('v1.2.0'), open);
    expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
  });
});

it('keeps the refusal that Nova answered, without a second conclusion', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  answer.seen(closed());
  answer.reject(new ApiError('download_failed', 502, { reason: 'dns' }));
  await advance(0);
  firmware.observe(info(), open);
  expect(firmware.error?.details.reason).toBe('dns');
  expect([firmware.phase, firmware.outcome]).toEqual(['idle', undefined]);
});

it('restarts after the answer of a download', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  expect(firmware.phase).toBe('asking');
  answer.resolve('0.0.0+v1.2.0');
  await advance(3000);
  expect(firmware.phase).toBe('restarting');
  firmware.observe(info('v1.2.0'), open);
  expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
});

it('drops the refusal of its own request for the update that another page runs', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  answer.reject(new ApiError('update_in_progress', 409));
  await advance(0);
  firmware.observe(info(), closed(400, 1000));
  expect([firmware.phase, firmware.error]).toEqual(['running', undefined]);
  firmware.observe(info(), open);
  expect(firmware.outcome).toBe('incomplete');
});

const progressOnly = { closed_gates: [], warnings: [], firmware_update: { received_bytes: 400, total_bytes: 1000 } };

it('follows the progress of a foreign image, which has no gate, and claims nothing at its end', async () => {
  void firmware.upload({ file: new File([], 'a.bin'), foreign: true }, null, 'v1.1.0');
  await advance(0);
  answer.reject(new ApiError('network_error', 0));
  await advance(20_000);
  firmware.observe(info(), progressOnly);
  expect([firmware.phase, firmware.progress]).toEqual(['running', 0.4]);
  firmware.observe(info(), open);
  expect([firmware.phase, firmware.outcome]).toEqual(['idle', undefined]);
});

it('claims nothing for a foreign image whose progress was seen during the request only', async () => {
  await lost(progressOnly);
  await advance(20_000);
  firmware.observe(info(), open);
  expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
});

describe('the same version again', () => {
  const held = { ...closed(), seq: 500 };
  const after = (seq: number, warnings: string[] = []) => ({ ...open, seq, warnings });

  it.each([
    ['restarted', after(4), undefined],
    ['restarted on the previous version', after(4, ['last_update_failed']), 'incomplete'],
    ['did not restart', after(502), 'incomplete'],
  ])('charger that %s', (_, state, outcome) => {
    firmware.observe(info(), held);
    firmware.observe(info(), state);
    expect([firmware.active, firmware.outcome]).toEqual([false, outcome]);
  });

  it('waits for a restart that comes long after the 202', async () => {
    void firmware.upload({ file: new File([], 'a.bin'), foreign: false }, null, 'v1.1.0');
    await advance(0);
    answer.resolve('0.0.0+v1.1.0');
    await advance(3000);
    firmware.observe(info(), held);
    expect(firmware.phase).toBe('restarting');
    firmware.observe(info(), after(4));
    expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
  });
});

it('drops an old refusal when a later update is followed', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  answer.reject(new ApiError('download_failed', 502, { reason: 'dns' }));
  await advance(0);
  firmware.observe(info(), open);
  firmware.observe(info(), closed());
  firmware.observe(info(), open);
  expect([firmware.error, firmware.outcome]).toEqual([undefined, 'incomplete']);
});

it('says nothing of a request not received when the version asked for runs', async () => {
  await lost();
  await advance(20_000);
  firmware.observe(info('v1.2.0'), open);
  expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
});

it('says nothing of an accepted download before the state does', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  expect(firmware.phase).toBe('asking');
  answer.seen(closed());
  expect(firmware.phase).toBe('running');
});

describe('the gate still closed after an answer that ended our request', () => {
  /** An installation that Nova answers with `reason`. */
  async function refused(reason: ApiError, image: Parameters<typeof firmware.upload>[0] = 'v1.2.0') {
    void firmware.upload(image, null, 'v1.1.0');
    await advance(0);
    answer.seen(closed());
    answer.reject(reason);
    await advance(0);
  }
  const notPublished = new ApiError('download_failed', 502, { reason: 'not_published' });

  it.each([
    ['not published', notPublished, undefined],
    ['cut', new ApiError('download_failed', 502, { reason: 'tcp' }), undefined],
    ['a refused file', new ApiError('invalid_image', 422), { file: new File([], 'a.bin'), foreign: false }],
  ])('%s: the reason stays while the gate opens', async (_, reason, image) => {
    await refused(reason, image);
    for (const state of [closed(), closed(), open, open]) {
      firmware.observe(info(), state);
      expect([firmware.active, firmware.error, firmware.outcome]).toEqual([false, reason, undefined]);
      await advance(500);
    }
  });

  it('is followed when it is still closed 10 s later', async () => {
    await refused(notPublished);
    await advance(9999);
    firmware.observe(info(), closed());
    expect(firmware.phase).toBe('idle');
    await advance(1);
    firmware.observe(info(), closed());
    expect([firmware.phase, firmware.error]).toEqual(['running', undefined]);
  });

  it('is followed at once when closed again after having opened', async () => {
    await refused(notPublished);
    firmware.observe(info(), open);
    firmware.observe(info(), closed());
    expect(firmware.phase).toBe('running');
  });

  it('is followed at once when another update runs', async () => {
    await refused(new ApiError('update_in_progress', 409));
    firmware.observe(info(), closed());
    expect([firmware.phase, firmware.error]).toEqual(['running', undefined]);
  });
});

it('stays restarting while the old firmware, with an older failed update, keeps its gate closed', async () => {
  void firmware.upload('v1.2.0', null, 'v1.1.0');
  await advance(0);
  answer.resolve('0.0.0+v1.2.0');
  await advance(3000);
  firmware.observe(info(), { ...closed(), warnings: ['last_update_failed'] });
  expect(firmware.phase).toBe('restarting');
  firmware.observe(info('v1.2.0'), open);
  expect([firmware.active, firmware.outcome]).toEqual([false, undefined]);
});
