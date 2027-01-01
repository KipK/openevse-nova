import { createFirmware } from './firmware.svelte';
// One boot read and one live stream (D2). Transport callbacks update the shared view and API gate together.
import { ApiClient, type UpdateState } from './api';
import type { SessionLimit } from './charge';
import type { Vehicle } from './vehicle';
import { createInstaller, type PinStatus } from './installer.svelte';
import { createBuildCheck } from './build-check';
import type { Shedding } from './shedding';
import type { Solar } from './solar';
import { allowsRequest, deriveHealth, SILENCE_MS } from './health';
import type { Connection, HealthState } from './health';
import type { ScheduleState } from './schedule.svelte';

const STATE_PATH = '/api/v1/state';
const EVENTS_PATH = '/api/v1/events';
const INFO_PATH = '/api/v1/info';
const HIDDEN_MS = 60_000;
const RECENT_HTTP_MS = 5_000;
const CLOSE_GRACE_MS = 3_000;
const RETRY_MS = [0, 1_000, 2_000, 4_000, 8_000, 10_000];

export const capSources = ['comms_loss', 'cable', 'controller_max', 'installer', 'user', 'load_shedding', 'solar'] as const;
type CapSource = typeof capSources[number];

export interface State extends HealthState {
  /** Bytes received of an image, once its size is known. */
  firmware_update?: UpdateState['firmware_update'];
  seq: number;
  installer: { pin_status: PinStatus; commissioned: boolean; limits_rev?: number; system_rev?: number; shedding_rev?: number; solar_rev?: number };
  settings_rev: number;
  /** Absent from a unit without the schedule, as is `boost`. */
  schedule?: ScheduleState;
  boost?: { left_s: number | null } | null;
  /** Absent from a unit without load shedding, as are its cap and `installer.shedding_rev`. */
  shedding?: Shedding;
  /** Absent from a unit without solar charging, as are its cap and `installer.solar_rev`. */
  solar?: Solar;
  /** Nova's own meter (`energy.*`), never the controller's `$GU`. */
  energy: { session_wh: number; session_charge_time_s: number; session_open: boolean; total_wh: number };
  vehicle_connected: boolean | null;
  vehicle_wake: 'waking' | 'no_answer' | 'short' | null;
  resume_in_ms: number | null;
  session_limit: SessionLimit | null;
  /** Null without a vehicle topic. */
  vehicle?: Vehicle | null;
  closed_gates: string[];
  /** Access by badge; absent from a unit without it. */
  rfid?: 'off' | 'waiting' | 'granted' | 'unknown_badge' | 'reader_error' | 'settings_error';
  remote_start?: boolean;
  warnings: string[];
  clock: { state: 'unset' | 'synced' };
  status: HealthState['status'] & {
    fault_state: number | null;
    paused_by: 'mode_off' | 'user_pause' | 'gate' | 'min_off_time' | 'resuming' | null;
  };
  requested: { kind: 'run' | 'pause'; current_ma: number | null };
  limits: HealthState['limits'] & {
    permanent_ma: number;
    user_limit_ma: number;
    installer_max_ma: number;
    controller_max_ma: number | null;
    binding: CapSource;
    caps: Record<CapSource, number | null>;
    /** What a cable that lowers nothing carries at least, when the controller read it. */
    cable_at_least_ma?: number;
    temporary: { limit_ma: number; until_unix_s: number } | null;
    /** The current a hot controller applies, else null. Not a cap. */
    temperature_ma: number | null;
  };
}

type StreamStateListener = (state: State | null) => void;

interface ControllerHealth {
  fault_counts: Record<'gfci' | 'ground' | 'stuck_relay', number> | null;
  /** Null: not reported. */
  safety_checks: Record<string, boolean | null>;
}

