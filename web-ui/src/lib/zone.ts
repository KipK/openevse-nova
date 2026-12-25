/** The time zone rule of mode Scheduled (design D3), worked out from what the browser knows of a zone. */
export type Change = { month: number; week: number; weekday: number; minute: number };
export type Zone = { name: string; offset_min: number; summer: { offset_min: number; start: Change; end: Change } | null };

const MINUTE = 60_000;
const DAY = 1440 * MINUTE;

/** Zones are read to the minute: an instant with seconds would give an offset one minute off. */
const wholeMinute = (utcMs: number) => Math.floor(utcMs / MINUTE) * MINUTE;

export function browserZone(): string {
  return new Intl.DateTimeFormat().resolvedOptions().timeZone;
}

/** The offset from UTC of the zone at `utcMs`, in minutes. Throws for a zone the browser does not know. */
export function offsets(name: string): (utcMs: number) => number {
  const format = new Intl.DateTimeFormat('en-US', {
    timeZone: name, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric',
  });
  return instant => {
    const utcMs = wholeMinute(instant);
    const [month, day, year, hour, minute] = format.format(utcMs).match(/\d+/g)!.map(Number) as number[];
    return Math.round((Date.UTC(year!, month! - 1, day, hour, minute) - utcMs) / MINUTE);
  };
}

/** The UTC instant of a change in `year`; `offset` is the one in force before it. */
export function changeAt({ month, week, weekday, minute }: Change, year: number, offset: number): number {
  const first = 1 + (weekday % 7 - new Date(Date.UTC(year, month - 1, 1)).getUTCDay() + 7) % 7;
  const days = new Date(Date.UTC(year, month, 0)).getUTCDate();
  let day = first + 7 * (week - 1);
  while (day > days) day -= 7;
  return Date.UTC(year, month - 1, day, 0, minute - offset);
}

type Transition = { at: number; before: number; after: number };

function transitions(offset: (utcMs: number) => number, start: number, to: number): Transition[] {
  // The instants found are whole minutes, as those of a rule.
  const from = wholeMinute(start);
  const found: Transition[] = [];
  let before = offset(from);
  for (let next = from + DAY; next <= to; next += DAY) {
    const after = offset(next);
    if (after === before) continue;
    let low = next - DAY;
    let high = next;
    while (high - low > MINUTE) {
      const middle = low + Math.floor((high - low) / 2 / MINUTE) * MINUTE;
      if (offset(middle) === before) low = middle;
      else high = middle;
    }
    found.push({ at: high, before, after });
    before = after;
  }
  return found;
}

/** The rules "Nth or last weekday of a month" that could give this instant: the last one first. */
function candidates({ at, before }: Transition): Change[] {
  const local = new Date(at + before * MINUTE);
  const day = local.getUTCDate();
  const month = local.getUTCMonth() + 1;
  const days = new Date(Date.UTC(local.getUTCFullYear(), month, 0)).getUTCDate();
  const nth = Math.ceil(day / 7);
  const weeks = day + 7 > days ? [5, nth].filter((week, index) => index === 0 || week < 5) : [nth];
  return weeks.map(week => ({
    month, week, weekday: local.getUTCDay() || 7, minute: local.getUTCHours() * 60 + local.getUTCMinutes(),
  }));
}

/** How far ahead a rule is checked. */
const YEARS = 3;

/** The first candidate of the first change that gives the next ones, one a year. */
function fits(changes: Transition[]): Change | undefined {
  const next = changes.slice(0, YEARS);
  if (next.length < YEARS) return;
  const year = new Date(next[0]!.at).getUTCFullYear();
  return candidates(next[0]!).find(rule => next.every((change, index) => changeAt(rule, year + index, change.before) === change.at));
}

/**
 * The rule of a zone, checked against the browser for the next three years. A zone whose changes follow no yearly rule is
 * `irregular`: its present offset, without summer time. One with no change ahead is fixed, whatever it did before.
 */
export function zoneRule(name: string, now: number = Date.now()): { zone: Zone; irregular: boolean } {
  const offset = offsets(name);
  // A year more than is checked: a change that comes a few days later each time still has its three.
  const until = new Date(now);
  until.setUTCFullYear(until.getUTCFullYear() + YEARS + 1);
  const changes = transitions(offset, now, until.getTime());
  const fixed = { name, offset_min: offset(now), summer: null };
  if (!changes.length) return { zone: fixed, irregular: false };
  const all = changes.flatMap(change => [change.before, change.after]);
  const normal = Math.min(...all);
  const summer = Math.max(...all);
  if (all.every(value => value === normal || value === summer)) {
    const start = fits(changes.filter(change => change.after === summer));
    const end = fits(changes.filter(change => change.after === normal));
    if (start && end && start.month !== end.month) {
      return { zone: { name, offset_min: normal, summer: { offset_min: summer, start, end } }, irregular: false };
    }
  }
  return { zone: fixed, irregular: true };
}

/** The zones the page offers: those of the browser, and `name` if it is not one of them. */
export function zoneNames(name: string): string[] {
  const names = Intl.supportedValuesOf('timeZone');
  return names.includes(name) ? names : [name, ...names];
}
