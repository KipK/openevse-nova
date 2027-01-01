// The languages that Nova keeps: adding and removing one (change m6-language-packs, D6). Beside the queue of the other
// requests, which a download of half a minute would block.
import { ApiError, decode } from './api';
import { loadPack, setLang } from './i18n.svelte';
import type { Lang } from './prefs';

// These end by themselves, above all after a start.
const passing: readonly string[] = ['busy', 'clock_not_set', 'image_not_confirmed'];
const noInternet: readonly unknown[] = ['dns', 'tcp', 'timeout'];

/** The text that says why. */
function why({ code, details }: ApiError): string {
  if (code === 'charge_in_progress') return 'lang.charging';
  if (code === 'languages_full') return 'lang.full';
  if (code === 'too_soon') return 'lang.too_soon';
  if (code === 'busy') return 'command.error.busy';
  if (code === 'clock_not_set' || code === 'download_failed' && noInternet.includes(details.reason)) return 'lang.no_internet';
  return 'lang.failed';
}

async function send(method: 'PUT' | 'DELETE', code: Lang): Promise<void> {
  const response = await fetch(`/api/v1/languages/${code}`, { method, credentials: 'same-origin', signal: AbortSignal.timeout(60_000) });
  if (!response.ok) await decode(response);
}

/** Reads a pack that Nova keeps. Answers why not, as a text key. */
async function readPack(code: Lang): Promise<string | undefined> {
  if (!await loadPack(code)) return 'lang.failed';
}

const failure = (reason: unknown) => why(reason instanceof ApiError ? reason : new ApiError('network_error', 0));

/**
 * Has Nova download a language, then reads it: added means that its texts are here. Answers why not, as a text key.
 * Asks again every 10 s for 60 s while the answer is one that passes.
 */
export async function addLanguage(code: Lang, wanted = () => true): Promise<string | undefined> {
  for (let waited = 0; ; waited += 10) {
    try {
      await send('PUT', code);
      return await readPack(code);
    } catch (reason) {
      if (!(reason instanceof ApiError && passing.includes(reason.code)) || waited >= 60) return failure(reason);
    }
    await new Promise(resolve => setTimeout(resolve, 10_000));
    if (!wanted()) return;
  }
}

// The latest choice of the user, of the offer or of Settings: running without `error`.
let request = $state.raw<{ code: Lang; offer: boolean; error?: string } | null>(null);

export const languageRequest = () => request;
export const downloading = () => !!request && !request.error;

/** The language the user picked: added if Nova does not keep it, and shown once its texts are here. */
export async function chooseLanguage(code: Lang, kept: boolean, offer = false): Promise<void> {
  if (code === 'en') {
    request = null;
    return setLang(code);
  }
  const mine = request = { code, offer };
  const error = kept ? await readPack(code) : await addLanguage(code, () => request === mine);
  // Another choice was made meanwhile.
  if (request !== mine) return;
  request = error ? { code, offer, error } : null;
  if (!error) setLang(code);
}

export function forgetRequest(): void {
  request = null;
}

/** A kept language that could not be read when it was wanted: shown once its texts are here. */
export async function readKept(code: Lang, wanted: () => boolean): Promise<boolean> {
  if (!await loadPack(code) || !wanted()) return false;
  if (request?.code === code) request = null;
  setLang(code);
  return true;
}

/** Answers why not, as a text key. */
export async function removeLanguage(code: Lang): Promise<string | undefined> {
  try {
    await send('DELETE', code);
  } catch (reason) {
    const key = failure(reason);
    // Nothing was downloaded.
    return key === 'lang.failed' ? 'auth.failed' : key;
  }
  request = null;
}
