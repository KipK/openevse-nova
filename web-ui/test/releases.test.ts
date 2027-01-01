import { afterEach, describe, expect, it, vi } from 'vitest';
import { isNewer, readLatest } from '../src/lib/releases';

describe('version comparison', () => {
  it.each([
    ['v1.10.0', 'v1.9.0', true],
    ['v2.0.0', 'v1.99.99', true],
    ['v1.2.10', 'v1.2.9', true],
    ['v1.2.0', 'v1.2.0', false],
    ['v1.1.0', 'v1.2.0', false],
    ['v1.2.0', 'v1.10.0', false],
    // A build that is not a published version is offered the latest one.
    ['v1.2.0', '9046623d', true],
    ['v1.2.0', '', true],
    ['v1.2.0', 'v1.2', true],
    // What is not a version is never offered.
    ['1.2.0', 'v1.0.0', false],
    ['nightly', '9046623d', false],
    // What the charger refuses is not a version.
    ['v01.2.3', 'v1.0.0', false],
    ['v1.02.3', 'v1.0.0', false],
    ['v100000.0.0', 'v1.0.0', false],
    ['v65536.0.0', 'v1.0.0', true],
    // A development image is `0.0.0+commit`: its build is the commit.
    ['v1.2.0', 'dirty-9046623d', true],
  ])('%s against %s: %s', (latest, build, newer) => expect(isNewer(latest, build)).toBe(newer));
});

describe('latest.json', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
  const answer = (body: string, status = 200) => vi.fn(async (_: string, __?: RequestInit) => new Response(body, { status }));

  it('is read without credential, referrer or a stale cache', async () => {
    const fetch = answer('{"version":"v1.2.0"}');
    vi.stubGlobal('fetch', fetch);
    await expect(readLatest()).resolves.toBe('v1.2.0');
    expect(fetch.mock.calls[0]).toEqual(['https://kipk.github.io/openevse-nova/latest.json',
      expect.objectContaining({ cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' })]);
  });

  it.each([
    ['{"version":"v1.2.0"}', 404], ['<html>', 200], ['{}', 200], ['null', 200], ['{"version":"v1.2.0/../x"}', 200], ['{"version":120}', 200],
  ])('refuses %s with %s', async (body, status) => {
    vi.stubGlobal('fetch', answer(body, status));
    await expect(readLatest()).rejects.toBeTruthy();
  });

  it('gives up after 10 s', async () => {
    vi.useFakeTimers();
    vi.stubGlobal('fetch', vi.fn((_: string, init: RequestInit) => new Promise((_, reject) =>
      init.signal!.addEventListener('abort', () => reject(new Error('aborted'))))));
    const read = expect(readLatest()).rejects.toThrow('aborted');
    await vi.advanceTimersByTimeAsync(10_000);
    await read;
  });
});
