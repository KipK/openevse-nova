// The settings of the controller (`installer/controller`, `/calibration`, `/display`): three documents of the same shape.
// Each setting is written alone and shown as read back.
import { untrack } from 'svelte';
import { pageAccess } from './access';
import type { ApiError } from './api';
import type { createConnection } from './connection.svelte';
import { installerError, uncertain } from './system.svelte';

export type Setting = { value: unknown; changeable: boolean };

/** The controller is to be restarted: its GFCI self-test was turned off. Kept while the pages come and go. */
export const selfTest = $state({ restart: false });
// Null for a moment after a sync: read after the other settings.
const late = ['current_calibration', 'fault_counters'];

export function createController(connection: ReturnType<typeof createConnection>, part: '' | '/calibration' | '/display') {
  const path = '/api/v1/installer/controller' + part;
  const allowed = pageAccess(connection);
  let stored = $state.raw<Record<string, Setting>>();
  let readFailed = $state(false);
  let saving = $state<string>();
  let failed = $state.raw<{ name: string; value: unknown; error: ApiError }>();
  let seen = '';
  // Reads left while a late value is null.
  let retries = $state(0);
  const awaited = () => late.some(name => stored?.[name] && stored[name].value === null);

  function keep(document: Record<string, Setting>) {
    stored = document;
    if (document.gfi_self_test?.value === true) selfTest.restart = false;
  }

  async function read() {
    try {
      keep(await connection.api.installer<Record<string, Setting>>('GET', path, undefined, true));
      readFailed = false;
    } catch (error) {
      if (installerError(error).code !== 'not_sent') readFailed = true;
      else seen = '';
    }
  }

  $effect(() => {
    if (!allowed()) {
      seen = '';
      return;
    }
    // Read again after a lost stream or controller link: the values are null until the controller was read.
    const current = `${connection.streamGeneration} ${connection.latest?.link}`;
    if (!connection.health.installerActions || current === seen) return;
    seen = current;
    retries = 4;
    untrack(() => void read());
  });

  $effect(() => {
    if (!retries || !awaited() || !allowed() || !connection.health.installerActions) return;
    const timer = setTimeout(() => void read().then(() => retries--), 3000);
    return () => clearTimeout(timer);
  });

  return {
    get stored() { return stored; },
    get readFailed() { return readFailed; },
    /** The most the controller takes, 80 A while unknown. At level 1 it does not give its hardware maximum, and takes 24 A. */
    get highest() {
      return stored?.service_level?.value === 1 ? 24000 : Number(stored?.hardware_max_current_ma?.value ?? 80000);
    },
    get saving() { return saving; },
    get failed() { return failed; },
    /** A value that is null may still come. */
    get waiting() { return retries > 0 && awaited(); },
    read,
    async write(name: string, value: unknown, confirm: boolean) {
      if (saving || !connection.health.installerActions) return false;
      saving = name;
      failed = undefined;
      // Set as the write leaves: a lost reply may hide that it was done.
      const restartBefore = selfTest.restart;
      if (name === 'gfi_self_test' && value === false) selfTest.restart = true;
      try {
        keep(await connection.api.installer<Record<string, Setting>>('PUT', path,
          { [name]: value, ...(confirm && { confirm: name }) }));
        return true;
      } catch (error) {
        const reason = installerError(error);
        failed = { name, value, error: reason };
        if (!uncertain(reason)) selfTest.restart = restartBefore;
        if (reason.code !== 'not_sent' && !reason.unauthorized) await read();
        return false;
      } finally {
        saving = undefined;
      }
    },
  };
}
