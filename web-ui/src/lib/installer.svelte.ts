import { ApiError, type ApiClient, type ApiCode } from './api';

export type PinStatus = 'claimed' | 'unclaimed' | 'recovery_required';
type Action = 'claim' | 'login' | 'change' | 'lock';
type SetupAccess = 'claim' | 'login';

// The contract includes ASCII space at either end. Reject excess input without truncation.
export const pinFormat = /^[ -~]{6,32}$/;

/**
 * Nova answers a factory reset after the PIN check (about 0.34 s), the Off and up to `PAUSE_WAIT_MS` (10 s) for the
 * pause to settle: about 11.6 s, too close to the 15 s installer bound on a slow access point.
 */
const FACTORY_RESET_TIMEOUT_MS = 25_000;

/**
 * A 504, no answer at all (the client's abort, a dropped connection) or an unreadable success: the reset may be
 * running, so the state is read before another attempt is offered.
 */
function resetMayBeRunning(error: unknown): boolean {
  if (!(error instanceof ApiError)) return false;
  if (error.status === 504 || error.code === 'network_error') return true;
  return error.code === 'bad_response' && error.status >= 200 && error.status < 300;
}

/**
 * Page-wide access survives navigation, stream reconnects and a reload of the tab. Only ApiClient holds the token. After
 * a reload the token may be too old: the first installer request then gets 401, as after any session that ended.
 */
