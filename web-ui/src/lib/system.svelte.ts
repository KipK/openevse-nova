import { untrack } from 'svelte';
import { pageAccess } from './access';
import { ApiError } from './api';
import type { createConnection } from './connection.svelte';
import type { MeasurementsDocument } from './mqtt';
import { toForm, toUpdate, type SheddingForm, type SheddingSettings } from './shedding';
import { toSolarUpdate, type SolarForm, type SolarSettings } from './solar';

type Connection = ReturnType<typeof createConnection>;
/** The documents of the system record: each page writes its own. */
export type SystemPart = 'system' | 'voltage' | 'host-names' | 'led' | 'display-text' | 'wake';
type SystemFields = {
  nominal_voltage_mv: number;
  hostname: string;
  extra_host_names: string[];
  sntp_server: string;
  brightness_pct: number;
  rest_brightness_pct: number;
  rest_delay_s: number;
  /** Who writes on the charger's screen: `controller`, `en`, `fr`, or a value of a newer image. */
  display_text: string;
  /** The screen that Nova writes goes dark with the light at rest. */
  off_at_rest: boolean;
  wake_vehicle: boolean;
  short_charge: boolean;
  /** A plugged-in car waits for Start in mode Normal. */
  manual_start: boolean;
};
/** The Wi-Fi pair is read-only here: the network is set by `wifi-join` only (the PUT refuses it with 400). */
type SystemDocument = SystemFields & { wifi_ssid: string; wifi_psk_set: boolean };
type LimitsDocument = {
  max_current_ma: number | null;
  phases?: 1 | 3;
  phases_defaulted: boolean;
  saved: boolean;
  apply_pending: boolean;
};

export function installerError(error: unknown) {
  return error instanceof ApiError ? error : new ApiError('network_error', 0);
}

export function uncertain(error: ApiError) {
  return ['network_error', 'bad_response', 'outcome_unknown'].includes(error.code);
}

export function installerWriteError(error: ApiError) {
  if (error.code === 'not_sent') return 'auth.not_sent';
  if (error.code === 'busy') return 'system.busy';
  if (error.code === 'image_not_confirmed') return 'installer.image_not_confirmed';
  if (error.code === 'storage_error') return 'system.storage';
  if (error.code === 'texts_too_long') return 'system.texts_too_long';
  return uncertain(error) ? 'system.save_unknown' : 'system.save_failed';
}

