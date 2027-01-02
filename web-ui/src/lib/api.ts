// API client (design D2-D4). One HTTP request in flight page-wide (I13): requests wait in a queue and the next is sent
// when the previous has ended; only the state reads of a firmware upload run beside it (`watchUpload`). Re-reads are
// coalesced and go last; a queued request is dropped, never sent, once the health layer no longer allows it (I16). The
// installer token lives here and in the storage of this tab (I4, never in a cookie or URL), credentials are never
// logged (I19). Only Nova v1 routes (`/api/v1/...`) are called.
import { storedToken, storeToken, tokenFormat } from './prefs';

/** Codes of `api/openapi.yaml` error bodies, plus the three the client itself produces. */
export type ApiCode =
  | 'body_too_large' | 'boost_not_needed' | 'busy' | 'charge_in_progress' | 'clock_not_set' | 'command_refused' | 'confirmation_required' | 'console_disabled' | 'controller_disabled'
  | 'controller_state_unknown' | 'controller_total_changed' | 'download_failed' | 'duration_out_of_range' | 'energy_out_of_range' | 'gate_closed' | 'image_not_confirmed' | 'image_too_large'
  | 'import_not_allowed' | 'inputs_changed' | 'limits_not_set' | 'save_pending' | 'schedule_mode_active' | 'schedule_off' | 'session_changing' | 'solar_mode_active' | 'solar_off' | 'stuck_relay' | 'texts_too_long'
  | 'invalid_body' | 'invalid_field' | 'invalid_image' | 'languages_full' | 'length_required' | 'limit_out_of_range' | 'link_not_ready' | 'locked_out'
  | 'method_not_allowed' | 'mode_off' | 'not_found' | 'origin_rejected' | 'ota_unavailable' | 'outcome_unknown'
  | 'pause_not_confirmed' | 'pin_already_set' | 'pin_not_set' | 'pin_required' | 'recovery_required' | 'scan_failed'
  | 'storage_error' | 'stored_apply_pending' | 'too_many_clients' | 'too_soon' | 'unauthorized'
  | 'badge_required' | 'list_full' | 'name_taken' | 'reader_unavailable' | 'scan_running' | 'settings_unreadable'
  | 'unsupported_media_type' | 'update_in_progress' | 'upgrade_required' | 'vehicle_connected' | 'vehicle_value_unavailable' | 'wrong_pin'
  /** fetch rejected: the request may or may not have reached Nova (outcome unknown, never re-sent). */
  | 'network_error'
  /** An answer that is not the documented JSON error body (or a success body that is not JSON). */
  | 'bad_response'
  /** Dropped from the queue before it was sent (I16). Nothing reached Nova. */
  | 'not_sent';

export class ApiError extends Error {
  constructor(
    readonly code: ApiCode,
    /** HTTP status, 0 when no answer arrived. */
    readonly status: number,
    /** Other members of `error`, e.g. `retry_after_s`, `field`. */
    readonly details: Readonly<Record<string, unknown>> = {},
  ) {
    super(code);
    this.name = 'ApiError';
  }

  /** Nova refused the session or the password. A proxy's login answers 401 too, without Nova's error body. */
  get unauthorized(): boolean {
    return this.status === 401 && this.code !== 'bad_response';
  }
}

/** What a request is, for the health layer: `read` (state and re-reads), `command` (charge commands), `installer`. */
export type RequestKind = 'read' | 'command' | 'installer';

export interface ApiOptions {
  /** Asked at send time and on `revalidate()`: false drops the queued request of that kind (I16). */
  allows: (kind: RequestKind) => boolean;
  fetch?: typeof fetch;
  onUnauthorized?: (code?: ApiCode) => void;
}

export interface Req {
  method: 'GET' | 'POST' | 'PUT' | 'DELETE';
  /** `/api/v1/...` */
  path: string;
  kind: RequestKind;
  /** Sent as JSON, or as it is when it is bytes. */
  body?: unknown;
  onSend?: () => void;
  /** Send the installer token as a bearer header. */
  bearer?: boolean;
  /** The body carries the password again: its `wrong_pin` ends no session. */
  stepUp?: boolean;
  /** Step-up installer PIN: sent as `Nova-Installer-Pin`, base64 of its bytes (firmware upload). */
  pin?: string;
  /** Overrides the kind's bound (`TIMEOUT_MS`) for a request that Nova answers late by design. */
  timeoutMs?: number;
}

