import { afterEach, describe, expect, it, vi } from 'vitest';
import { channelOf, mayBeOlder, notesUrl, readLatest } from '../src/lib/releases';

describe('the channel of a version', () => {
  it.each([
    ['v1.2.0', 'stable'], ['v1.3.0-beta.2', 'beta'], ['v1.3.0-beta.99', 'beta'], ['1a2b3c4', 'development'],
    ['1a2b3c4-dirty', 'development'], ['v1.2.0-dirty', 'development'], ['v1.2.0-beta.0', 'development'], ['', 'development'],
  ])('%s: %s', (build, channel) => expect(channelOf(build)).toBe(channel));
});

describe('a version that may be older', () => {
  it.each([
    ['v1.10.0', 'v1.9.0', false],
    ['v2.0.0', 'v1.99.99', false],
    ['v1.3.0', 'v1.3.0-beta.10', false],
    ['v1.3.0-beta.10', 'v1.3.0-beta.9', false],
    ['v1.3.0-beta.1', 'v1.2.9', false],
    ['v65536.0.0', 'v1.0.0', false],
    ['v1.2.0', 'v1.3.0-beta.2', true],
    ['v1.3.0-beta.9', 'v1.3.0-beta.10', true],
    ['v1.3.0-beta.2', 'v1.3.0', true],
    ['v1.1.0', 'v1.2.0', true],
    // A commit has no order.
    ['v1.2.0', '9046623', true],
    ['9046623', 'v1.2.0', true],
    ['9046623', '1a2b3c4', true],
    ['v1.2.0', '', true],
  ])('%s against %s: %s', (offered, build, older) => expect(mayBeOlder(offered, build)).toBe(older));
});

it('links a version to its release page and a commit to the commits', () => {
  expect(notesUrl('v1.3.0-beta.2')).toBe('https://github.com/KipK/openevse-nova/releases/tag/v1.3.0-beta.2');
  expect(notesUrl('1a2b3c4')).toBe('https://github.com/KipK/openevse-nova/commits/1a2b3c4');
});

describe('latest.json', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
  });
  const answer = (body: string, status = 200) => vi.fn(async (_: string, __?: RequestInit) => new Response(body, { status }));

  it('is read without credential, referrer or a stale cache', async () => {
    const fetch = answer('{"stable":"v1.2.0","beta":"v1.3.0-beta.2","development":"1a2b3c4"}');
    vi.stubGlobal('fetch', fetch);
    await expect(readLatest()).resolves.toEqual({ stable: 'v1.2.0', beta: 'v1.3.0-beta.2', development: '1a2b3c4' });
    expect(fetch.mock.calls[0]).toEqual(['https://kipk.github.io/openevse-nova/latest.json',
      expect.objectContaining({ cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' })]);
  });

  it.each(['{"development":"ccccccc"}', '{}'])('%s: a channel with nothing is absent', async body => {
    vi.stubGlobal('fetch', answer(body));
    await expect(readLatest()).resolves.toEqual(JSON.parse(body));
  });

  it.each([
    ['{"stable":"v1.2.0"}', 404], ['<html>', 200], ['null', 200], ['"v1.2.0"', 200], ['{"stable":"v1.2.0/../x"}', 200],
    ['{"stable":120}', 200], ['{"development":"1234567","beta":"v1.2.0-rc1"}', 200], ['{"development":"1a2b3c45"}', 200],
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
