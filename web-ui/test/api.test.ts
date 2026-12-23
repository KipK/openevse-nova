import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiClient, ApiError, sendCredential, type RequestKind } from '../src/lib/api';
import { apiError, installFakeApi, json, networkError, text, type FakeApi } from './fake';

const TOKEN = '3f9c2a7be41d08c56a1e9b7f20d4c831';
const login = json(200, { token: TOKEN, idle_timeout_s: 600, expires_in_s: 3600 });

let api: FakeApi;
let allowed: Set<RequestKind>;
let client: ApiClient;
const logged: string[] = [];

beforeEach(() => {
  api = installFakeApi();
  allowed = new Set<RequestKind>(['read', 'command', 'installer']);
  client = new ApiClient({ allows: (kind) => allowed.has(kind) });
  logged.length = 0;
  for (const m of ['log', 'info', 'warn', 'error', 'debug'] as const) {
    vi.spyOn(console, m).mockImplementation((...args) => void logged.push(args.map(String).join(' ')));
  }
});
afterEach(() => {
  vi.restoreAllMocks();
  localStorage.clear();
  sessionStorage.clear();
  document.body.replaceChildren();
  api.uninstall();
});

/** Everything a credential could leak into, as one string. */
function browserSurface(): string {
  const storage = [localStorage, sessionStorage].map((s) => JSON.stringify({ ...s }));
  return [location.href, document.cookie, document.documentElement.outerHTML, ...storage, ...logged].join('\n');
}
function inputValues(): string[] {
  return [...document.querySelectorAll('input')].map((i) => i.value);
}

describe('requests and errors', () => {
  it('sends JSON with the exact media type, the cookies of its own site, and only on /api/v1', async () => {
    api.http.on('POST', '/api/v1/commands/pause', json(200, {})).on('GET', '/api/v1/state', json(200, { ok: 1 }));
    await client.command('/api/v1/commands/pause');
    await client.get('/api/v1/state');
    const [post] = api.http.sent('POST', '/api/v1/commands/pause');
    expect(post!.headers['content-type']).toBe('application/json');
    expect(post!.body).toBe('{}');
    expect(api.http.sent('GET', '/api/v1/state')[0]!.headers['content-type']).toBeUndefined();
    expect(api.http.requests.every((r) => r.path.startsWith('/api/v1/'))).toBe(true);
    expect(api.http.requests.map((r) => r.credentials)).toEqual(['same-origin', 'same-origin']);
  });

  it('decodes the error body into a typed code and its details', async () => {
    api.http
      .on('POST', '/api/v1/auth/login', apiError(429, 'locked_out', { retry_after_s: 30 }))
      .on('PUT', '/api/v1/installer/system', apiError(422, 'invalid_field', { field: 'hostname' }))
      .on('GET', '/api/v1/state', json(502, { oops: true }))
      .on('GET', '/api/v1/info', networkError());
    const e1 = await client.login('482916').catch((e) => e);
    expect(e1).toBeInstanceOf(ApiError);
    expect(e1).toMatchObject({ code: 'locked_out', status: 429, details: { retry_after_s: 30 } });
    const e2 = await client.installer('PUT', '/api/v1/installer/system', {}).catch((e) => e);
    expect(e2).toMatchObject({ code: 'invalid_field', status: 422, details: { field: 'hostname' } });
    expect(await client.get('/api/v1/state').catch((e) => e)).toMatchObject({ code: 'bad_response', status: 502 });
    expect(await client.get('/api/v1/info').catch((e) => e)).toMatchObject({ code: 'network_error', status: 0 });
  });

  it('sends the step-up PIN as base64 of its bytes, spaces kept', async () => {
    api.http.on('POST', '/api/v1/installer/firmware', json(200, {}));
    await client.request({ method: 'POST', path: '/api/v1/installer/firmware', kind: 'installer', bearer: true, pin: ' 12345é ' });
    expect(atob(api.http.requests[0]!.headers['nova-installer-pin']!)).toBe(String.fromCharCode(...new TextEncoder().encode(' 12345é ')));
  });
});