interface Entry {
  req: Req;
  key: string | null;
  promise: Promise<unknown>;
  resolve: (v: unknown) => void;
  reject: (e: ApiError) => void;
}

const JSON_TYPE = 'application/json';
const BYTES_TYPE = 'application/octet-stream';

/**
 * Client-side bound of one request, by kind (ms). A silent peer (Wi-Fi drop, Nova power cut) must not hold the
 * page-wide queue (I13): a command clicked after a reconnect would wait behind the dead request. Nova answers a command
 * or 504s it within about 1 s (F34); an aborted command is a `network_error`, outcome unknown, never re-sent (I3). The
 * firmware upload does not use this path: it has its own transport and timeout.
 */
const TIMEOUT_MS: Readonly<Record<RequestKind, number>> = { command: 10_000, read: 15_000, installer: 15_000 };

/** Standard base64 with padding of the PIN's UTF-8 bytes (a PIN may start or end with a space, headers strip those). */
function base64(text: string): string {
  let bin = '';
  for (const b of new TextEncoder().encode(text)) bin += String.fromCharCode(b);
  return btoa(bin);
}

/** What the state says of an update: the gate `firmware_update`, and the bytes received once the size is known. */
export interface UpdateState {
  /** Charger events since its start: lower than before after a restart. */
  seq?: number;
  closed_gates?: string[];
  firmware_update?: { received_bytes: number; total_bytes: number } | null;
}

/**
 * The progress of an update is what Nova has received of the image (`firmware_update` of the state), not what the browser
 * has handed to its system. One read at a time, the next 1 s after the previous one ended, until the returned function is
 * called. They run beside the update, outside the queue and the health layer: a failed one changes nothing.
 */
function watchUpload(seen: (state: UpdateState) => void): () => void {
  let ended = false;
  let abort: AbortController | undefined;
  // The pause before a read, then the bound of that read.
  let timer = setTimeout(read, 1000);
  async function read() {
    const current = (abort = new AbortController());
    timer = setTimeout(() => current.abort(), 5000);
    try {
      const res = await fetch('/api/v1/state', { signal: current.signal, cache: 'no-store', credentials: 'same-origin' });
      const state: UpdateState = await res.json();
      if (!ended) seen(state);
    } catch {
      // The next read may answer.
    }
    clearTimeout(timer);
    if (!ended) timer = setTimeout(read, 1000);
  }
  return () => {
    ended = true;
    clearTimeout(timer);
    abort?.abort();
  };
}

export async function decode(res: Response): Promise<unknown> {
  let body: unknown;
  try {
    body = await res.json();
  } catch {
    throw new ApiError('bad_response', res.status);
  }
  if (res.ok) return body;
  const err = (body as { error?: { code?: unknown } } | null)?.error;
  if (!err || typeof err !== 'object' || typeof err.code !== 'string') throw new ApiError('bad_response', res.status);
  const { code, ...details } = err as { code: string } & Record<string, unknown>;
  throw new ApiError(code as ApiCode, res.status, details);
}

export class ApiClient {
  private token = storedToken();
  private queue: Entry[] = [];
  private busy = false;
  private readonly idleWaiters: (() => void)[] = [];
  private readonly allows: ApiOptions['allows'];
  private readonly doFetch: typeof fetch;
  private readonly onUnauthorized?: (code?: ApiCode) => void;

  constructor(options: ApiOptions) {
    this.allows = options.allows;
    this.onUnauthorized = options.onUnauthorized;
    this.doFetch = options.fetch ?? ((...a) => fetch(...a));
  }

  get hasToken(): boolean {
    return this.token !== null;
  }

