// Writes instants.txt beside this file: local times as `Intl` of Node works them out, for the
// zone rules below (spec wall-clock, INV11; change m2-schedule-boost 1.1).
//   node crates/evse-core/tests/schedule_fixtures/generate.mjs
import { writeFileSync } from 'node:fs';

// name, offset_min, then for summer time: offset_min, start and end as
// month, week (5 = last), weekday (1 = Monday), minute of the local time before the change.
const zones = [
  ['Europe/Paris', 60, [120, [3, 5, 7, 120], [10, 5, 7, 180]]],
  ['Europe/London', 0, [60, [3, 5, 7, 60], [10, 5, 7, 120]]],
  ['America/New_York', -300, [-240, [3, 2, 7, 120], [11, 1, 7, 120]]],
  ['America/St_Johns', -210, [-150, [3, 2, 7, 120], [11, 1, 7, 120]]],
  ['America/Havana', -300, [-240, [3, 2, 7, 0], [11, 1, 7, 60]]],
  ['Australia/Sydney', 600, [660, [10, 1, 7, 120], [4, 1, 7, 180]]],
  ['Australia/Adelaide', 570, [630, [10, 1, 7, 120], [4, 1, 7, 180]]],
  ['Australia/Lord_Howe', 630, [660, [10, 1, 7, 120], [4, 1, 7, 120]]],
  ['Pacific/Auckland', 720, [780, [9, 5, 7, 120], [4, 1, 7, 180]]],
  ['Pacific/Chatham', 765, [825, [9, 5, 7, 165], [4, 1, 7, 225]]],
  ['Asia/Kolkata', 330, null],
  ['Asia/Kathmandu', 345, null],
  ['Asia/Tokyo', 540, null],
  ['Pacific/Kiritimati', 840, null],
  ['Etc/GMT+12', -720, null],
];

const FROM = Date.UTC(2026, 0, 1) / 1000;
const TO = Date.UTC(2029, 0, 1) / 1000;
const PER_ZONE = 134;
const WEEKDAYS = ['Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat', 'Sun'];

// Fixed seed: the same file at every run.
let seed = 1;
const random = (n) => {
  seed = (seed * 48271) % 2147483647;
  return seed % n;
};

const lines = [
  '# Written by generate.mjs; do not edit.',
  '# zone <name> <offset_min> [<summer_offset_min> <start: month week weekday minute> <end: same>]',
  '# <unix_s> <local_s> <weekday 1=Monday>',
];
let count = 0;
for (const [name, offset, summer] of zones) {
  const format = new Intl.DateTimeFormat('en-US', {
    timeZone: name, hourCycle: 'h23', weekday: 'short',
    year: 'numeric', month: 'numeric', day: 'numeric',
    hour: 'numeric', minute: 'numeric', second: 'numeric',
  });
  const local = (unix) => {
    const p = Object.fromEntries(format.formatToParts(unix * 1000).map((x) => [x.type, x.value]));
    const s = Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second) / 1000;
    return [s, WEEKDAYS.indexOf(p.weekday) + 1];
  };
  lines.push(['zone', name, offset, ...(summer ? summer.flat() : [])].join(' '));

  const instants = new Set();
  // Both sides of each change of the offset, found hour by hour and then by halving.
  for (let t = FROM; t < TO; t += 3600) {
    const before = local(t)[0] - t;
    if (local(t + 3600)[0] - (t + 3600) === before) continue;
    let [low, high] = [t, t + 3600];
    while (high - low > 1) {
      const mid = Math.floor((low + high) / 2);
      if (local(mid)[0] - mid === before) low = mid;
      else high = mid;
    }
    for (const d of [-3600, -60, -1, 0, 1, 59, 3600]) instants.add(high + d);
  }
  while (instants.size < PER_ZONE) instants.add(FROM + random(TO - FROM));
  for (const unix of [...instants].sort((a, b) => a - b)) {
    lines.push([unix, ...local(unix)].join(' '));
    count += 1;
  }
}
writeFileSync(new URL('instants.txt', import.meta.url), lines.join('\n') + '\n');
console.log(`${count} instants, ${zones.length} zones, ICU ${process.versions.icu}, tz ${process.versions.tz}`);
