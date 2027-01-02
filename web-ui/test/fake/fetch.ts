// A scriptable `fetch`. It answers what the test scripted, records every request, and fails on two requests to Nova
// in flight at once (I13: a third connection makes the access point reset the request). The hosts of the help and of the published versions take no
// slot of the charger: their requests are recorded under their whole URL and may run beside Nova's.
import { unknownFields, type Json } from './fixtures';

export type Reply =
  | { kind: 'json'; status: number; body?: Json; delayMs?: number }
  | { kind: 'network_error' }
  | { kind: 'text'; status: number; body: string; delayMs?: number }
  /** Status 200, then the same chunk for as long as it is read; an empty chunk is a body that never comes. */
  | { kind: 'stream'; chunk: string }
  /** The request never ends by itself; only an abort ends it (a browser timeout or a stalled Nova). */
  | { kind: 'silence' };

export interface RecordedRequest {
  method: string;
  path: string;
  headers: Record<string, string>;
  body: string | null;
  credentials?: RequestCredentials;
  /** Recorded for the help's host only. */
  referrerPolicy?: ReferrerPolicy;
  /** Set when the caller aborted the request or cancelled its body. */
  aborted?: boolean;
  /** Characters of a `stream` reply taken by the reader. */
  taken?: number;
}

interface Rule {
  method: string;
  path: string;
  replies: Reply[];
}

export const json = (status: number, body?: Json, delayMs?: number): Reply => ({ kind: 'json', status, body, delayMs });
export const apiError = (status: number, code: string, extra: Json = {}): Reply => json(status, { error: { code, ...extra } });
/** 503 before the upgrade or on a busy server. */
export const tooManyClients = (): Reply => apiError(503, 'too_many_clients');
/** The charger loop did not answer in time: the outcome of a command is unknown. */
export const outcomeUnknown = (): Reply => apiError(504, 'outcome_unknown');
export const networkError = (): Reply => ({ kind: 'network_error' });
export const silence = (): Reply => ({ kind: 'silence' });
export const text = (status: number, body: string, delayMs?: number): Reply => ({ kind: 'text', status, body, delayMs });
export const stream = (chunk: string): Reply => ({ kind: 'stream', chunk });

export class FakeFetch {
  readonly requests: RecordedRequest[] = [];
  /** Every violation found, in order: overlapping requests and requests nobody scripted. */
  readonly violations: string[] = [];
  private rules: Rule[] = [];
  private defaults: Rule[] = [];
  private inFlight: string | null = null;

  /**
   * Script the answer to `METHOD path`. Several replies are used in order and the last one repeats.
   * The path is the pathname and query as sent for Nova, and the whole URL for the help's host.
   */
  on(method: string, path: string, ...replies: Reply[]): this {
    this.rules.push({ method: method.toUpperCase(), path, replies });
    return this;
  }

  /** As `on`, for what a page reads whatever a test is about: used while the test scripts nothing for it. */
  byDefault(method: string, path: string, reply: Reply): this {
    this.defaults.push({ method, path, replies: [reply] });
    return this;
  }

  /** Requests of `METHOD path`, in order. */
  sent(method: string, path: string): RecordedRequest[] {
    return this.requests.filter((r) => r.method === method.toUpperCase() && r.path === path);
  }

  /** Throws when a test broke I13 or sent a request it did not script. Call it in `afterEach`. */
  verify(): void {
    if (this.violations.length) throw new Error(`fake API: ${this.violations.join('; ')}`);
  }

  readonly fetch = (input: RequestInfo | URL, init: RequestInit = {}): Promise<Response> => {
    const url = new URL(input instanceof Request ? input.url : String(input), 'http://nova.local');
    // Nova also answers on its station address, so only the hosts of the help and of the published versions are not Nova.
    const nova = !['raw.githubusercontent.com', 'kipk.github.io'].includes(url.host);
    const request: RecordedRequest = {
      method: (init.method ?? 'GET').toUpperCase(),
      path: nova ? url.pathname + url.search : url.href,
      headers: Object.fromEntries(new Headers(init.headers).entries()),
      body: typeof init.body === 'string' ? init.body : null,
      credentials: init.credentials,
    };
    if (!nova) request.referrerPolicy = init.referrerPolicy;
    this.requests.push(request);
    const label = `${request.method} ${request.path}`;
    const unknown = nova && request.body ? unknownFields(request.method, request.path, request.body) : [];
    if (unknown.length) this.violations.push(`fields that the contract does not know, ${label}: ${unknown.join(', ')}`);

    // A download is beside the other requests, as the page sends it (m6-language-packs D6).
    const slot = nova && !(request.method === 'PUT' && request.path.startsWith('/api/v1/languages/'));
    if (slot && this.inFlight !== null) {
      this.violations.push(`two requests in flight (I13): ${this.inFlight} and ${label}`);
      return Promise.reject(new TypeError('fake API: overlapping requests'));
    }
    const matches = (r: Rule) => r.method === request.method && r.path === request.path;
    const rule = this.rules.find(matches) ?? this.defaults.find(matches);
    if (!rule) {
      this.violations.push(`unscripted request ${label}`);
      return Promise.reject(new TypeError(`fake API: unscripted request ${label}`));
    }
    const reply = rule.replies.length > 1 ? (rule.replies.shift() as Reply) : rule.replies[0]!;

    if (slot) this.inFlight = label;
    return new Promise<Response>((resolve, reject) => {
      const signal = init.signal ?? null;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const end = (settle: () => void): void => {
        clearTimeout(timer);
        signal?.removeEventListener('abort', onAbort);
        if (slot) this.inFlight = null;
        settle();
      };
      const onAbort = (): void => end(() => {
        request.aborted = true;
        reject(new DOMException('The operation was aborted.', 'AbortError'));
      });
      if (signal?.aborted) return onAbort();
      signal?.addEventListener('abort', onAbort);

      if (reply.kind === 'silence') return;
      if (reply.kind === 'network_error') {
        timer = setTimeout(() => end(() => reject(new TypeError('Failed to fetch'))), 0);
        return;
      }
      if (reply.kind === 'stream') {
        const chunk = new TextEncoder().encode(reply.chunk);
        request.taken = 0;
        const body = new ReadableStream<Uint8Array>({
          start: (controller) => signal?.addEventListener('abort', () => {
            request.aborted = true;
            controller.error(new DOMException('The operation was aborted.', 'AbortError'));
          }),
          pull: (controller) => {
            if (!chunk.length) return new Promise<void>(() => {});
            // A reader that never stops would hang the test: it ends far beyond every limit instead.
            if (request.taken! > 100_000) return controller.close();
            request.taken! += reply.chunk.length;
            controller.enqueue(chunk);
          },
          cancel: () => { request.aborted = true; },
        }, { highWaterMark: 0 });
        return end(() => resolve(new Response(body)));
      }
      const respond = (): void =>
        end(() =>
          resolve(reply.kind === 'text' ? new Response(reply.body, { status: reply.status }) :
            new Response(reply.body === undefined ? null : JSON.stringify(reply.body), {
              status: reply.status,
              headers: reply.body === undefined ? {} : { 'content-type': 'application/json' },
            }),
          ),
        );
      if (reply.delayMs) timer = setTimeout(respond, reply.delayMs);
      else queueMicrotask(respond);
    });
  };
}