  /**
   * Send a request through the queue. `coalesceKey` marks a re-read: a queued entry with the same key is reused
   * (same promise) and moved last. Commands and installer requests go before the queued re-reads.
   */
  request<T = unknown>(req: Req, coalesceKey?: string): Promise<T> {
    const key = coalesceKey ?? null;
    if (key !== null) {
      const queued = this.queue.find((e) => e.key === key);
      if (queued) {
        queued.req.onSend = req.onSend;
        this.queue = [...this.queue.filter((e) => e !== queued), queued];
        return queued.promise as Promise<T>;
      }
    }
    if (!this.allows(req.kind)) return Promise.reject(new ApiError('not_sent', 0));
    let resolve!: Entry['resolve'];
    let reject!: Entry['reject'];
    const promise = new Promise<unknown>((res, rej) => ((resolve = res), (reject = rej)));
    const entry: Entry = { req, key, promise, resolve, reject };
    if (key !== null) this.queue.push(entry);
    else {
      const firstReread = this.queue.findIndex((e) => e.key !== null);
      this.queue.splice(firstReread < 0 ? this.queue.length : firstReread, 0, entry);
    }
    void this.pump();
    return promise as Promise<T>;
  }

  /** The health layer calls this when it changed: queued requests no longer allowed are dropped now (I16). */
  revalidate(): void {
    const kept: Entry[] = [];
    for (const e of this.queue) {
      if (this.allows(e.req.kind)) kept.push(e);
      else e.reject(new ApiError('not_sent', 0));
    }
    this.queue = kept;
  }

  /** Drop everything not yet sent (page teardown, upload window). The request in flight is not touched. */
  clearQueue(): void {
    const dropped = this.queue;
    this.queue = [];
    for (const e of dropped) e.reject(new ApiError('not_sent', 0));
  }

  /** Wait for a request already sent to finish decoding before an exclusive upload starts. */
  whenIdle(): Promise<void> {
    if (!this.busy) return Promise.resolve();
    return new Promise((resolve) => this.idleWaiters.push(resolve));
  }

  get<T = unknown>(path: string, reread = false): Promise<T> {
    return this.request<T>({ method: 'GET', path, kind: 'read' }, reread ? `GET ${path}` : undefined);
  }

  /** A user charge command (`/api/v1/commands/...`). */
  command<T = unknown>(path: string, body: unknown = {}): Promise<T> {
    return this.request<T>({ method: 'POST', path, kind: 'command', body });
  }

  /**
   * An installer resource: bearer token, kept alive across a controller link loss. A write always carries a JSON
   * body (`{}` by default): Nova answers 415 to one without the media type (L3, `POST /installer/wifi-scan`).
   */
  installer<T = unknown>(method: Req['method'], path: string, body?: unknown, reread = false, onSend?: () => void): Promise<T> {
    if (method !== 'GET') body ??= {};
    return this.request<T>({ method, path, kind: 'installer', body, bearer: true, onSend }, reread ? `${method} ${path}` : undefined);
  }

  /** `POST /api/v1/auth/login`. The PIN is not kept: only the token it returns, in this tab. */
  async login(pin: string): Promise<{ idle_timeout_s: number; expires_in_s: number }> {
    const { token, ...rest } = await this.request<{ token: string; idle_timeout_s: number; expires_in_s: number }>({
      method: 'POST', path: '/api/v1/auth/login', kind: 'installer', body: { pin },
    });
    if (typeof token !== 'string' || !tokenFormat.test(token)) throw new ApiError('bad_response', 200);
    this.token = token;
    storeToken(token);
    return rest;
  }

  /** `POST /api/v1/auth/logout`. The token is dropped whatever the answer, and at once from the tab: a reload may come first. */
  async logout(): Promise<void> {
    storeToken(null);
    try {
      if (this.token !== null) await this.request({ method: 'POST', path: '/api/v1/auth/logout', kind: 'installer', body: {}, bearer: true });
    } finally {
      this.forgetSession();
    }
  }

  /** No queued authenticated operation may run after its session ends. */
  forgetSession(): void {
    this.token = null;
    storeToken(null);
    this.queue = this.queue.filter(entry => {
      if (!entry.req.bearer) return true;
      entry.reject(new ApiError('not_sent', 0));
      return false;
    });
  }

