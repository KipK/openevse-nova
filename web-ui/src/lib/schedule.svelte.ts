/** Mode Scheduled of the Nova v1 API: the schedule resource, the `schedule` object of the state and what to say of it. */
import { ApiError } from './api';
import type { createConnection, State } from './connection.svelte';
import { getLang, t } from './i18n.svelte';
import { sunDecides } from './solar';
import type { Zone } from './zone';

export type Slot = { days: number; start_minute: number; end_minute: number };
export type ScheduleDocument = {
  enabled: boolean;
  slots: Slot[];
  sun_outside: boolean;
  goal_wh: number | null;
  /** Minutes, 0 is off. Null only while its field is empty: such a document is not sent. */
  random_start_min: number | null;
  time_zone: Zone | null;
};
export type ScheduleState = {
  enabled: boolean;
  rev: number;
  in_slot: boolean | null;
  goal_reached: boolean;
  now_minute: number | null;
  next_minute: number | null;
};

export const emptySchedule: ScheduleDocument = { enabled: false, slots: [], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: null };

const PATH = '/api/v1/schedule';

/** "06:05" from minutes counted from any midnight. */
export function clockText(minute: number): string {
  return [Math.floor(minute / 60) % 24, minute % 60].map(part => String(part).padStart(2, '0')).join(':');
}

/** The name of a day, 1 being Monday. */
export function dayName(day: number, weekday: 'long' | 'short' = 'long'): string {
  return new Intl.DateTimeFormat(getLang(), { weekday, timeZone: 'UTC' }).format(Date.UTC(2024, 0, day));
}

/** The day of a minute counted from a Monday. */
export function dayOf(minute: number): number {
  return Math.floor(minute / 1440) % 7 + 1;
}

/** Whether `next` is more than a day away: its time alone would name the wrong day. */
const later = (next: number, now: number | null) => now !== null && next - now > 1440;

/** The values of "22:00" or "Monday at 22:00" in a sentence. */
const onDay = (next: number) => ({ day: dayName(dayOf(next)), time: clockText(next) });

export type ScheduleBanner = { key: string; when?: string; warning?: boolean };

/** The Charge banner in mode Scheduled, or null when something else decides. */
export function scheduleBanner(state: State): ScheduleBanner | null {
  const { schedule, closed_gates: gates, status } = state;
  if (state.mode !== 'scheduled' || !schedule) return null;
  if (!schedule.enabled) return { key: 'schedule.banner.off', warning: true };
  if (status.paused_by === 'user_pause' || status.paused_by === 'external') return { key: `charge.paused.${status.paused_by}` };
  if (state.boost) return null;
  const { in_slot, goal_reached, now_minute: now, next_minute: next } = schedule;
  const at = now === null || next === null ? undefined
    : t(later(next, now) ? 'schedule.on_day' : 'schedule.at', onDay(next));
  if (sunDecides(state)) {
    if (state.solar?.state !== 'waiting' || state.limits.binding !== 'solar' || gates.some(gate => gate !== 'below_minimum')) return null;
    if (goal_reached) return { key: 'schedule.banner.goal_sun' };
    return at ? { key: 'schedule.banner.sun_or_slot', when: at } : null;
  }
  if (gates.length) {
    if (gates.some(gate => gate !== 'schedule')) return null;
    if (in_slot === null) return { key: 'schedule.banner.unknown' };
    if (goal_reached) return { key: 'schedule.banner.goal' };
    return at ? { key: 'schedule.banner.waiting', when: at } : null;
  }
  if (!in_slot || goal_reached || state.limits.binding !== 'user') return null;
  // A slot runs also with no car or a full one: only a car that charges is said to.
  const charging = status.kind === 'charging';
  if (next === null) return charging ? { key: 'schedule.banner.always' } : null;
  return {
    key: charging ? 'schedule.banner.slot' : 'schedule.banner.running',
    when: later(next, now) ? t('schedule.day_at', onDay(next)) : clockText(next),
  };
}

/** The stored schedule, read once it is `wanted` and again when its revision moves. */
export function createSchedule(connection: ReturnType<typeof createConnection>, wanted: () => boolean = () => true) {
  let stored = $state.raw<ScheduleDocument>();
  let seen = $state<string>();
  let reading = $state(false);
  let saving = $state(false);
  let readError = $state<ApiError>();
  let saveError = $state<ApiError>();
  let saved = $state(false);
  const failure = (error: unknown) => error instanceof ApiError ? error : new ApiError('network_error', 0);
  const revision = () => `${connection.streamGeneration} ${connection.latest?.schedule?.rev}`;

  $effect(() => {
    if (!wanted() || reading || saving || !connection.health.installerActions || seen === revision()) return;
    seen = revision();
    reading = true;
    void connection.api.get<ScheduleDocument>(PATH, true)
      .then(document => { stored = document; readError = undefined; })
      .catch(error => { if (failure(error).code !== 'not_sent') readError = failure(error); })
      .finally(() => { reading = false; });
  });

  return {
    reread() { seen = undefined; },
    /** An edit makes the last answer old news. */
    edited() { saved = false; saveError = undefined; },
    get stored() { return stored; },
    get reading() { return reading; },
    get saving() { return saving; },
    get readError() { return readError; },
    get saveError() { return saveError; },
    get saved() { return saved; },
    async save(document: ScheduleDocument): Promise<boolean> {
      if (saving || !connection.health.installerActions) return false;
      saving = true;
      saved = false;
      saveError = undefined;
      try {
        stored = await connection.api.request<ScheduleDocument>({ method: 'PUT', path: PATH, kind: 'installer', body: document, bearer: true });
        saved = true;
      } catch (error) {
        saveError = failure(error);
        seen = undefined;
      } finally {
        saving = false;
      }
      return saved;
    },
  };
}
