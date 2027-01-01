/** The published versions on the project's site and release pages (change `m6-github-update`, D1c and D2b). */
import { published, TIMEOUT_MS } from './help';

export const site = 'https://kipk.github.io/openevse-nova/';
const project = 'https://github.com/KipK/openevse-nova/';

export const channels = ['stable', 'beta', 'development'] as const;
export type Channel = (typeof channels)[number];
/** The site's file: a channel with nothing is absent. */
export type Latest = Partial<Record<Channel, string>>;

const commit = /^[0-9a-f]{7}$/;

/** The channel of a version or of a running build: any build that was not published is a development one. */
export const channelOf = (build: string): Channel =>
  !published.test(build) ? 'development' : build.includes('-') ? 'beta' : 'stable';

/** Unless both have a number and `offered` is higher. A commit has no order. */
export function mayBeOlder(offered: string, build: string): boolean {
  // `numeric` compares numbers as numbers, and the `~` puts a beta below the version it prepares (B34).
  return !(published.test(offered) && published.test(build)
    && (offered + '~').localeCompare(build + '~', 'en', { numeric: true }) > 0);
}

/** A development version has no release page: the commits up to it. */
export const notesUrl = (version: string) => project + (published.test(version) ? 'releases/tag/' : 'commits/') + version;

/** The version of each channel. Without any credential, outside the queue that serves Nova. Rejects on every failure. */
export async function readLatest(): Promise<Latest> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    const response = await fetch(site + 'latest.json',
      { signal: abort.signal, cache: 'no-cache', credentials: 'omit', referrerPolicy: 'no-referrer' });
    const latest: unknown = response.ok ? await response.json() : undefined;
    // `Object.values` throws for no answer and for `null`.
    if (!Object.values(latest as object).every(name => typeof name === 'string' && (published.test(name) || commit.test(name)))) {
      throw new Error();
    }
    return latest as Latest;
  } finally {
    clearTimeout(timer);
  }
}
