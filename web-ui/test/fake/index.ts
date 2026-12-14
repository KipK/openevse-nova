// One call installs the fake `fetch` and `WebSocket` on the global object; the returned handle restores them.
import { FakeFetch } from './fetch';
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