export function createInstaller(api: ApiClient) {
  let status = $state<PinStatus>();
  let unlocked = $state(api.hasToken);
  let claimedHere = $state(false);
  let busy = $state<Action | null>(null);
  let blockedUntil = $state(0);
  let notice = $state('');
  let refused = $state<'conflict' | 'unauthorized'>();
  let invalidField = $state('');
  let generation = 0;
  let resetReadRequired = $state(false);
  let resetRead: Promise<void> | undefined;
  let factoryResetBusy = $state(false);
  let denials = $state(0);

  function checkResetState() {
    if (!resetReadRequired) return;
    resetRead ??= api.get('/api/v1/state', true)
      .then(() => { resetReadRequired = false; })
      .finally(() => { resetRead = undefined; });
    return resetRead;
  }

  function reset() {
    generation++;
    api.forgetSession();
    unlocked = false;
    claimedHere = false;
    refused = undefined;
    notice = '';
    invalidField = '';
    blockedUntil = 0;
  }

  function observe(next: PinStatus | undefined) {
    if (next === status) return;
    // The first snapshot of a claimed unit confirms the session kept by this tab. Later, the claim response, login and
    // snapshot can arrive in either order.
    const keepsSession = next === 'claimed' &&
      (status === undefined || status === 'unclaimed' && (busy === 'claim' || claimedHere || refused));
    if (!keepsSession) reset();
    status = next;
  }

  function expired(code?: ApiCode) {
    unlocked = false;
    notice = code === 'wrong_pin' ? 'wrong_current' : 'ended';
    invalidField = '';
  }

  /** Nova refused a request with 401: the session ended, or a page that was open no longer is. */
  function denied(code?: ApiCode) {
    const had = unlocked;
    expired(code);
    if (!had) notice = '';
    // A wrong password typed again refuses that action, not the page.
    if (code !== 'wrong_pin') denials++;
  }

  function failed(action: Action, error: unknown, setup: boolean) {
    const e = error instanceof ApiError ? error : new ApiError('network_error', 0);
    if (action === 'lock') {
      notice = 'lock_failed';
    } else if (e.code === 'recovery_required' || e.code === 'pin_not_set') {
      if (refused !== 'conflict') observe(e.code === 'pin_not_set' ? 'unclaimed' : 'recovery_required');
    } else if (e.unauthorized) {
      if (setup) refused ??= 'unauthorized';
      notice = action === 'login' || action === 'claim' ? 'wrong' : e.code === 'wrong_pin' ? 'wrong_current' : 'ended';
    } else if (e.status === 429) {
      const seconds = e.details.retry_after_s;
      blockedUntil = Date.now() + (typeof seconds === 'number' && seconds > 0 ? seconds : 1) * 1000;
    } else if (e.code === 'not_sent') {
      notice = 'not_sent';
    } else if (action === 'change' && (e.code === 'network_error' || e.code === 'bad_response' || e.code === 'outcome_unknown')) {
      api.forgetSession();
      unlocked = false;
      notice = 'unknown';
    } else if (action === 'claim' && (e.code === 'network_error' || e.code === 'bad_response' || e.code === 'outcome_unknown')) {
      notice = claimedHere || refused === 'conflict' ? 'failed' : 'claim_unknown';
    } else if (e.status === 422) {
      invalidField = 'new';
      notice = 'invalid';
    } else {
      notice = e.code === 'storage_error' ? 'storage' : 'failed';
    }
  }

  async function claim(pin: string) {
    const started = generation;
    let conflict = false;
    try {
      await api.request({ method: 'POST', path: '/api/v1/auth/pin', kind: 'installer', body: { new_pin: pin } });
    } catch (error) {
      if (!(error instanceof ApiError && error.status === 409 && error.code === 'pin_already_set')) throw error;
      conflict = true;
    }
    if (started !== generation) return;
    if (!conflict) claimedHere = true;
    try {
      // A refused POST may be a re-send of a claim whose first answer was lost (F47).
      await api.login(pin);
      if (started === generation) claimedHere = true;
    } catch (error) {
      if (started === generation && conflict) refused = 'conflict';
      throw error;
    }
  }

  // The promise carries the result only. PIN fields and their values never enter reactive state.
  async function run(action: Action, request: () => Promise<unknown>, setup = false) {
    const started = generation;
    busy = action;
    // A refused claim (D7: 409 then a failed login, or 401 with `pin_status` claimed) stays a possible takeover through
    // later wrong PINs, lockouts and network errors: only a login that succeeds clears it (or a real change of
    // `pin_status`, through reset()). A plain wrong PIN on "Continue setup" thus keeps the alert: a fail-safe false alarm.
    notice = '';
    invalidField = '';
    try {
      await request();
      if (started !== generation) {
        api.forgetSession();
        return;
      }
      if (action === 'change') {
        api.forgetSession();
        notice = 'changed';
      }
      unlocked = action === 'login' || action === 'claim';
      if (unlocked) refused = undefined;
    } catch (error) {
      if (started === generation) failed(action, error, setup);
    } finally {
      busy = null;
    }
  }

  return {
    observe, reset, expired, denied, checkResetState,
    get denials() { return denials; },
    /** A login made by another form than the login one. */
    async login(pin: string) {
      await api.login(pin);
      unlocked = true;
      refused = undefined;
    },
    get resetReadRequired() { return resetReadRequired; },
    get factoryResetBusy() { return factoryResetBusy; },
    async factoryReset(current_pin: string) {
      if (factoryResetBusy || resetReadRequired) throw new ApiError('not_sent', 0);
      factoryResetBusy = true;
      try {
        await api.request({
          method: 'POST', path: '/api/v1/installer/factory-reset', kind: 'installer', bearer: true,
          body: { current_pin, confirm: 'factory-reset' }, timeoutMs: FACTORY_RESET_TIMEOUT_MS,
        });
      } catch (error) {
        if (resetMayBeRunning(error)) resetReadRequired = true;
        throw error;
      } finally {
        factoryResetBusy = false;
      }
    },
    get status() { return claimedHere && status === 'unclaimed' ? 'claimed' : status; },
    get claimedHere() { return claimedHere; },
    get possibleTakeover() { return refused === 'conflict' || refused === 'unauthorized' && status === 'claimed'; },
    get unlocked() { return unlocked; },
    get busy() { return busy; },
    get invalidField() { return invalidField; },
    get notice() { return notice; },
    remaining(now: number) {
      return Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000));
    },
    submit(pin: string, next?: string, repeat?: string, setup?: SetupAccess) {
      const creating = setup === 'claim';
      if (busy || this.status !== (creating ? 'unclaimed' : 'claimed') || Date.now() < blockedUntil) return;
      if (creating) {
        if (!pinFormat.test(pin)) {
          invalidField = 'new';
          notice = 'invalid';
        } else if (pin !== next) {
          invalidField = 'repeat';
          notice = next && pinFormat.test(next) ? 'mismatch' : 'invalid';
        } else {
          return run('claim', () => claim(pin), true);
        }
        return;
      }
      if (!pinFormat.test(pin)) {
        invalidField = unlocked ? 'current' : 'pin';
        notice = 'invalid';
      } else if (!unlocked) {
        return run('login', () => api.login(pin), setup === 'login');
      } else if (!next || !pinFormat.test(next)) {
        invalidField = 'new';
        notice = 'invalid';
      } else if (next !== repeat) {
        invalidField = 'repeat';
        notice = repeat && pinFormat.test(repeat) ? 'mismatch' : 'invalid';
      } else {
        return run('change', () => api.installer('POST', '/api/v1/auth/pin', { current_pin: pin, new_pin: next }));
      }
    },
    lock() {
      if (!unlocked || busy) return;
      unlocked = false;
      return run('lock', () => api.logout());
    },
  };
}
