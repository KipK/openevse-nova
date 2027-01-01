import { ApiError, type ApiClient, type UpdateState } from './api';

export async function readDescriptor(file: File) {
  const descriptor = await file.slice(32, 288).arrayBuffer();
  if (descriptor.byteLength !== 256 || new DataView(descriptor).getUint32(0, true) !== 0xabcd5432) {
    throw new Error('Invalid app descriptor');
  }
  function printable(offset: number) {
    let text = '';
    for (const byte of new Uint8Array(descriptor, offset, 32)) {
      if (byte === 0) break;
      text += byte >= 32 && byte < 127 ? String.fromCharCode(byte) : '?';
    }
    return text;
  }
  const project = printable(48);
  return { project, version: printable(16), foreign: project !== 'nova-esp32' };
}

type Transport = {
  api: ApiClient;
  beginUpload: () => Promise<void>;
  endUpload: (outcome?: 'response' | 'network_error') => void;
  expireSession: () => void;
};

function delay(ms: number, signal: AbortSignal) {
  return new Promise<void>(resolve => {
    if (signal.aborted) return resolve();
    const timer = setTimeout(finish, ms);
    function finish() {
      signal.removeEventListener('abort', finish);
      clearTimeout(timer);
      resolve();
    }
    signal.addEventListener('abort', finish, { once: true });
  });
}

/** A file to send, or the published version that Nova downloads itself. */
export type UpdateImage = Parameters<ApiClient['updateFirmware']>[0];

/** How long a lost request is waited for before the page says that nothing runs (change `m6-github-update`, D3b). */
const LOST_MS = 10_000;

/**
 * Lives with the connection so changing the page cannot reopen the stream or interrupt the update.
 * The page follows the charger, not the request: whoever started an update, its gate and progress are in the state.
 */