export interface Info {
  build: string;
  flash_erases?: Record<'nvs' | 'otadata' | 'app' | 'other', number>;
  hostname: string;
  firmware_version: string;
  device_id: string;
  /** The languages kept, each with the build that stored it. Absent while Nova still reads them after a start. */
  languages?: { code: string; version: string }[];
  /** The settings pages that need no session now. */
  open_pages: string[];
  /** Null until the installer chose it. */
  phases: 1 | 3 | null;
  controller: { firmware: string; rapi: string; health?: ControllerHealth } | null;
  network: {
    station: { ssid: string; ipv4: string; rssi_dbm: number } | null;
    access_point: { ssid: string; clients: number } | null;
    /** The latest Wi-Fi join of this boot (`POST installer/wifi-join`), null until one is requested. */
    join: { join: number; state: 'joining' | 'joined' | 'failed'; reason?: string } | null;
  };
}

export interface ConsoleCursor {
  after: number;
  boot: string;
}

export interface ConsoleMessage {
  type: 'console';
  boot: string;
  next: number;
  dropped: number;
  restarted: boolean;
  rapi_console: boolean;
  text: string;
}

type StreamMessage =
  | { type: 'state'; state: State }
  | { type: 'info'; info: Info }
  | ConsoleMessage;

type Status = 'waiting' | 'live' | 'lost' | 'suspended' | 'upload';
type Stream = Pick<EventTarget, 'addEventListener' | 'removeEventListener'>
  & Pick<WebSocket, 'send' | 'close'> & { readonly readyState: number };
type Timer = ReturnType<typeof setTimeout>;
type HttpOutcome = 'response' | 'network_error';

export interface ConnectionOptions {
  fetch?: typeof fetch;
  WebSocket?: new (url: string) => Stream;
  reload?: () => void;
  random?: () => number;
  /** Read `GET /api/v1/info` once at start (setup access point), for a page whose stream may not deliver `info`. */
  loadInfo?: boolean;
}

