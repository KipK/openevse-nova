import { untrack } from 'svelte';
import { pageAccess } from './access';
import type { ApiError } from './api';
import type { createConnection } from './connection.svelte';
import { installerError, uncertain } from './system.svelte';

const REFRESH_MS = 5000;

/**
 * An installer form over a resource that also carries a live status: read when the section opens, then refreshed while
 * the page stays visible. A refresh never overwrites an edit.
 */
export function createEditor<Document, Form>(
  connection: ReturnType<typeof createConnection>,
  path: string,
  toForm: (document: Document) => Form,
  toUpdate: (form: Form) => unknown,
  confirmed: () => void,
  /** Whether the document waits for something that a slower refresh would show late. */
  waiting?: (document: Document) => boolean,
) {
  // `saving`, `saved`, `readError` and `saveError` are read by the page as they are.
  const view = $state({
    doc: undefined as Document | undefined, docAtMs: null as number | null, form: undefined as Form | undefined,
    saving: false, saved: false, readError: false, saveError: undefined as ApiError | undefined,
  });
  const allowed = pageAccess(connection);
  let filled = $state('');
  let visible = $state(document.visibilityState === 'visible');
  let reading = false;
  // Bumped when a save starts: a read begun before it must not overwrite the saved document.
  let epoch = 0;
  const loaded = $derived(!!view.doc);
  const every = $derived(view.doc && waiting?.(view.doc) ? 1000 : REFRESH_MS);
  // A primitive, so a new snapshot does not restart the refresh timer.
  const online = $derived(connection.health.installerActions);
  const dirty = $derived(!!view.form && JSON.stringify(view.form) !== filled);

  function fill(document: Document, force: boolean) {
    const next = JSON.stringify(toForm(document));
    if (!force && (dirty || next === filled)) return;
    view.form = toForm(document);
    filled = next;
  }

  async function read(force = false) {
    if (reading || view.saving) return;
    reading = true;
    const mine = epoch;
    try {
      const document = await connection.api.installer<Document>('GET', path);
      if (mine !== epoch) return;
      view.doc = document;
      view.docAtMs = Date.now();
      fill(document, force);
      view.readError = false;
    } catch (error) {
      if (mine === epoch && installerError(error).code !== 'not_sent') view.readError = true;
    } finally {
      if (mine === epoch) reading = false;
    }
  }

  $effect(() => {
    // Forget the refusal of a page that closed: the next login reads again.
    if (!allowed()) view.readError = false;
    else if (!loaded && !view.readError && online) untrack(() => { void read(); });
  });
  $effect(() => {
    if (!loaded || !visible || !online || !allowed()) return;
    const timer = setInterval(() => void read(), every);
    return () => clearInterval(timer);
  });
  $effect(() => {
    const changed = () => {
      visible = document.visibilityState === 'visible';
      if (visible && loaded && allowed()) void read();
    };
    document.addEventListener('visibilitychange', changed);
    return () => document.removeEventListener('visibilitychange', changed);
  });

  /** One write whose answer is the document. */
  async function send(method: 'POST' | 'PUT', to: string, body: unknown): Promise<boolean> {
    if (!online || view.saving) return false;
    epoch++;
    reading = false;
    view.saving = true;
    view.saved = false;
    view.saveError = undefined;
    try {
      view.doc = await connection.api.installer<Document>(method, to, body);
      view.docAtMs = Date.now();
      fill(view.doc as Document, true);
      return true;
    } catch (error) {
      view.saveError = installerError(error);
    } finally {
      view.saving = false;
    }
    // `not_found`: what was to be changed is gone already.
    if (view.saveError && (uncertain(view.saveError) || view.saveError.code === 'not_found')) await read(true);
    return false;
  }

  return {
    view,
    get dirty() { return dirty; },
    get online() { return online; },
    get disabled() { return !online || view.saving || !view.form; },
    async submit() {
      if (!view.form) return;
      if (await send('PUT', path, toUpdate(view.form as Form))) {
        view.saved = true;
        confirmed();
      }
    },
    send,
  };
}