export function createFirmware({ api, beginUpload, endUpload, expireSession }: Transport) {
  // `asking`: our download request is not seen to be accepted yet. `running`: Nova runs an update that this page does not
  // send. `following`: our request was lost, nothing seen yet.
  let phase = $state<'idle' | 'closing' | 'asking' | 'uploading' | 'running' | 'retrying' | 'following' | 'restarting' | 'finished'>('idle');
  let outcome = $state<'incomplete' | 'not_started'>();
  let error = $state<ApiError>();
  let progress = $state(0);
  let blockedUntil = $state(0);
  let foreign = $state(false);
  let accepted: { version: string; previousBuild: string | undefined } | undefined;
  let job: AbortController | undefined;
  /** The build that ran when the gate was seen closed; null when only progress was seen (a foreign image). */
  let former: string | null | undefined;
  /** `seq` of the last state with the gate closed. */
  let seq = 0;
  /** The build that the download of a lost request leads to. */
  let wanted: UpdateImage | undefined;
  let lostUntil = 0;
  /** After an answer that ended our request, until when a gate still closed is the end of that request. */
  let tailUntil = 0;

  /** Whether the state shows an update: its gate, or its progress alone (no gate for a foreign image). */
  function look(state: UpdateState, build: string) {
    const held = state.closed_gates?.includes('firmware_update');
    const update = state.firmware_update;
    if (held) {
      former = build;
      seq = state.seq!;
    } else if (update) former ??= null;
    else return false;
    if (update && update.total_bytes > 0) progress = Math.min(1, update.received_bytes / update.total_bytes);
    return true;
  }

  async function upload(image: UpdateImage, pin: string | null, previousBuild: string | undefined) {
    if (job || phase === 'restarting' || (pin !== null && !api.hasToken) || Date.now() < blockedUntil) return;
    const controller = new AbortController();
    const { signal } = controller;
    job = controller;
    phase = 'closing';
    error = outcome = former = undefined;
    tailUntil = progress = 0;
    wanted = image;
    foreign = typeof image !== 'string' && image.foreign;
    let answer: 'response' | 'network_error' | undefined;
    try {
      // An open page needs no session: nothing is asked first.
      // A browser can lose the 401 of a refused upload (the connection closes under the image), and a reload keeps a
      // session that may have ended: ask first. Any other failure is for the update itself to report.
      if (pin !== null) await api.installer('GET', '/api/v1/installer/limits').catch((reason: ApiError) => { if (reason.unauthorized) throw reason; });
      if (signal.aborted) return;
      await beginUpload();
      if (signal.aborted) return;
      const send = () => {
        phase = typeof image === 'string' ? 'asking' : 'uploading';
        progress = 0;
        return api.updateFirmware(image, pin, signal, state => {
          if (look(state, previousBuild ?? '') && phase === 'asking') phase = 'running';
        });
      };
      let version: string;
      try {
        version = await send();
      } catch (reason) {
        if (!(reason instanceof ApiError && reason.status === 503 && reason.code === 'too_many_clients')) throw reason;
        phase = 'retrying';
        await delay(1000, signal);
        if (signal.aborted) return;
        version = await send();
      }
      pin = '';
      answer = 'response';
      phase = 'restarting';
      expireSession();
      // The 202 may arrive before the old firmware drops the stream. Nova gives the
      // switch up to three seconds to restart. Keep the stream closed during that window.
      await delay(3000, signal);
      if (!signal.aborted) accepted = { version, previousBuild };
    } catch (reason) {
      if (signal.aborted) return;
      const failure = reason instanceof ApiError ? reason : new ApiError('network_error', 0);
      answer = failure.status ? 'response' : 'network_error';
      // No answer, or one that is not Nova's (a proxy that gave up): the update may run, or have run.
      if (failure.code === 'network_error' || failure.code === 'bad_response') {
        phase = former === undefined ? 'following' : 'running';
        lostUntil = Date.now() + LOST_MS;
        return;
      }
      former = undefined;
      phase = 'idle';
      // Nova opens the gate about a second after its answer. Except here: another update does run.
      if (failure.code !== 'update_in_progress') tailUntil = Date.now() + LOST_MS;
      if (failure.status === 429) {
        const seconds = failure.details.retry_after_s;
        blockedUntil = Date.now() + (typeof seconds === 'number' && seconds > 0 ? seconds : 1) * 1000;
      } else error = failure;
    } finally {
      pin = '';
      job = undefined;
      endUpload(answer);
    }
  }

  return {
    upload,
    get phase() { return phase; },
    get active() { return phase !== 'idle' && phase !== 'finished'; },
    get foreign() { return foreign; },
    get error() { return error; },
    /** How an update ended when no answer says it. */
    get outcome() { return outcome; },
    clearError() { error = outcome = undefined; },
    get progress() { return progress; },
    remaining(now: number) { return Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000)); },
    /** `info` and a state of the same stream connection. */
    observe(info: { build: string; firmware_version: string }, state: UpdateState & { warnings: string[] }) {
      const failed = state.warnings.includes('last_update_failed');
      const held = state.closed_gates?.includes('firmware_update');
      if (accepted) {
        const version = info.firmware_version + (info.build ? '+' + info.build : '');
        // Until it restarts, the old firmware keeps its gate closed, and may carry that version or an older failure.
        if (info.build !== accepted.previousBuild
          || !held && (failed || version === accepted.version)) {
          accepted = undefined;
          phase = 'finished';
        }
      }
      if (job || phase === 'restarting') return;
      if (!held) tailUntil = 0;
      else if (Date.now() < tailUntil) return;
      const before = phase;
      if (look(state, info.build)) {
        if (before !== 'running') {
          phase = 'running';
          progress = state.firmware_update ? progress : 0;
          error = outcome = undefined;
        }
      } else if (before === 'running') {
        // The same build after a restart may be that version again; another build reloads the page. Neither is claimed.
        if (info.build === former && (failed || !(state.seq! < seq))) outcome = 'incomplete';
        former = undefined;
        phase = 'idle';
      } else if (before === 'following' && Date.now() >= lostUntil) {
        // The whole update was missed: the version asked for runs.
        if (info.build !== wanted) outcome = 'not_started';
        phase = 'idle';
      }
    },
    teardown() { job?.abort(); },
  };
}