  private async pump(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      for (;;) {
        this.revalidate();
        const entry = this.queue.shift();
        if (!entry) return;
        try {
          entry.resolve(await this.send(entry.req));
        } catch (e) {
          entry.reject(e instanceof ApiError ? e : new ApiError('network_error', 0));
        }
      }
    } finally {
      this.busy = false;
      for (const resolve of this.idleWaiters.splice(0)) resolve();
    }
  }

  /**
   * Exclusive transport: call only after beginUpload() closes the stream and drains the HTTP queue.
   * A null `pin`: the Firmware page is open, and neither the session nor the password is sent.
   * `image` is a file to send, or the published version that Nova is to download itself.
   */
  async updateFirmware(image: { file: File; foreign: boolean } | string, pin: string | null, signal: AbortSignal,
    seen: (state: UpdateState) => void) {
    if (pin !== null && !this.token) throw new ApiError('unauthorized', 401);
    const download = typeof image === 'string';
    const stopWatching = watchUpload(seen);
    const response = await new Promise<Response>((resolve, reject) => {
      const xhr = new XMLHttpRequest();
      const networkError = () => reject(new ApiError('network_error', 0));
      const abort = () => xhr.abort();
      if (signal.aborted) return networkError();
      xhr.onload = () => {
        try {
          resolve(new Response(xhr.status === 204 || xhr.status === 205 || xhr.status === 304 ? null : xhr.responseText,
            { status: xhr.status }));
        } catch {
          networkError();
        }
      };
      xhr.onerror = xhr.onabort = xhr.ontimeout = networkError;
      xhr.onloadend = () => signal.removeEventListener('abort', abort);
      let route = '/api/v1/installer/firmware';
      if (download) route += '/download';
      else if (image.foreign) route += '?confirm=foreign-image';
      xhr.open('POST', route);
      xhr.timeout = 305_000;
      xhr.setRequestHeader('Content-Type', download ? JSON_TYPE : BYTES_TYPE);
      if (pin !== null) {
        xhr.setRequestHeader('Authorization', 'Bearer ' + this.token);
        xhr.setRequestHeader('Nova-Installer-Pin', base64(pin));
      }
      signal.addEventListener('abort', abort, { once: true });
      try {
        xhr.send(download ? JSON.stringify({ version: image }) : image.file);
      } catch {
        signal.removeEventListener('abort', abort);
        networkError();
      }
    }).finally(stopWatching);
    const body = await this.decodeResponse(response, true) as { version?: unknown } | null;
    if (response.status !== 202 || typeof body?.version !== 'string') throw new ApiError('bad_response', response.status);
    return body.version;
  }

  private async decodeResponse(response: Response, bearer: boolean, stepUp?: boolean) {
    try {
      return await decode(response);
    } catch (error) {
      if (bearer && error instanceof ApiError && error.unauthorized && !(stepUp && error.code === 'wrong_pin')) {
        this.forgetSession();
        this.onUnauthorized?.(error.code);
      }
      throw error;
    }
  }

  private async send(req: Req): Promise<unknown> {
    const headers: Record<string, string> = {};
    const bytes = req.body instanceof Uint8Array ? req.body as Uint8Array<ArrayBuffer> : undefined;
    if (req.body !== undefined) headers['Content-Type'] = bytes ? BYTES_TYPE : JSON_TYPE;
    if (req.bearer && this.token !== null) headers['Authorization'] = `Bearer ${this.token}`;
    if (req.pin !== undefined) headers['Nova-Installer-Pin'] = base64(req.pin);
    // The logout request already has its header. Retire the token before pumping any later work.
    if (req.path === '/api/v1/auth/logout') this.forgetSession();
    // The bound covers the body too: a reply whose body stalls is cut as well.
    const abort = new AbortController();
    const timeout = setTimeout(() => abort.abort(), req.timeoutMs ?? TIMEOUT_MS[req.kind]);
    try {
      req.onSend?.();
      const res = await this.doFetch(req.path, {
        method: req.method,
        headers,
        body: bytes ?? (req.body === undefined ? undefined : JSON.stringify(req.body)),
        signal: abort.signal,
        cache: 'no-store',
        // Nova uses no cookie: they are for a proxy in front of it that asks for a login.
        credentials: 'same-origin',
      });
      return await this.decodeResponse(res, !!req.bearer, req.stepUp);
    } catch (e) {
      throw e instanceof ApiError ? e : new ApiError('network_error', 0);
    } finally {
      clearTimeout(timeout);
    }
  }
}

/**
 * Read a credential field, clear it at once, then send (I19): the value is in the DOM only until the request starts,
 * whatever its answer. Credential forms are posted by script only.
 */
export function sendCredential<T>(field: { value: string }, send: (value: string) => Promise<T>): Promise<T> {
  const value = field.value;
  field.value = '';
  return send(value);
}
