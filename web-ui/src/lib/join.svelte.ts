// One Wi-Fi join (m1-setup-network D7, I9, I14): `POST installer/wifi-join`, then its outcome from `info.network.join`.
// The 202 only says Nova took the request. Through the station the link drops right after it, so a lost 202 is
// decided from the next info: the first join numbered above the one noted before sending is this join's.
import { untrack } from 'svelte';
import { installerError } from './system.svelte';
import type { createConnection, Info } from './connection.svelte';

type Connection = ReturnType<typeof createConnection>;
export type JoinPhase = 'idle' | 'sending' | 'busy' | 'connecting' | 'joined' | 'failed' | 'refused' | 'not_applied' | 'unconfirmed';

export const JOIN_PATH = '/api/v1/installer/wifi-join';
export const BUSY_RETRY_MS = 3000;
export const BUSY_LIMIT_MS = 30_000;
/** No outcome after this long: the page shows how to reach Nova on the new network, and keeps checking. */
export const GONE_MS = 60_000;
/** With the stream alive and no new info, a lost reply is decided from the info already held. */
const STALE_MS = 10_000;

/** `join` numbers grow and skip 0 on wrap: "above" is modular. */
export function isAfter(join: number, previous: number) {
  const gap = (join - previous) >>> 0;
  return gap > 0 && gap < 2 ** 31;
}

export function createJoin(connection: Connection) {
  let phase = $state<JoinPhase>('idle');
  let message = $state('');
  let field = $state<string>();
  let gone = $state(false);
  let staleOk = $state(false);
  let attempt = 0;
  let body: { wifi_ssid: string; wifi_psk?: string } | undefined;
  let requested = '';
  let before = 0;
  let beforeSsid: string | undefined;
  let own: number | undefined;
  let lostAt: unknown;
  let busySince = 0;
  const timers = new Set<ReturnType<typeof setTimeout>>();

  function later(action: () => void, ms: number) {
    const timer = setTimeout(() => { timers.delete(timer); action(); }, ms);
    timers.add(timer);
  }

  function clearTimers() {
    for (const timer of timers) clearTimeout(timer);
    timers.clear();
  }

  function end(next: JoinPhase, why = '') {
    clearTimers();
    body = undefined;
    gone = false;
    message = why;
    phase = next;
  }

  function watch() {
    gone = false;
    later(() => { gone = true; }, GONE_MS);
  }

  async function send(mine: number) {
    if (!body) return;
    if (phase !== 'busy') phase = 'sending';
    try {
      const reply = await connection.api.installer<{ join: number }>('POST', JOIN_PATH, body);
      if (mine !== attempt) return;
      own = reply.join;
      body = undefined;
      phase = 'connecting';
      watch();
    } catch (error) {
      if (mine !== attempt) return;
      const failure = installerError(error);
      if (failure.code === 'busy') {
        const waited = Date.now() - busySince;
        if (waited + BUSY_RETRY_MS > BUSY_LIMIT_MS) return end('failed', 'wifi.join_busy_gave_up');
        phase = 'busy';
        later(() => void send(mine), BUSY_RETRY_MS);
      } else if (failure.code === 'invalid_field' || failure.code === 'invalid_body') {
        field = String(failure.details.field ?? '');
        end('refused', field === 'wifi_ssid' ? 'wifi.invalid_ssid' : field === 'wifi_psk' ? 'wifi.invalid_password' : 'wifi.join_refused');
      } else if (failure.code === 'not_sent') {
        end('refused', 'auth.not_sent');
      } else if (failure.status === 0 || failure.code === 'bad_response' || failure.code === 'outcome_unknown') {
        // The reply is lost: Nova may have taken the request (R6).
        body = undefined;
        lostAt = connection.info;
        phase = 'connecting';
        watch();
        later(() => { staleOk = true; }, STALE_MS);
      } else {
        end('refused', failure.status === 401 ? 'auth.ended' : 'wifi.join_refused');
      }
    }
  }

  function outcome(info: Info | null) {
    const join = info?.network?.join ?? null;
    const station = info?.network?.station ?? null;
    if (own === undefined) {
      // Only an info received after the reply was lost can decide, or the held one once the stream is alive again.
      if (!info || (info === lostAt && !(staleOk && connection.health.layer !== 'browser'))) return;
      if (join && isAfter(join.join, before)) own = join.join;
      else if (join) return end('not_applied', 'wifi.join_not_applied');
      else if (!station) return;
      else if (station.ssid !== requested) return end('not_applied', 'wifi.join_not_applied');
      else if (station.ssid === beforeSsid) return end('unconfirmed', 'wifi.join_unconfirmed');
      else return end('joined');
    }
    if (join?.join !== own) return; // another join's outcome (I9)
    if (join.state === 'joined') end('joined');
    else if (join.state === 'failed') end('failed', 'wifi.join_' + (join.reason ?? 'failed'));
  }

  $effect(() => {
    const info = connection.info;
    void staleOk;
    void connection.health.layer;
    if (phase === 'connecting') untrack(() => outcome(info));
  });

  $effect(() => clearTimers);

  return {
    get phase() { return phase; },
    get message() { return message; },
    get field() { return field; },
    get gone() { return gone; },
    get working() { return phase === 'sending' || phase === 'busy' || phase === 'connecting'; },
    /** The password member is absent only for `psk === undefined` (R3). It is kept in memory until the 202. */
    start(ssid: string, psk?: string) {
      if (this.working) return;
      clearTimers();
      const info = connection.info;
      before = info?.network?.join?.join ?? 0;
      beforeSsid = info?.network?.station?.ssid;
      requested = ssid;
      own = undefined;
      lostAt = undefined;
      staleOk = false;
      field = undefined;
      message = '';
      busySince = Date.now();
      body = psk === undefined ? { wifi_ssid: ssid } : { wifi_ssid: ssid, wifi_psk: psk };
      void send(++attempt);
    },
    reset() {
      attempt++;
      end('idle');
    },
  };
}
