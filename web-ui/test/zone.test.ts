import { describe, expect, it } from 'vitest';
import { changeAt, offsets, zoneNames, zoneRule, type Zone } from '../src/lib/zone';

// A browser clock is never round: seconds and milliseconds.
const NOW = Date.UTC(2027, 0, 15, 3, 42, 31, 417);
const MINUTE_START = Date.UTC(2027, 0, 15, 3, 42);
const HOUR = 3_600_000;

/** The charger's way of the rule: summer between the two changes of the year, over New Year when it ends first. */
function ruleOffset({ offset_min, summer }: Zone, utc: number): number {
  if (!summer) return offset_min;
  const year = new Date(utc + offset_min * 60_000).getUTCFullYear();
  const start = changeAt(summer.start, year, offset_min);
  const end = changeAt(summer.end, year, summer.offset_min);
  const on = start < end ? utc >= start && utc < end : utc >= start || utc < end;
  return on ? summer.offset_min : offset_min;
}

describe('zone rule from the browser', () => {
  it('scenario_first_use_in_france', () => {
    expect(zoneRule('Europe/Paris', NOW)).toEqual({ irregular: false, zone: {
      name: 'Europe/Paris', offset_min: 60, summer: {
        offset_min: 120, start: { month: 3, week: 5, weekday: 7, minute: 120 }, end: { month: 10, week: 5, weekday: 7, minute: 180 },
      },
    } });
  });

  it('gives the southern hemisphere, a zone without summer time and an irregular one', () => {
    expect(zoneRule('Australia/Sydney', NOW).zone.summer).toMatchObject({
      offset_min: 660, start: { month: 10, week: 1 }, end: { month: 4, week: 1 },
    });
    expect(zoneRule('Asia/Tokyo', NOW)).toEqual({ irregular: false, zone: { name: 'Asia/Tokyo', offset_min: 540, summer: null } });
    // Chile changes at 24:00, a Saturday that no "Nth Sunday at 00:00" gives every year.
    expect(zoneRule('America/Santiago', NOW)).toMatchObject({ irregular: true, zone: { summer: null } });
  });

  it('calls a zone with no change ahead a fixed one, also when it changed earlier in the year', () => {
    for (const name of ['America/Vancouver', 'America/Edmonton', 'America/Winnipeg', 'America/Inuvik']) {
      expect(zoneRule(name, Date.UTC(2026, 11, 25)), name).toMatchObject({ irregular: false, zone: { summer: null } });
    }
  });

  it('reads an offset to the minute at any instant', () => {
    for (const seconds of [0, 1, 31, 44, 59.999]) {
      expect(offsets('Europe/Paris')(MINUTE_START + seconds * 1000), `${seconds} s`).toBe(60);
      expect(offsets('Asia/Tokyo')(MINUTE_START + seconds * 1000), `${seconds} s`).toBe(540);
    }
  });

  it('gives every zone the same rule at any instant of a minute', () => {
    const different = Intl.supportedValuesOf('timeZone').filter(name => {
      const expected = JSON.stringify(zoneRule(name, MINUTE_START));
      return [1, 999, 31_417, 59_999].some(after => JSON.stringify(zoneRule(name, MINUTE_START + after)) !== expected);
    });
    expect(different).toEqual([]);
  }, 600_000);

  it('counts its three years from now', () => {
    // Santiago keeps one rule in 2026 to 2028 and leaves it for a week in April 2029.
    expect(zoneRule('America/Santiago', Date.UTC(2026, 11, 25)).irregular).toBe(true);
  });

  it('gives the same rule on every day of a year', () => {
    const expected = zoneRule('Europe/Paris', NOW);
    for (let day = 0; day < 366; day++) expect(zoneRule('Europe/Paris', NOW + day * 86_400_000), `day ${day}`).toEqual(expected);
  });

  it('offers a stored zone that the browser does not list', () => {
    expect(zoneNames('Europe/Paris').filter(name => name === 'Europe/Paris')).toHaveLength(1);
    expect(zoneNames('Etc/GMT+3')[0]).toBe('Etc/GMT+3');
  });

  it('equals the browser every hour for three years, or says that the zone is irregular', () => {
    const irregular: string[] = [];
    const wrong: string[] = [];
    for (const name of Intl.supportedValuesOf('timeZone')) {
      const { zone, irregular: odd } = zoneRule(name, NOW);
      if (odd) {
        irregular.push(name);
        continue;
      }
      expect(name.length).toBeLessThanOrEqual(40);
      for (const value of [zone.offset_min, zone.summer?.offset_min ?? 0]) {
        expect(value >= -720 && value <= 840, name).toBe(true);
      }
      const browser = offsets(name);
      const instants: number[] = [];
      for (let at = Date.UTC(2027, 0, 1); at < Date.UTC(2030, 0, 1); at += HOUR) instants.push(at);
      if (zone.summer) {
        for (const year of [2027, 2028, 2029]) {
          for (const [change, before] of [[zone.summer.start, zone.offset_min], [zone.summer.end, zone.summer.offset_min]] as const) {
            const at = changeAt(change, year, before);
            instants.push(at - 60_000, at);
          }
        }
      }
      const off = instants.find(at => browser(at) !== ruleOffset(zone, at));
      if (off !== undefined) wrong.push(`${name} ${new Date(off).toISOString()}`);
    }
    console.log(`irregular zones: ${irregular.length} (${irregular.join(', ')})`);
    expect(wrong).toEqual([]);
    expect(irregular.length).toBeLessThan(20);
  }, 600_000);
});