describe('scenario_token_never_persisted', () => {
  it('bearer header after a login, one entry in the storage of the tab, nothing after the logout', async () => {
    api.http
      .on('POST', '/api/v1/auth/login', login)
      .on('GET', '/api/v1/installer/system', json(200, {}))
      .on('POST', '/api/v1/auth/logout', json(200, {}));
    await client.login('482916');
    await client.installer('GET', '/api/v1/installer/system');
    expect(api.http.sent('GET', '/api/v1/installer/system')[0]!.headers['authorization']).toBe(`Bearer ${TOKEN}`);
    expect(api.http.sent('POST', '/api/v1/auth/login')[0]!.headers['authorization']).toBeUndefined();
    expect({ ...sessionStorage }).toEqual({ 'nova.session': TOKEN });
    expect(localStorage.length).toBe(0);
    await client.logout();
    expect(client.hasToken).toBe(false);
    expect(browserSurface()).not.toContain(TOKEN);
    expect(sessionStorage.length).toBe(0);
  });

  it('scenario_locked_then_reloaded: Lock empties the tab before its request can leave the queue', async () => {
    api.http.on('POST', '/api/v1/auth/login', login)
      .on('GET', '/api/v1/installer/system', json(200, {}, 50)).on('POST', '/api/v1/auth/logout', json(200, {}));
    await client.login('482916');
    const read = client.installer('GET', '/api/v1/installer/system');
    const locked = client.logout();
    expect(sessionStorage.length).toBe(0);
    expect(api.http.sent('POST', '/api/v1/auth/logout')).toHaveLength(0);
    await Promise.all([read, locked]);
    expect(api.http.sent('POST', '/api/v1/auth/logout')[0]!.headers['authorization']).toBe(`Bearer ${TOKEN}`);
  });

  it('a new page of the tab sends the kept token, and ignores anything that is not one', async () => {
    api.http.on('GET', '/api/v1/installer/system', json(200, {}));
    sessionStorage.setItem('nova.session', TOKEN);
    const reloaded = new ApiClient({ allows: () => true });
    await reloaded.installer('GET', '/api/v1/installer/system');
    expect(api.http.sent('GET', '/api/v1/installer/system')[0]!.headers['authorization']).toBe(`Bearer ${TOKEN}`);
    sessionStorage.setItem('nova.session', TOKEN + '\r\nX: 1');
    expect(new ApiClient({ allows: () => true }).hasToken).toBe(false);
  });

  it('scenario_storage_refused: the session works until the reload', async () => {
    api.http.on('POST', '/api/v1/auth/login', login).on('GET', '/api/v1/installer/system', json(200, {}));
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => { throw new DOMException('full', 'QuotaExceededError'); });
    await client.login('482916');
    await client.installer('GET', '/api/v1/installer/system');
    expect(api.http.sent('GET', '/api/v1/installer/system')[0]!.headers['authorization']).toBe(`Bearer ${TOKEN}`);
    expect(new ApiClient({ allows: () => true }).hasToken).toBe(false);
  });

  it('drops the token on an installer 401', async () => {
    api.http.on('POST', '/api/v1/auth/login', login).on('GET', '/api/v1/installer/limits', apiError(401, 'unauthorized'));
    await client.login('482916');
    await client.installer('GET', '/api/v1/installer/limits').catch(() => {});
    expect(client.hasToken).toBe(false);
    expect(sessionStorage.length).toBe(0);
  });

  it('keeps the token on a 401 that is not from Nova (a proxy login)', async () => {
    api.http.on('POST', '/api/v1/auth/login', login).on('GET', '/api/v1/installer/limits', text(401, 'log in'));
    await client.login('482916');
    await expect(client.installer('GET', '/api/v1/installer/limits')).rejects.toMatchObject({ code: 'bad_response', unauthorized: false });
    expect(client.hasToken).toBe(true);
  });
});

describe('scenario_two_actions_through_the_access_point', () => {
  it('sends the pause only after the re-read in flight has ended, never two at once', async () => {
    api.http
      .on('POST', '/api/v1/auth/login', login)
      .on('GET', '/api/v1/installer/limits', json(200, {}, 30))
      .on('POST', '/api/v1/commands/pause', json(200, {}));
    await client.login('482916');
    api.http.requests.length = 0;
    const reread = client.installer('GET', '/api/v1/installer/limits', undefined, true);
    const pause = client.command('/api/v1/commands/pause');
    await Promise.all([reread, pause]);
    expect(api.http.requests.map((r) => r.path)).toEqual(['/api/v1/installer/limits', '/api/v1/commands/pause']);
    api.http.verify(); // no overlap (I13)
  });

  it('coalesces queued re-reads into one request and sends them after the commands', async () => {
    api.http
      .on('GET', '/api/v1/state', json(200, {}, 20))
      .on('GET', '/api/v1/installer/system', json(200, { n: 1 }))
      .on('POST', '/api/v1/commands/pause', json(200, {}))
      .on('POST', '/api/v1/commands/resume', json(200, {}));
    const first = client.get('/api/v1/state'); // in flight
    const a = client.installer('GET', '/api/v1/installer/system', undefined, true);
    const pause = client.command('/api/v1/commands/pause');
    const b = client.installer('GET', '/api/v1/installer/system', undefined, true);
    const resume = client.command('/api/v1/commands/resume');
    expect(b).toBe(a);
    await Promise.all([first, a, pause, resume]);
    expect(api.http.requests.map((r) => r.path)).toEqual([
      '/api/v1/state', '/api/v1/commands/pause', '/api/v1/commands/resume', '/api/v1/installer/system',
    ]);
  });
});

