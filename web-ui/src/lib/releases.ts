/** The published versions on the project's site and release pages (change `m6-github-update`, D1 and D2). */
import { published, TIMEOUT_MS } from './help';

export const site = 'https://kipk.github.io/openevse-nova/';
export const notesUrl = (version: string) => 'https://github.com/KipK/openevse-nova/releases/tag/' + version;

/** Whether `latest`, a published version, is newer than the running `build`. A build that was not published is older. */
export function isNewer(latest: string, build: string): boolean {
  const theirs = published.exec(latest);
  const ours = published.exec(build);
  if (!theirs || !ours) return !!theirs;
  for (let part = 1; part <= 3; part++) {
    const difference = Number(theirs[part]) - Number(ours[part]);
    if (difference) return difference > 0;
  }
  return false;
}

/** The latest published version. Without any credential, outside the queue that serves Nova. Rejects on every failure. */
export async function readLatest(): Promise<string> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    const response = await fetch(site + 'latest.json',
      { signal: abort.signal, cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' });
    const version: unknown = response.ok ? (await response.json()).version : undefined;
    if (typeof version !== 'string' || !published.test(version)) throw new Error('no version');
    return version;
  } finally {
    clearTimeout(timer);
  }
}
