// Whether the settings page around a resource may call it: with a session, or because the page is open.
import { getContext, setContext } from 'svelte';
import type { createConnection } from './connection.svelte';

const key = Symbol();

export const provideAccess = (allowed: () => boolean) => setContext(key, allowed);

/** Call it while a component starts. Outside a settings page, a session is needed. */
export function pageAccess(connection: ReturnType<typeof createConnection>): () => boolean {
  return getContext<(() => boolean) | undefined>(key) ?? (() => connection.installer.unlocked);
}
