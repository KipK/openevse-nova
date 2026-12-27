import { ApiError, type ApiClient } from './api';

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

/** Lives with the connection so changing the page cannot reopen the stream or interrupt the upload. */
export function createFirmware({ api, beginUpload, endUpload, expireSession }: Transport) {
  let phase = $state<'idle' | 'closing' | 'uploading' | 'retrying' | 'restarting' | 'finished'>('idle');
  let error = $state<ApiError>();
  let progress = $state(0);
  let blockedUntil = $state(0);
  let foreign = $state(false);
  let accepted: { version: string; previousBuild: string | undefined } | undefined;
  let job: AbortController | undefined;

  async function upload(file: File, pin: string | null, isForeign: boolean, previousBuild: string | undefined) {
    if (job || phase === 'restarting' || (pin !== null && !api.hasToken) || Date.now() < blockedUntil) return;
    const controller = new AbortController();
    const { signal } = controller;
    job = controller;
    phase = 'closing';
    error = undefined;
    progress = 0;
    foreign = isForeign;
    let outcome: 'response' | 'network_error' | undefined;
    try {
      // An open page needs no session: nothing is asked first.
      // A browser can lose the 401 of a refused upload (the connection closes under the image), and a reload keeps a
      // session that may have ended: ask first. Any other failure is for the upload itself to report.
      if (pin !== null) await api.installer('GET', '/api/v1/installer/limits').catch((reason: ApiError) => { if (reason.unauthorized) throw reason; });
      if (signal.aborted) return;
      await beginUpload();
      if (signal.aborted) return;
      const send = () => {
        phase = 'uploading';
        progress = 0;
        return api.uploadFirmware(file, pin, isForeign, signal, value => { progress = value; });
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
      outcome = 'response';
      phase = 'restarting';
      expireSession();
      // The 202 may arrive before the old firmware drops the stream. Nova gives the
      // switch up to three seconds to restart. Keep the stream closed during that window.
      await delay(3000, signal);
      if (!signal.aborted) accepted = { version, previousBuild };
    } catch (reason) {
      if (signal.aborted) return;
      error = reason instanceof ApiError ? reason : new ApiError('network_error', 0);
      outcome = error.status ? 'response' : 'network_error';
      if (error.status === 429) {
        const seconds = error.details.retry_after_s;
        error = undefined;
        blockedUntil = Date.now() + (typeof seconds === 'number' && seconds > 0 ? seconds : 1) * 1000;
      }
      phase = 'idle';
    } finally {
      pin = '';
      job = undefined;
      endUpload(outcome);
    }
  }

  return {
    upload,
    get phase() { return phase; },
    get active() { return phase !== 'idle' && phase !== 'finished'; },
    get foreign() { return foreign; },
    get error() { return error; },
    clearError() { error = undefined; },
    get progress() { return progress; },
    remaining(now: number) { return Math.max(0, Math.ceil((blockedUntil - Math.max(now, Date.now())) / 1000)); },
    observe(info: { build: string; firmware_version: string }, rolledBack: boolean) {
      if (!accepted) return;
      const version = info.firmware_version + (info.build ? '+' + info.build : '');
      if (rolledBack || info.build !== accepted.previousBuild || version === accepted.version) {
        accepted = undefined;
        phase = 'finished';
      }
    },
    teardown() { job?.abort(); },
  };
}