/** Keep served values separate from drafts. The revision is sampled when the queued GET is dispatched. */
function createResource<Document extends object, Draft extends object>(
  connection: Connection,
  resource: SystemPart | 'limits' | 'shedding' | 'solar',
  storedFields: (document: Document) => Draft,
  enabled?: () => boolean,
) {
  const path = '/api/v1/installer/' + resource;
  const revisionField = resource === 'limits' || resource === 'shedding' || resource === 'solar'
    ? `${resource}_rev` as const : 'system_rev';
  const allowed = pageAccess(connection);
  let stored = $state.raw<Document>();
  let draft = $state.raw<Partial<Draft>>({});
  let original = $state.raw<Partial<Draft>>({});
  let seen = $state<{ stream: number; revision: number | undefined }>();
  let reading = $state(false);
  let saving = $state(false);
  let readError = $state<ApiError>();
  let saveError = $state<ApiError>();
  let saved = $state(false);

  function revision() {
    return { stream: connection.streamGeneration, revision: connection.latest?.installer?.[revisionField] };
  }

  $effect(() => {
    if (enabled && !connection.installer.unlocked) {
      stored = undefined;
      draft = {};
      original = {};
      seen = undefined;
      readError = undefined;
      saveError = undefined;
      saved = false;
      return;
    }
    if (enabled && !enabled()) return;
    if (!allowed()) {
      // Read again, and forget the refusal, once the page may.
      seen = undefined;
      readError = undefined;
      return;
    }
    const current = revision();
    if (!connection.health.installerActions || reading || saving) return;
    if (seen?.stream === current.stream && seen.revision === current.revision) return;
    reading = true;
    void connection.api.installer<Document>('GET', path, undefined, true, () => { seen = revision(); })
      .then(document => {
        if (!enabled || connection.installer.unlocked) { stored = document; readError = undefined; }
      })
      .catch(error => {
        if (installerError(error).code !== 'not_sent') readError = installerError(error);
      })
      .finally(() => { reading = false; });
  });

  function useStored(field: keyof Draft) {
    const nextDraft = { ...draft };
    const nextOriginal = { ...original };
    delete nextDraft[field];
    delete nextOriginal[field];
    draft = nextDraft;
    original = nextOriginal;
  }

  function fieldValue<K extends keyof Draft>(field: K) {
    return stored ? storedFields(stored)[field] : undefined;
  }

  return {
    path,
    reread() { seen = undefined; },
    get stored() { return stored; },
    get reading() { return reading; },
    get saving() { return saving; },
    get readError() { return readError; },
    get saveError() { return saveError; },
    get saved() { return saved; },
    /** An edit that leaving the page would drop. */
    get dirty() { return (Object.keys(draft) as (keyof Draft)[]).some(field => JSON.stringify(draft[field]) !== JSON.stringify(fieldValue(field))); },
    value<K extends keyof Draft>(field: K) { return field in draft ? draft[field] : fieldValue(field); },
    edit<K extends keyof Draft>(field: K, value: Draft[K]) {
      if (!(field in draft)) original = { ...original, [field]: fieldValue(field) };
      draft = { ...draft, [field]: value };
      saved = false;
      saveError = undefined;
    },
    changed(field: keyof Draft) {
      return field in draft && JSON.stringify(original[field]) !== JSON.stringify(fieldValue(field));
    },
    useStored,
    async write(send: (document: Document, edits: Partial<Draft>) => Promise<Document>, pending?: Document) {
      if (!stored || reading || saving || !connection.health.installerActions) return;
      saving = true;
      saved = false;
      saveError = undefined;
      try {
        stored = await send(stored, draft);
        draft = {};
        original = {};
        saved = true;
      } catch (error) {
        saveError = installerError(error);
        if (saveError.code === 'stored_apply_pending' && pending) {
          stored = pending;
          draft = {};
          original = {};
        }
        if (uncertain(saveError) || saveError.code === 'stored_apply_pending') seen = undefined;
      } finally {
        saving = false;
      }
    },
  };
}

export function createSystem(connection: Connection, enabled?: () => boolean, part: SystemPart = 'system') {
  const system = createResource<SystemDocument, SystemFields>(connection, part, document => document, enabled);
  return Object.assign(system, {
    save() {
      return system.write(async ({ wifi_ssid, wifi_psk_set, ...fields }, edits) => {
        const update = { ...fields, ...edits };
        await connection.api.installer('PUT', system.path, update);
        return { ...update, wifi_ssid, wifi_psk_set };
      });
    },
  });
}

export function createLimits(connection: Connection) {
  const limits = createResource<LimitsDocument, Pick<LimitsDocument, 'max_current_ma' | 'phases'>>(connection, 'limits', document => document);
  return Object.assign(limits, {
    save(max_current_ma: number, phases: 1 | 3) {
      return limits.write(
        () => connection.api.installer<LimitsDocument>('PUT', limits.path, { max_current_ma, phases }),
        { max_current_ma, phases, phases_defaulted: false, saved: true, apply_pending: true },
      );
    },
  });
}

export function createShedding(connection: Connection) {
  const shedding = createResource<SheddingSettings, SheddingForm>(connection, 'shedding', toForm);
  return Object.assign(shedding, {
    save() {
      return shedding.write((document, edits) =>
        connection.api.installer<SheddingSettings>('PUT', shedding.path, toUpdate({ ...toForm(document), ...edits })));
    },
  });
}

export function createSolar(connection: Connection) {
  const solar = createResource<SolarSettings, SolarForm>(connection, 'solar', document => document);
  return Object.assign(solar, {
    save() {
      return solar.write((document, edits) =>
        connection.api.installer<SolarSettings>('PUT', solar.path, toSolarUpdate({ ...document, ...edits })));
    },
  });
}

/** The measurements document, read once by a page that only names what is not set up: a failed read says nothing. */
export function createMeter(connection: Connection, allowed = pageAccess(connection)) {
  let document = $state.raw<MeasurementsDocument>();
  let asked = false;
  $effect(() => {
    if (asked || !connection.health.installerActions || !allowed()) return;
    asked = true;
    untrack(() => connection.api.installer<MeasurementsDocument>('GET', '/api/v1/installer/measurements'))
      .then(answer => { document = answer; })
      .catch(() => {});
  });
  return { get document() { return document; } };
}
