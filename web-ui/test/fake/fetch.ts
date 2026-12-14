// A scriptable `fetch`. It answers what the test scripted, records every request, and fails on two requests in
// flight at once (I13: a third connection makes the access point reset the request).
import type { Json } from './fixtures';

export type Reply =
  | { kind: 'json'; status: number; body?: Json; delayMs?: number }
  | { kind: 'network_error' }
  /** The request never ends by itself; only an abort ends it (a browser timeout or a stalled Nova). */
  | { kind: 'silence' };

export interface RecordedRequest {
  method: string;
  path: string;
  headers: Record<string, string>;
  body: string | null;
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

export class FakeFetch {
  readonly requests: RecordedRequest[] = [];
  /** Every violation found, in order: overlapping requests and requests nobody scripted. */
  readonly violations: string[] = [];
  private rules: Rule[] = [];
  private inFlight: string | null = null;

  /**
   * Script the answer to `METHOD path`. Several replies are used in order and the last one repeats.
   * The path is the pathname and query as sent.
   */
  on(method: string, path: string, ...replies: Reply[]): this {
    this.rules.push({ method: method.toUpperCase(), path, replies });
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
    const request: RecordedRequest = {
      method: (init.method ?? 'GET').toUpperCase(),
      path: url.pathname + url.search,
      headers: Object.fromEntries(new Headers(init.headers).entries()),
      body: typeof init.body === 'string' ? init.body : null,
    };
    this.requests.push(request);
    const label = `${request.method} ${request.path}`;

    if (this.inFlight !== null) {
      this.violations.push(`two requests in flight (I13): ${this.inFlight} and ${label}`);
      return Promise.reject(new TypeError('fake API: overlapping requests'));
    }
    const rule = this.rules.find((r) => r.method === request.method && r.path === request.path);
    if (!rule) {
      this.violations.push(`unscripted request ${label}`);
      return Promise.reject(new TypeError(`fake API: unscripted request ${label}`));
    }
    const reply = rule.replies.length > 1 ? (rule.replies.shift() as Reply) : rule.replies[0]!;

    this.inFlight = label;
    return new Promise<Response>((resolve, reject) => {
      const signal = init.signal ?? null;
      let timer: ReturnType<typeof setTimeout> | undefined;
      const end = (settle: () => void): void => {
        clearTimeout(timer);
        signal?.removeEventListener('abort', onAbort);
        this.inFlight = null;
        settle();
      };
      const onAbort = (): void => end(() => reject(new DOMException('The operation was aborted.', 'AbortError')));
      if (signal?.aborted) return onAbort();
      signal?.addEventListener('abort', onAbort);

      if (reply.kind === 'silence') return;
      if (reply.kind === 'network_error') {
        timer = setTimeout(() => end(() => reject(new TypeError('Failed to fetch'))), 0);
        return;
      }
      const respond = (): void =>
        end(() =>
          resolve(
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
