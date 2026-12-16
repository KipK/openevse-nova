import { ApiError, type ApiClient, type ApiCode } from './api';

export type PinStatus = 'claimed' | 'unclaimed' | 'recovery_required';
type Action = 'claim' | 'login' | 'change' | 'lock';

// The contract includes ASCII space at either end. Reject excess input without truncation.
export const pinFormat = /^[ -~]{6,32}$/;

/** Page-wide access survives navigation and stream reconnects. Only ApiClient holds the token. */
export function createInstaller(api: ApiClient) {
  let status = $state<PinStatus>();
  let unlocked = $state(false);
  let claimedHere = $state(false);
  let busy = $state<Action | null>(null);
  let blockedUntil = $state(0);
  let notice = $state('');
  let invalidField = $state('');
  let generation = 0;
  let resetReadRequired = $state(false);
  let resetRead: Promise<void> | undefined;
  let factoryResetBusy = $state(false);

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
    notice = '';
    invalidField = '';
    blockedUntil = 0;
  }

  function observe(next: PinStatus | undefined) {
    if (next === status) return;
    // A snapshot can report our claim before the POST or login has answered.
    if (!(status === 'unclaimed' && next === 'claimed' && (busy === 'claim' || claimedHere))) reset();
    status = next;
  }

  function expired(code?: ApiCode) {
    unlocked = false;
    notice = code === 'wrong_pin' ? 'wrong_current' : 'ended';
    invalidField = '';
  }

  function failed(action: Action, error: unknown) {
    const e = error instanceof ApiError ? error : new ApiError('network_error', 0);
    if (action === 'lock') {
      notice = 'lock_failed';
    } else if (e.code === 'recovery_required' || e.code === 'pin_not_set') {
      observe(e.code === 'pin_not_set' ? 'unclaimed' : 'recovery_required');
    } else if (e.status === 401) {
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
      notice = claimedHere ? 'failed' : 'claim_unknown';
    } else if (e.status === 422) {
      invalidField = 'new';
      notice = 'invalid';
    } else {
      notice = e.code === 'storage_error' ? 'storage' : 'failed';
    }
  }

  // The promise carries the result only. PIN fields and their values never enter reactive state.
  async function run(action: Action, request: () => Promise<unknown>) {
    const started = generation;
    busy = action;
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
    } catch (error) {
      if (started === generation) failed(action, error);
    } finally {
      busy = null;
    }
  }

  return {
    observe, reset, expired, checkResetState,
    get resetReadRequired() { return resetReadRequired; },
    get factoryResetBusy() { return factoryResetBusy; },
    async factoryReset(current_pin: string) {
      if (factoryResetBusy || resetReadRequired) throw new ApiError('not_sent', 0);
      factoryResetBusy = true;
      try {
        await api.installer('POST', '/api/v1/installer/factory-reset', { current_pin, confirm: 'factory-reset' });
      } catch (error) {
        if (error instanceof ApiError && error.status === 504) resetReadRequired = true;
        throw error;
      } finally {
        factoryResetBusy = false;
      }
    },
    get status() { return claimedHere && status === 'unclaimed' ? 'claimed' : status; },
    get claimedHere() { return claimedHere; },
    get unlocked() { return unlocked; },
    get busy() { return busy; },
    get invalidField() { return invalidField; },
    get notice() { return notice; },
    remaining(now: number) {
      return Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000));
    },
    submit(pin: string, next?: string, repeat?: string, claim = false) {
      if (busy || this.status !== (claim ? 'unclaimed' : 'claimed') || Date.now() < blockedUntil) return;
      if (claim) {
        if (!pinFormat.test(pin)) {
          invalidField = 'new';
          notice = 'invalid';
        } else if (pin !== next) {
          invalidField = 'repeat';
          notice = next && pinFormat.test(next) ? 'mismatch' : 'invalid';
        } else {
          return run('claim', async () => {
            const started = generation;
            await api.request({ method: 'POST', path: '/api/v1/auth/pin', kind: 'installer', body: { new_pin: pin } });
            if (started !== generation) return;
            claimedHere = true;
            await api.login(pin);
          });
        }
        return;
      }
      if (!pinFormat.test(pin)) {
        invalidField = unlocked ? 'current' : 'pin';
        notice = 'invalid';
      } else if (!unlocked) {
        return run('login', () => api.login(pin));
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