export function createConnection(options: ConnectionOptions = {}) {
  let latest = $state.raw<State | null>(null);
  let latestAtMs = $state<number | null>(null);
  let info = $state.raw<Info | null>(null);
  let connection = $state.raw<Connection>({ open: false, lastMessageAtMs: null });
  let status = $state<Status>('waiting');
  let refused = $state(false);
  // Which halves of an unreadable MQTT record are still to be saved again. The first save ends the warning.
  let lost = $state.raw({ connection: false, measurements: false });
  let unreadable = false;
  let reason = $derived(status === 'lost' && refused ? 'refused' : status);
  let retryAtMs = $state<number | null>(null);
  let reconnectCount = $state(0);

  let running = false;
  let disposed = false;
  let suspended = false;
  let reloadPending = false;
  let bootPending = false;
  let admittingBoot = false;
  let lastHttpAt: number | null = null;
  let httpFailures = 0;
  let transientCloseAt: number | null = null;
  let failedAttempts = 0;
  let socket: Stream | null = null;
  let silenceTimer: Timer | undefined;
  let retryTimer: Timer | undefined;
  let hiddenTimer: Timer | undefined;
  let upload: {
    ready: Promise<void>;
    resolve: () => void;
    reject: (error: Error) => void;
    httpIdle: boolean;
    ended: boolean;
  } | null = null;
  const detachListeners = new Map<Stream, () => void>();
  const consoleListeners = new Set<(message: ConsoleMessage) => void>();
  const stateListeners = new Set<StreamStateListener>();
  // undefined means unsubscribed; null means replay from the oldest held line.
  let cursor: ConsoleCursor | null | undefined;

  function viewHealth(now: number) {
    const current = deriveHealth(connection, latest, now);
    if (current.layer !== 'browser') return current;
    const banner = reason === 'refused' ? { level: 'fault' as const, key: 'health.stream_refused' }
      : reason === 'lost' || reason === 'live' ? current.banner : null;
    return { ...current, banner, greyedAsOfMs: latestAtMs };
  }

  let health = $derived(viewHealth(Date.now()));

  function noteHttp(outcome: HttpOutcome) {
    if (!running) return;
    if (outcome === 'response') {
      lastHttpAt = Date.now();
    } else {
      lastHttpAt = null;
      httpFailures++;
      if (refused) {
        refused = false;
        api.revalidate();
      }
    }
  }

  const doFetch = options.fetch ?? ((...args: Parameters<typeof fetch>) => fetch(...args));
  const api: ApiClient = new ApiClient({
    onUnauthorized: code => installer.denied(code),
    allows: (kind) => running && (admittingBoot && kind === 'read'
      || (!upload && allowsRequest(viewHealth(Date.now()), kind))),
    async fetch(input, init) {
      try {
        const response = await doFetch(input, init);
        noteHttp('response');
        return response;
      } catch (error) {
        noteHttp('network_error');
        throw error;
      }
    },
  });
  const installer = createInstaller(api);
  const firmware = createFirmware({
    api, beginUpload, endUpload,
    expireSession() {
      api.forgetSession();
      installer.expired();
    },
  });
  const buildCheck = createBuildCheck(() => {
    reloadPending = true;
    pauseTransport('waiting');
    stopStateDelivery();
    (options.reload ?? (() => location.reload()))();
  });

  function stopStateDelivery() {
    for (const listener of stateListeners) listener(null);
    stateListeners.clear();
  }

  // Only when the warning becomes active: a state sent just before a save took effect must not set the marks again.
  function noteLost(state: State) {
    const active = !!state.warnings?.includes('mqtt_config_unreadable');
    if (active && !unreadable) lost = { connection: true, measurements: true };
    unreadable = active;
  }

  function setConnection(open: boolean, lastMessageAtMs: number | null) {
    connection = { open, lastMessageAtMs };
    api.revalidate();
  }

  function cancelRetry() {
    clearTimeout(retryTimer);
    retryTimer = undefined;
    retryAtMs = null;
  }

  function canConnect() {
    return running && !suspended && !upload && !reloadPending && !bootPending && !socket;
  }

  function settleUpload() {
    const active = upload;
    if (!active?.httpIdle || detachListeners.size) return;
    active.resolve();
    if (active.ended) {
      upload = null;
      status = suspended ? 'suspended' : 'waiting';
      connect();
    }
  }

  function closeSocket(grantGrace = false) {
    const old = socket;
    socket = null;
    clearTimeout(silenceTimer);
    setConnection(false, connection.lastMessageAtMs);
    if (old && old.readyState < 3) {
      if (grantGrace) transientCloseAt = Date.now();
      old.close();
    } else if (old) {
      detachListeners.get(old)?.();
    }
  }

  function pauseTransport(why: Status, grantGrace = false) {
    cancelRetry();
    status = why;
    closeSocket(grantGrace);
  }

  function sendSubscription() {
    if (socket?.readyState === 1) socket.send(JSON.stringify({ console: cursor === null ? {} : cursor ?? null }));
  }

  function retry() {
    if (!canConnect() || retryTimer !== undefined) return;
    const base = RETRY_MS[Math.min(failedAttempts++, RETRY_MS.length - 1)];
    if (base === 0) {
      connect();
      return;
    }
    const jitter = 0.8 + (options.random ?? Math.random)() * 0.4;
    const delay = Math.min(10_000, Math.round(base * jitter));
    retryAtMs = Date.now() + delay;
    retryTimer = setTimeout(connect, delay);
  }

  function connect() {
    if (!canConnect()) return;
    cancelRetry();
    const attemptAt = Date.now();
    const recentHttp = lastHttpAt !== null && attemptAt - lastHttpAt < RECENT_HTTP_MS;
    const failuresAtAttempt = httpFailures;
    let opened = false;
    let hasInfo = false;

    function fail() {
      const now = Date.now();
      const sinceClose = transientCloseAt === null ? Infinity : now - transientCloseAt;
      if (!opened && sinceClose >= 0 && sinceClose < CLOSE_GRACE_MS) {
        transientCloseAt = null;
        failedAttempts = Math.max(1, failedAttempts);
        closeSocket();
        // Yield for a close event, and keep the retry cancellable by the page lifecycle.
        retryTimer = setTimeout(connect, 0);
        return;
      }
      if (!opened && recentHttp && failuresAtAttempt === httpFailures) refused = true;
      status = 'lost';
      closeSocket();
      retry();
    }

    const scheme = location.protocol === 'https:' ? 'wss:' : 'ws:';
    const Socket = options.WebSocket ?? WebSocket;
    let stream: Stream;
    try {
      stream = new Socket(`${scheme}//${location.host}${EVENTS_PATH}`);
    } catch {
      fail();
      return;
    }
    socket = stream;

    function watchSilence() {
      clearTimeout(silenceTimer);
      silenceTimer = setTimeout(() => {
        if (socket === stream) fail();
      }, SILENCE_MS);
    }

    function onOpen() {
      if (socket !== stream) return;
      opened = true;
      transientCloseAt = null;
      failedAttempts = 0;
      refused = false;
      status = 'waiting';
      setConnection(true, null);
      watchSilence();
      if (cursor !== undefined) sendSubscription();
    }

    function onMessage(event: Event) {
      if (socket !== stream || !opened) return;
      const now = Date.now();
      watchSilence();
      let hasState = connection.lastMessageAtMs !== null;
      let message: StreamMessage | null = null;
      try {
        message = JSON.parse((event as MessageEvent<string>).data);
      } catch {
        // Even a message the view cannot use proves the stream is still receiving data.
      }
      const state = message?.type === 'state' && message.state?.status && message.state.limits ? message.state : null;
      if (state) {
        if (!hasState) reconnectCount++;
        latest = state;
        noteLost(state);
        installer.observe(state.installer?.pin_status);
        latestAtMs = now;
        hasState = true;
        status = 'live';
      }
      setConnection(true, hasState ? now : null);
      if (state) {
        for (const listener of stateListeners) listener(state);
        if (hasInfo && info) firmware.observe(info, state);
      }
      if (message?.type === 'info' && typeof message.info?.build === 'string') {
        info = message.info;
        hasInfo = true;
        if (hasState && latest) firmware.observe(message.info, latest);
        buildCheck.onInfo(message.info);
      } else if (message?.type === 'console' && cursor !== undefined) {
        cursor = { after: message.next, boot: message.boot };
        for (const listener of consoleListeners) listener(message);
      }
    }

    function onError() {
      if (socket === stream) fail();
    }

    function detach() {
      stream.removeEventListener('open', onOpen);
      stream.removeEventListener('message', onMessage);
      stream.removeEventListener('error', onError);
      stream.removeEventListener('close', onClose);
      detachListeners.delete(stream);
    }

    function onClose() {
      detach();
      if (socket === stream) fail();
      settleUpload();
    }

    stream.addEventListener('open', onOpen);
    stream.addEventListener('message', onMessage);
    stream.addEventListener('error', onError);
    stream.addEventListener('close', onClose);
    detachListeners.set(stream, detach);
    watchSilence();
  }

  function suspend() {
    suspended = true;
    bootPending = false;
    clearTimeout(hiddenTimer);
    pauseTransport(upload ? 'upload' : 'suspended', true);
  }

  function armHiddenTimer() {
    clearTimeout(hiddenTimer);
    if (document.visibilityState === 'hidden') hiddenTimer = setTimeout(suspend, HIDDEN_MS);
  }

  // A page shown again or a network back is a fresh start: after the immediate attempt, the
  // ladder restarts at its 1 s rung instead of the rung a long outage reached (8 or 10 s).
  function restartLadder() {
    failedAttempts = Math.min(failedAttempts, 1);
  }

  function onOnline() {
    restartLadder();
    connect();
  }

  function resume() {
    restartLadder();
    if (suspended) {
      suspended = false;
      if (!upload) status = refused ? 'lost' : 'waiting';
      armHiddenTimer();
    }
    connect();
  }

  function onVisibility() {
    if (document.visibilityState === 'visible') {
      clearTimeout(hiddenTimer);
      resume();
    } else if (!suspended) {
      armHiddenTimer();
    }
  }

  const pageListeners = () => [
    [document, 'visibilitychange', onVisibility],
    [document, 'freeze', suspend],
    [document, 'resume', resume],
    [window, 'pagehide', suspend],
    [window, 'pageshow', resume],
    [window, 'online', onOnline],
  ] as const;

  async function start() {
    if (running || disposed) return;
    running = true;
    bootPending = true;
    const navigation = performance.getEntriesByType?.('navigation')[0] as PerformanceNavigationTiming | undefined;
    // A build-triggered reload creates a new store before Nova may have freed the previous page's slot.
    if (navigation?.type === 'reload') transientCloseAt = performance.timeOrigin;
    for (const [target, event, listener] of pageListeners()) target.addEventListener(event, listener);
    armHiddenTimer();

    admittingBoot = true;
    const boot = api.get<State>(STATE_PATH);
    admittingBoot = false;
    let infoRead: Promise<Info> | undefined;
    try {
      const state = await boot;
      if (running && reconnectCount === 0) {
        latest = state;
        noteLost(state);
        installer.observe(state.installer?.pin_status);
        latestAtMs = lastHttpAt;
        api.revalidate();
      }
    } catch {
      // The stream still has its own chance to connect after a failed boot read.
    } finally {
      if (bootPending) {
        bootPending = false;
        connect();
      }
      if (options.loadInfo && running) {
        // Admitted like the boot read: the page may be in a window whose stream never delivers `info`.
        admittingBoot = true;
        infoRead = api.get<Info>(INFO_PATH);
        admittingBoot = false;
      }
    }
    if (infoRead) {
      try {
        const read = await infoRead;
        // The stream's own `info` message wins and is the only one that feeds the update and build checks.
        if (running && !info && typeof read?.hostname === 'string') info = read;
      } catch {
        // The stream may still deliver `info`; the page then keeps the access-point address.
      }
    }
  }

  function beginUpload(): Promise<void> {
    if (!running || reloadPending) return Promise.reject(new Error('Connection is inactive'));
    if (upload) return upload.ready;
    let resolve!: () => void;
    let reject!: (error: Error) => void;
    const ready = new Promise<void>((res, rej) => { resolve = res; reject = rej; });
    const active = { ready, resolve, reject, httpIdle: false, ended: false };
    upload = active;
    pauseTransport('upload', true);
    void api.whenIdle().then(() => {
      if (upload !== active) return;
      active.httpIdle = true;
      settleUpload();
    });
    return ready;
  }

  function endUpload(outcome?: HttpOutcome) {
    if (!upload || upload.ended) return;
    if (outcome) noteHttp(outcome);
    upload.ended = true;
    settleUpload();
  }

  function teardown() {
    if (!running) return;
    running = false;
    disposed = true;
    installer.reset();
    firmware.teardown();
    for (const [target, event, listener] of pageListeners()) target.removeEventListener(event, listener);
    clearTimeout(hiddenTimer);
    upload?.reject(new DOMException('Connection stopped', 'AbortError'));
    upload = null;
    pauseTransport('waiting');
    stopStateDelivery();
    for (const detach of detachListeners.values()) detach();
  }

  return {
    api, installer, firmware, start, teardown, beginUpload, endUpload,
    get latest() { return latest; },
    get lost() { return lost; },
    /** A save of that part was confirmed. */
    confirmSave(part: keyof typeof lost) { lost = { ...lost, [part]: false }; },
    get latestAtMs() { return latestAtMs; },
    /**
     * What to add at `now` to an age that Nova gave at `atMs` (the last state by default). Negative until the first tick
     * after an answer, so that ages move on the ticks only, one second at a time. Without Nova they stay as they were at
     * the last state, the time that the page shows.
     */
    elapsed(now: number, atMs = latestAtMs) {
      if (atMs === null) return 0;
      const until = health.layer === 'browser' ? Math.max(latestAtMs ?? 0, atMs) : now;
      // `now` ticks once a second: it can be older than the arrival.
      return Math.max(0, until - atMs);
    },
    get info() { return info; },
    get connection() { return connection; },
    get health() { return health; },
    get reason() { return reason; },
    get retryAtMs() { return retryAtMs; },
    /** Advances on the first state of every socket, so controls can clear pending indications. */
    get streamGeneration() { return reconnectCount; },
    /** Delivers each stream state synchronously, then null on reload or teardown. */
    onStreamState(listener: StreamStateListener) {
      stateListeners.add(listener);
      return () => { stateListeners.delete(listener); };
    },
    onConsole(listener: (message: ConsoleMessage) => void) {
      consoleListeners.add(listener);
      return () => { consoleListeners.delete(listener); };
    },
    subscribe(from: ConsoleCursor | null) {
      cursor = from === null ? null : { after: from.after, boot: from.boot };
      sendSubscription();
    },
    unsubscribe() {
      cursor = undefined;
      sendSubscription();
    },
  };
}
