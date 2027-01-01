/** The published versions on the project's site and release pages (change `m6-github-update`, D1 and D2). */
import { published, TIMEOUT_MS } from './help';

export const site = 'https://kipk.github.io/openevse-nova/';
export const notesUrl = (version: string) => 'https://github.com/KipK/openevse-nova/releases/tag/' + version;

/** Whether `latest`, a published version, is newer than the running `build`. A build that was not published is older. */
export function isNewer(latest: string, build: string): boolean {
  // `numeric` compares each of the three numbers as a number: 1.10.0 is newer than 1.9.0.
  return published.test(latest) && (!published.test(build) || latest.localeCompare(build, 'en', { numeric: true }) > 0);
}

/** The latest published version. Without any credential, outside the queue that serves Nova. Rejects on every failure. */
export async function readLatest(): Promise<string> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    const response = await fetch(site + 'latest.json',
      { signal: abort.signal, cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' });
    const version: unknown = response.ok ? (await response.json()).version : undefined;
    if (typeof version !== 'string' || !published.test(version)) throw new Error();
    return version;
  } finally {
    clearTimeout(timer);
  }
}