describe('scenario_queued_command_after_a_connection_loss', () => {
  it('never sends a queued command once commands are not allowed, and says it was not sent', async () => {
    api.http.on('GET', '/api/v1/state', json(200, {}, 20)).on('POST', '/api/v1/commands/pause', json(200, {}));
    const read = client.get('/api/v1/state');
    const pause = client.command('/api/v1/commands/pause');
    allowed.delete('command');
    allowed.delete('read');
    allowed.delete('installer'); // the stream is lost: nothing is allowed
    client.revalidate();
    await expect(pause).rejects.toMatchObject({ code: 'not_sent', status: 0 });
    await read; // the request already in flight is not touched
    expect(api.http.sent('POST', '/api/v1/commands/pause')).toHaveLength(0);
    await expect(client.command('/api/v1/commands/pause')).rejects.toMatchObject({ code: 'not_sent' });
  });

  it('drops a charge command at send time even without revalidate, but keeps a queued installer action on a link loss', async () => {
    api.http
      .on('GET', '/api/v1/state', json(200, {}, 20))
      .on('POST', '/api/v1/commands/resume', json(200, {}))
      .on('POST', '/api/v1/installer/restart', json(200, {}));
    const read = client.get('/api/v1/state');
    const resume = client.command('/api/v1/commands/resume');
    const restart = client.installer('POST', '/api/v1/installer/restart', {});
    allowed.delete('command'); // controller link down or stalled: commands refused, installer allowed
    await read;
    await expect(resume).rejects.toMatchObject({ code: 'not_sent' });
    await expect(restart).resolves.toEqual({});
    expect(api.http.sent('POST', '/api/v1/commands/resume')).toHaveLength(0);
  });
});

describe('credentials (I19)', () => {
  function pinField(value: string): HTMLInputElement {
    const input = document.createElement('input');
    input.type = 'password';
    input.value = value;
    document.body.append(input);
    return input;
  }

  it('scenario_login_fields_after_sending: the field is empty as soon as the request starts, whatever the answer', async () => {
    api.http.on('POST', '/api/v1/auth/login', apiError(401, 'wrong_pin'));
    const field = pinField('924713');
    const sending = sendCredential(field, (pin) => client.login(pin));
    expect(field.value).toBe('');
    await sending.catch(() => {});
    expect(field.value).toBe('');
    expect(api.http.sent('POST', '/api/v1/auth/login')[0]!.body).toBe('{"pin":"924713"}');
    expect(browserSurface()).not.toContain('924713');
  });

  it('holds no credential in any URL, storage, cookie, console line or field after the four credential flows', async () => {
    const secrets = ['924713', 'old-pin-551', 'new-pin-8842', 'wifi-psk-7731', 'ap-secret-3390'];
    api.http
      .on('POST', '/api/v1/auth/login', login)
      .on('POST', '/api/v1/auth/pin', json(200, {}))
      .on('POST', '/api/v1/installer/wifi-join', json(202, { join: 1 }))
      .on('PUT', '/api/v1/installer/ap-password', apiError(422, 'invalid_field', { field: 'ap_psk' }));
    const fields = secrets.map(pinField);
    const [pin, current, next, psk, ap] = fields as [HTMLInputElement, HTMLInputElement, HTMLInputElement, HTMLInputElement, HTMLInputElement];

    await sendCredential(pin, (v) => client.login(v));
    await sendCredential(current, (c) =>
      sendCredential(next, (n) => client.installer('POST', '/api/v1/auth/pin', { current_pin: c, new_pin: n })));
    await sendCredential(psk, (v) => client.installer('POST', '/api/v1/installer/wifi-join', { wifi_ssid: 'home', wifi_psk: v }));
    await sendCredential(ap, (v) => client.installer('PUT', '/api/v1/installer/ap-password', { ap_psk: v })).catch(() => {});

    expect(inputValues()).toEqual(['', '', '', '', '']);
    // The token has its one place. The PIN and the passwords have none.
    expect({ ...sessionStorage }).toEqual({ 'nova.session': TOKEN });
    sessionStorage.clear();
    const surface = browserSurface();
    for (const secret of [...secrets, TOKEN]) expect(surface, secret).not.toContain(secret);
    expect(api.http.requests.every((r) => !secrets.some((s) => r.path.includes(s)))).toBe(true);
    expect(api.http.sent('POST', '/api/v1/installer/wifi-join')[0]!.body).toContain('wifi-psk-7731');
  });
});
