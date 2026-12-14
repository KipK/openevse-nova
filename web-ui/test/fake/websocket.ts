// A scriptable WebSocket that behaves as a browser exposes it. A refused or failed upgrade is an `error` event
// then a `close` event with code 1006 and no reason (F37): the fake has no way to pass an HTTP status to the page.
import type { Json } from './fixtures';

type Listener = (event: Event) => void;

class FakeCloseEvent extends Event {
  constructor(
    readonly code: number,
    readonly reason: string,
    readonly wasClean: boolean,
  ) {
    super('close');
  }
}

class FakeMessageEvent extends Event {
  constructor(readonly data: string) {
    super('message');
  }
}

export class FakeWebSocket extends EventTarget {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  readonly CONNECTING = 0;
  readonly OPEN = 1;
  readonly CLOSING = 2;
  readonly CLOSED = 3;

  readyState = 0;
  onopen: Listener | null = null;
  onmessage: Listener | null = null;
  onerror: Listener | null = null;
  onclose: Listener | null = null;
  /** Every text frame the client sent, as sent. */
  readonly sent: string[] = [];
  /** Close code and reason the client asked for, when it closed. */
  closedByClient: { code?: number; reason?: string } | null = null;

  constructor(
    readonly url: string,
    readonly server: FakeWebSocketServer,
  ) {
    super();
    server.sockets.push(this);
    queueMicrotask(() => {
      if (this.readyState !== 0) return;
      if (server.mode === 'open') this.accept();
      else if (server.mode === 'refuse') this.refuse();
    });
  }

  // --- what the page calls

  send(data: string): void {
    if (this.readyState === FakeWebSocket.CONNECTING) throw new DOMException('The WebSocket is not open.', 'InvalidStateError');
    if (this.readyState === FakeWebSocket.OPEN) this.sent.push(data); // CLOSING and CLOSED: discarded, as a browser does
  }

  close(code?: number, reason?: string): void {
    if (this.readyState >= FakeWebSocket.CLOSING) return;
    this.closedByClient = { code, reason };
    const wasOpen = this.readyState === FakeWebSocket.OPEN;
    this.readyState = FakeWebSocket.CLOSING;
    // A browser closing during CONNECTING fails the connection: `error`, then `close` 1006. An open one completes the handshake.
    queueMicrotask(() => (wasOpen ? this.finish(code ?? 1005, reason ?? '', true) : this.fail()));
  }

  /** The frames the client sent that parse as JSON: subscriptions such as `{"console":{}}` and `{"console":null}`. */
  get sentFrames(): Json[] {
    return this.sent.map((s) => JSON.parse(s));
  }

  // --- what the test scripts (the server side)

  /** The upgrade succeeded. */
  accept(): void {
    if (this.readyState !== FakeWebSocket.CONNECTING) throw new Error('fake WebSocket: not connecting');
    this.readyState = FakeWebSocket.OPEN;
    this.fire(new Event('open'));
  }

  /** The upgrade was refused, or the host is unreachable: a 503, a reset and a dead host all look like this. */
  refuse(): void {
    if (this.readyState !== FakeWebSocket.CONNECTING) throw new Error('fake WebSocket: not connecting');
    this.fail();
  }

  /** An open connection is lost without a close frame (Wi-Fi gone, Nova rebooted). */
  drop(): void {
    this.fail();
  }

  /** The server closes cleanly with a status, as for a frame over 125 bytes (1009). */
  serverClose(code = 1000, reason = ''): void {
    this.finish(code, reason, true);
  }

  sendRaw(text: string): void {
    this.fire(new FakeMessageEvent(text));
  }

  sendJson(message: Json): void {
    this.sendRaw(JSON.stringify(message));
  }

  /** A complete `state` message (WsState). */
  sendState(state: Json, resync = false): void {
    this.sendJson({ type: 'state', seq: state.seq, resync, state });
  }

  /** An `info` message (WsInfo). */
  sendInfo(info: Json): void {
    this.sendJson({ type: 'info', info });
  }

  /** A charger `event` message (WsEvent). */
  sendEvent(seq: number, event: Json, ageMs = 0): void {
    this.sendJson({ type: 'event', seq, age_ms: ageMs, event });
  }

  /** A developer-console message (m1-web-ui D9 "Server to client"). */
  sendConsole(text: string, fields: { boot?: string; next?: number; dropped?: number; restarted?: boolean; rapi_console?: boolean } = {}): void {
    this.sendJson({ type: 'console', boot: '0a1b2c3d', next: 0, dropped: 0, restarted: false, rapi_console: false, ...fields, text });
  }

  /** A failed or lost connection: CLOSED first, then `error`, then `close` 1006, as a browser orders them. */
  private fail(): void {
    if (this.readyState === FakeWebSocket.CLOSED) return;
    this.readyState = FakeWebSocket.CLOSED;
    this.fire(new Event('error'));
    this.fire(new FakeCloseEvent(1006, '', false));
  }

  private finish(code: number, reason: string, wasClean: boolean): void {
    if (this.readyState === FakeWebSocket.CLOSED) return;
    this.readyState = FakeWebSocket.CLOSED;
    this.fire(new FakeCloseEvent(code, reason, wasClean));
  }

  private fire(event: Event): void {
    const handler = { open: this.onopen, message: this.onmessage, error: this.onerror, close: this.onclose }[event.type as 'open'];
    handler?.call(this, event);
    this.dispatchEvent(event);
  }
}

export class FakeWebSocketServer {
  readonly sockets: FakeWebSocket[] = [];
  /** What a new connection does by itself: `manual` waits for the test to `accept()` or `refuse()` it. */
  mode: 'manual' | 'open' | 'refuse' = 'manual';

  /** The constructor to install as `WebSocket`. */
  readonly WebSocket = (() => {
    const server = this;
    return class extends FakeWebSocket {
      constructor(url: string | URL) {
        super(String(url), server);
      }
    };
  })();

  get last(): FakeWebSocket {
    const socket = this.sockets.at(-1);
    if (!socket) throw new Error('fake WebSocket: no connection was opened');
    return socket;
  }

  /** Connections not yet closed. */
  get live(): FakeWebSocket[] {
    return this.sockets.filter((s) => s.readyState < FakeWebSocket.CLOSING);
  }
}
