// One call installs the fake `fetch` and `WebSocket` on the global object; the returned handle restores them.
import { FakeFetch, json } from './fetch';
import { answerFixture } from './fixtures';
import { FakeWebSocketServer } from './websocket';

export * from './fetch';
export * from './fixtures';
export * from './websocket';

export interface FakeApi {
  http: FakeFetch;
  ws: FakeWebSocketServer;
  /** Restore the real globals and throw on any violation (overlapping or unscripted request). */
  uninstall(): void;
}

export function installFakeApi(): FakeApi {
  const http = new FakeFetch();
  const ws = new FakeWebSocketServer();
  // The Access page reads it: the contract's own example, with no addition running.
  const access = '/api/v1/installer/rfid';
  http.byDefault('GET', access, json(200, { ...answerFixture(access), scan: { waiting: false, left_s: null, result: null } }));
  // Access reads whether an input token is stored.
  const token = '/api/v1/installer/input-token';
  http.byDefault('GET', token, json(200, answerFixture(token)));
  const real = { fetch: globalThis.fetch, WebSocket: globalThis.WebSocket };
  globalThis.fetch = http.fetch as typeof fetch;
  globalThis.WebSocket = ws.WebSocket as unknown as typeof WebSocket;
  return {
    http,
    ws,
    uninstall() {
      globalThis.fetch = real.fetch;
      globalThis.WebSocket = real.WebSocket;
      http.verify();
    },
  };
}
