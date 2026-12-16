import { ApiError } from './api';
import type { createConnection } from './connection.svelte';

type SystemFields = {
  nominal_voltage_mv: number;
  hostname: string;
  extra_host_names: string[];
  wifi_ssid: string;
  sntp_server: string;
};
type SystemDocument = SystemFields & { wifi_psk_set: boolean };
const path = '/api/v1/installer/system';

export function installerError(error: unknown) {
  return error instanceof ApiError ? error : new ApiError('network_error', 0);
}

/** One mounted editor, shared by system and Wi-Fi settings. Passwords are write-only. */
export function createSystem(connection: ReturnType<typeof createConnection>) {
  let stored = $state.raw<SystemDocument>();
  let draft = $state.raw<Partial<SystemFields>>({});
  let original = $state.raw<Partial<SystemFields>>({});
  let seen = $state<{ stream: number; revision: number | undefined }>();
  let reading = $state(false);
  let saving = $state(false);
  let readError = $state<ApiError>();
  let saveError = $state<ApiError>();
  let saved = $state(false);

  function revision() {
    return { stream: connection.streamGeneration, revision: connection.latest?.installer?.system_rev };
  }

  $effect(() => {
    const current = revision();
    if (!connection.health.installerActions || !connection.installer.unlocked || reading || saving) return;
    if (seen?.stream === current.stream && seen.revision === current.revision) return;
    reading = true;
    void connection.api.installer<SystemDocument>('GET', path, undefined, true, () => { seen = revision(); })
      .then(document => { stored = document; readError = undefined; })
      .catch(error => {
        if (installerError(error).code !== 'not_sent') readError = installerError(error);
      })
      .finally(() => { reading = false; });
  });

  function useStored(field: keyof SystemFields) {
    const { [field]: ignoredDraft, ...restDraft } = draft;
    const { [field]: ignoredOriginal, ...restOriginal } = original;
    draft = restDraft;
    original = restOriginal;
  }

  return {
    get stored() { return stored; },
    get reading() { return reading; },
    get saving() { return saving; },
    get readError() { return readError; },
    get saveError() { return saveError; },
    get saved() { return saved; },
    value<K extends keyof SystemFields>(field: K) { return draft[field] ?? stored?.[field]; },
    edit<K extends keyof SystemFields>(field: K, value: SystemFields[K]) {
      if (!(field in draft)) original = { ...original, [field]: stored?.[field] };
      draft = { ...draft, [field]: value };
      saved = false;
      saveError = undefined;
    },
    changed(field: keyof SystemFields) {
      return field in draft && JSON.stringify(original[field]) !== JSON.stringify(stored?.[field]);
    },
    useStored,
    async save(wifiPsk?: string) {
      if (!stored || reading || saving || !connection.health.installerActions) return;
      const { wifi_psk_set, ...fields } = stored;
      const update = { ...fields, ...draft };
      saving = true;
      saved = false;
      saveError = undefined;
      try {
        await connection.api.installer('PUT', path,
          wifiPsk === undefined ? update : { ...update, wifi_psk: wifiPsk });
        stored = { ...update, wifi_psk_set: wifiPsk === undefined ? wifi_psk_set : !!wifiPsk };
        draft = {};
        original = {};
        saved = true;
      } catch (error) {
        saveError = installerError(error);
        if (['network_error', 'bad_response', 'outcome_unknown'].includes(saveError.code)) seen = undefined;
      } finally {
        saving = false;
      }
    },
  };
}
