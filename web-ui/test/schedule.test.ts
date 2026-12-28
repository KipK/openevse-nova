import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { scheduleBanner, type ScheduleDocument } from '../src/lib/schedule.svelte';
import { sunDecides } from '../src/lib/solar';
import { infoFixture, apiError, installFakeApi, json, outcomeUnknown, stateFixture, type FakeApi, type Json } from './fake';

const STATE = '/api/v1/state';
const SCHEDULE = '/api/v1/schedule';
const command = (kind: string) => `/api/v1/commands/${kind}`;
const accepted = () => json(200, { settings_rev: 9 });
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

const paris = {
  name: 'Europe/Paris', offset_min: 60, summer: {
    offset_min: 120, start: { month: 3, week: 5, weekday: 7, minute: 120 }, end: { month: 10, week: 5, weekday: 7, minute: 180 },
  },
};
const night = { days: 127, start_minute: 1320, end_minute: 360 };
const empty: ScheduleDocument = { enabled: false, slots: [], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: null };
const on: ScheduleDocument = { enabled: true, slots: [night], sun_outside: false, goal_wh: 15000, random_start_min: 0, time_zone: paris };

beforeEach(() => {
  // Before the fake timers: they put their own Intl in place, which reads this one.
  vi.spyOn(Intl.DateTimeFormat.prototype, 'resolvedOptions').mockReturnValue({ timeZone: 'Europe/Paris' } as Intl.ResolvedDateTimeFormatOptions);
  vi.useFakeTimers();
  // Not a round instant: a browser clock never is.
  vi.setSystemTime(Date.UTC(2027, 0, 15, 3, 42, 31, 417));
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
  Object.assign(HTMLDialogElement.prototype, {
    showModal(this: HTMLDialogElement) { this.setAttribute('open', ''); },
    close(this: HTMLDialogElement) { this.removeAttribute('open'); this.dispatchEvent(new Event('close')); },
  });
  history.replaceState(null, '', '#');
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  vi.restoreAllMocks();
  vi.useRealTimers();
});

async function start(state: Json, hash = '') {
  history.replaceState(null, '', hash || '#');
  fake.http.on('GET', STATE, json(200, state));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendInfo(infoFixture());
  await send(state);
}

async function send(state: Json) {
  fake.ws.last.sendState(state);
  await tick();
  await advance(0);
}

/** A state of the contract, changed. */
function state(name: string, change: (snapshot: ReturnType<typeof stateFixture>) => void = () => {}) {
  const snapshot = stateFixture(name);
  change(snapshot);
  return snapshot;
}

async function page(stored: ScheduleDocument, snapshot = state('charging')) {
  fake.http.on('GET', SCHEDULE, json(200, stored));
  await start(snapshot, '#schedule');
}

async function click(name: string) {
  await fireEvent.click(screen.getByRole('button', { name }));
  await advance(0);
}

const enabled = () => screen.getByRole<HTMLInputElement>('checkbox', { name: 'Schedule charging' });
const sent = () => fake.http.sent('PUT', SCHEDULE).map(request => JSON.parse(request.body!) as ScheduleDocument);
const answer = () => fake.http.on('PUT', SCHEDULE, json(200, on));
const banner = () => document.querySelector('.banner')?.textContent ?? '';
const main = () => document.querySelector('.main-action')?.textContent?.trim();
const shown = () => [...document.querySelectorAll('main .stepper strong')].map(value => value.textContent);

describe('the Schedule page', () => {
  it('scenario_first_visit', async () => {
    await page(empty);
    expect(enabled().checked).toBe(false);
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Clear the schedule' })).toBeNull();
    expect(screen.queryByRole('combobox', { name: 'Time zone' })).toBeNull();
    expect(screen.queryByText('Slot 1')).toBeNull();
  });

  it('scenario_turned_on, scenario_first_use_in_france, scenario_overnight_slot', async () => {
    await page(empty);
    await fireEvent.click(enabled());
    expect(screen.getByText('Ends the next day.')).toBeTruthy();
    expect(screen.getByRole<HTMLSelectElement>('combobox', { name: 'Time zone' }).value).toBe('Europe/Paris');
    answer();
    await click('Save');
    expect(sent()).toEqual([{ enabled: true, slots: [night], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: paris }]);
    expect(screen.getByText('Saved and applied.')).toBeTruthy();
    await send(state('charging', snapshot => { snapshot.schedule = { ...stateFixture('scheduleInSlot').schedule, rev: 2 }; }));
    history.replaceState(null, '', '#charge');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await advance(0);
    expect(screen.getByRole('button', { name: 'Scheduled' })).toBeTruthy();
  });

  it('edits days and times, and names the next day', async () => {
    await page(on);
    await fireEvent.change(screen.getByLabelText('Start'), { target: { value: '12:30' } });
    await fireEvent.change(screen.getByLabelText('End'), { target: { value: '14:00' } });
    expect(screen.queryByText('Ends the next day.')).toBeNull();
    await click('Sunday');
    await click('Add a slot');
    answer();
    await click('Save');
    expect(sent()[0]!.slots).toEqual([{ days: 63, start_minute: 750, end_minute: 840 }, night]);
  });

  it('scenario_slot_without_a_day', async () => {
    await page({ ...on, slots: [{ ...night, days: 1 }] });
    await click('Monday');
    expect(screen.getByText('Choose a day.')).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);
  });

  it('offers six slots at most', async () => {
    await page({ ...on, slots: Array(6).fill(night) });
    expect(screen.queryByRole('button', { name: 'Add a slot' })).toBeNull();
    await click('Remove slot 2');
    expect(screen.getByRole('button', { name: 'Add a slot' })).toBeTruthy();
  });

  it('sets the goal with the control of the limit dialog', async () => {
    await page(on);
    expect(shown()).toEqual(['15 kWh']);
    await click('Increase: Energy');
    answer();
    await click('Save');
    expect(sent()[0]!.goal_wh).toBe(16000);
  });

  it('offers the sun option only while solar charging is on', async () => {
    await page(on);
    expect(screen.queryByRole('checkbox', { name: 'Charge with the sun outside the slots' })).toBeNull();
    await send(state('charging', snapshot => { snapshot.solar = { ...stateFixture('solarWaiting').solar }; snapshot.seq += 1; }));
    await fireEvent.click(screen.getByRole('checkbox', { name: 'Charge with the sun outside the slots' }));
    answer();
    await click('Save');
    expect(sent()[0]!.sun_outside).toBe(true);
  });

  it('scenario_check_by_eye', async () => {
    await page(on, state('scheduleWaiting'));
    expect(screen.getByText('Charger time: Tuesday 19:00')).toBeTruthy();
  });

  it('scenario_time_unknown', async () => {
    await page(on, state('scheduleTimeUnknown'));
    const text = screen.getByText(/does not know the time yet/).textContent!;
    expect(text).toContain('time server set on the Network page');
    expect(text).toContain('without one, the slots do not start');
    expect(text).not.toContain('Internet');
  });

  it('scenario_zone_with_irregular_changes', async () => {
    await page(on);
    await fireEvent.change(screen.getByRole('combobox', { name: 'Time zone' }), { target: { value: 'America/Santiago' } });
    expect(screen.getByText(/save again after each change/)).toBeTruthy();
    answer();
    await click('Save');
    expect(sent()[0]!.time_zone).toEqual({ name: 'America/Santiago', offset_min: -180, summer: null });
  });

  it.each(['turns the switch off', 'presses Clear'])('scenario_turned_off_in_mode_scheduled: %s', async way => {
    await page(on, state('scheduleWaiting'));
    if (way === 'presses Clear') await click('Clear the schedule');
    else await fireEvent.click(enabled());
    expect(enabled().checked).toBe(true);
    expect(screen.getByText(/or choose another mode first/)).toBeTruthy();
    expect(sent()).toEqual([]);
  });

  it('says what to do with a schedule that is off in mode Scheduled, and why a save is refused', async () => {
    await page({ ...on, enabled: false }, state('scheduleOffInModeScheduled'));
    expect(screen.getByText(/turn it on, or choose another mode first/)).toBeTruthy();
    // Unticked again, the box is not forced: the schedule was not on.
    await fireEvent.click(enabled());
    await fireEvent.click(enabled());
    expect(enabled().checked).toBe(false);
  });

  it('says in plain words why the charger refuses to turn the schedule off', async () => {
    await page(on, state('modeOff'));
    await fireEvent.click(enabled());
    // Another client chose mode Scheduled meanwhile.
    fake.http.on('PUT', SCHEDULE, apiError(409, 'schedule_mode_active'));
    await click('Save');
    expect(screen.getByText(/turn it on, or choose another mode first/)).toBeTruthy();
    expect(document.querySelector('[data-error]')).toBeNull();
  });

  it('scenario_cleared_while_off, scenario_clearing_asks_first', async () => {
    const stored = { ...on, enabled: false, slots: [night, night] };
    await page(stored, state('modeOff'));
    await click('Clear the schedule');
    expect(screen.getByText(/slots, the goal, the sun option and the time zone/)).toBeTruthy();
    await click('Cancel');
    expect(sent()).toEqual([]);
    fake.http.on('PUT', SCHEDULE, json(200, empty));
    await click('Clear the schedule');
    await click('Erase');
    expect(sent()).toEqual([empty]);
    expect(screen.queryByRole('button', { name: 'Clear the schedule' })).toBeNull();
  });

  it('scenario_window_out_of_range', async () => {
    await page(on);
    const field = screen.getByLabelText('Random start (min)');
    for (const typed of ['61', '-1', '1.5', '']) {
      await fireEvent.input(field, { target: { value: typed } });
      expect(screen.getByText('Choose between 0 and 60.')).toBeTruthy();
      expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Save' }).disabled).toBe(true);
    }
    expect(sent()).toEqual([]);
    await fireEvent.input(field, { target: { value: '60' } });
    expect(screen.queryByText('Choose between 0 and 60.')).toBeNull();
    answer();
    await click('Save');
    expect(sent()[0]!.random_start_min).toBe(60);
  });

  it('scenario_schedule_cleared', async () => {
    await page({ ...on, random_start_min: 30 });
    expect(screen.getByLabelText<HTMLInputElement>('Random start (min)').value).toBe('30');
    fake.http.on('PUT', SCHEDULE, json(200, empty));
    await click('Clear the schedule');
    await click('Erase');
    expect(sent()[0]!.random_start_min).toBe(0);
  });

  it('turns off without sending hidden edits', async () => {
    await page(on);
    await fireEvent.change(screen.getByLabelText('Start'), { target: { value: '12:30' } });
    await fireEvent.click(enabled());
    answer();
    await click('Save');
    expect(sent()).toEqual([{ ...on, enabled: false }]);
  });

  it('never overwrites an edit with a schedule changed elsewhere', async () => {
    fake.http.on('GET', SCHEDULE, json(200, on), json(200, { ...on, goal_wh: 30000 }));
    await start(state('scheduleInSlot'), '#schedule');
    await click('Increase: Energy');
    await send(state('scheduleInSlot', snapshot => { snapshot.schedule.rev = 2; }));
    expect(shown()).toEqual(['16 kWh']);
    expect(screen.getByText('The schedule was changed elsewhere.')).toBeTruthy();
    await click('Use the charger’s value');
    expect(shown()).toEqual(['30 kWh']);
  });
});

describe('the Schedule page after an action', () => {
  const focused = () => document.activeElement?.getAttribute('aria-label') ?? document.activeElement?.textContent?.trim();

  it('takes a save that was applied although the answer was lost', async () => {
    fake.http.on('GET', SCHEDULE, json(200, empty), json(200, { ...on, goal_wh: null }));
    await start(state('charging'), '#schedule');
    await fireEvent.click(enabled());
    fake.http.on('PUT', SCHEDULE, outcomeUnknown());
    await click('Save');
    expect(fake.http.sent('GET', SCHEDULE)).toHaveLength(2);
    expect(screen.queryByText('The schedule was changed elsewhere.')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Use the charger’s value' })).toBeNull();
    expect(document.querySelector('[data-error]')).not.toBeNull();
  });

  it('keeps the edit of a save that was not applied', async () => {
    fake.http.on('GET', SCHEDULE, json(200, on), json(200, { ...on }));
    await start(state('charging'), '#schedule');
    await click('Increase: Energy');
    fake.http.on('PUT', SCHEDULE, outcomeUnknown());
    await click('Save');
    expect(shown()).toEqual(['16 kWh']);
    expect(screen.queryByText('The schedule was changed elsewhere.')).toBeNull();
  });

  it('keeps the focus on a neighbour of a button that goes away', async () => {
    await page({ ...on, slots: Array(5).fill(night) }, state('modeOff'));
    await click('Add a slot');
    expect(focused()).toBe('Monday');
    expect(document.activeElement!.closest('fieldset')!.textContent).toContain('Slot 6');
    await click('Remove slot 6');
    expect(focused()).toBe('Add a slot');
    await click('Clear the schedule');
    expect(focused()).toBe('Cancel');
    await click('Cancel');
    expect(focused()).toBe('Clear the schedule');
    fake.http.on('PUT', SCHEDULE, json(200, empty));
    await click('Clear the schedule');
    await click('Erase');
    expect(document.activeElement).toBe(enabled());
  });

  it.each(['asked here', 'refused by the charger'])('drops the mode notice once another mode is chosen: %s', async way => {
    const refused = way === 'refused by the charger';
    await page(on, state(refused ? 'modeOff' : 'scheduleWaiting'));
    await fireEvent.click(enabled());
    if (refused) {
      fake.http.on('PUT', SCHEDULE, apiError(409, 'schedule_mode_active'));
      await click('Save');
      await send(state('scheduleWaiting', snapshot => { snapshot.seq += 1; }));
    }
    expect(screen.getByText(/or choose another mode first/)).toBeTruthy();
    await send(state('modeOff', snapshot => { snapshot.seq += 2; }));
    expect(screen.queryByText(/or choose another mode first/)).toBeNull();
  });
});

describe('the Charge screen in mode Scheduled', () => {
  async function charge(name: string, change?: Parameters<typeof state>[1], stored = on) {
    fake.http.on('GET', SCHEDULE, json(200, stored));
    await start(state(name, change));
  }

  it('scenario_waiting, scenario_waiting_for_a_slot', async () => {
    await charge('scheduleWaiting');
    expect(banner()).toContain('Charging starts at 22:00. Boost charges now.');
    expect(document.querySelector('.status-card')!.textContent).not.toContain('Waiting for the schedule');
    expect(document.querySelector('.banner-count')).toBeNull();
    expect(main()).toBe('Stay paused');
    expect(screen.getByRole('button', { name: 'Boost' }).className).toContain('accent');
    expect(document.querySelector('.main-action')!.className).toContain('plain');
    expect(screen.queryByText(/Resumes in/)).toBeNull();
  });

  // 22:05 and 21:00 on a Monday, the start of 22:00 delayed to 22:17: the charger reports the delayed one.
  it.each([['during_the_delay', 1325], ['before_the_slot', 1260]])('scenario_%s', async (_, now) => {
    await charge('scheduleWaiting', snapshot => { Object.assign(snapshot.schedule, { now_minute: now, next_minute: 1337 }); },
      { ...on, random_start_min: 30 });
    expect(banner()).toContain('Charging starts at 22:17. Boost charges now.');
  });

  it('scenario_tomorrow_or_later', async () => {
    await charge('scheduleNextWeek');
    expect(banner()).toContain('Charging starts on Monday at 22:00.');
  });

  it('scenario_slot_in_the_repeated_hour', async () => {
    await charge('scheduleWaiting', snapshot => { Object.assign(snapshot.schedule, { now_minute: 8815, next_minute: 8770 }); });
    expect(banner()).toContain('Charging starts at 02:10.');
  });

  it('scenario_time_unknown on the screen', async () => {
    await charge('scheduleTimeUnknown');
    expect(banner()).toContain('The charger does not know the time yet. Boost charges now.');
  });

  it('scenario_goal_reached', async () => {
    await charge('scheduleGoalReached');
    expect(banner()).toContain('Goal of 15 kWh reached.');
    expect(banner()).not.toContain('06:00');
  });

  it.each([true, false])('scenario_goal_reached_and_the_sun_decides, in a slot: %s', async inSlot => {
    await charge('scheduleGoalReachedNoSun', snapshot => { snapshot.schedule.in_slot = inSlot; });
    expect(banner()).toContain('Goal reached: only the sun can go on charging.');
    expect(banner()).not.toMatch(/\d\d:\d\d/);
  });

  it('scenario_outside_the_slots', async () => {
    await charge('scheduleSunOutsideWaiting');
    expect(banner()).toContain('Charging starts with enough sun, or at 22:00.');
    expect(main()).toBe('Stay paused');
  });

  it('leaves the sun its own texts', async () => {
    await charge('scheduleSunOutside');
    expect(banner()).toContain('Following the sun');
  });

  it('says until when a slot charges', async () => {
    await charge('scheduleInSlot');
    expect(banner()).toContain('Charging on schedule until 06:00.');
  });

  it.each(['ready', 'connected'])('does not say that a slot charges when the status is %s', async kind => {
    await charge('scheduleInSlot', snapshot => { snapshot.status.kind = kind; });
    expect(banner()).toContain('Slot running until 06:00.');
    expect(banner()).not.toContain('Charging on schedule');
  });

  it('names the day of a slot that ends more than a day ahead', async () => {
    await charge('scheduleInSlot', snapshot => { Object.assign(snapshot.schedule, { now_minute: 60, next_minute: 1440 + 360 }); });
    expect(banner()).toContain('Charging on schedule until Tuesday at 06:00.');
  });

  it('says nothing of a slot that never ends while nothing charges', () => {
    const open = (kind: string) => scheduleBanner(state('scheduleInSlot', snapshot => {
      snapshot.schedule.next_minute = null;
      snapshot.status.kind = kind;
    }) as never);
    expect(open('charging')).toEqual({ key: 'schedule.banner.always' });
    expect(open('connected')).toBeNull();
  });

  it('scenario_schedule_off_in_mode_scheduled', async () => {
    await charge('scheduleOffInModeScheduled');
    expect(banner()).toContain('turn it on in Settings, or choose another mode');
    for (const name of ['Normal', 'Off']) expect(screen.getByRole<HTMLButtonElement>('button', { name }).disabled).toBe(false);
    expect(screen.getByRole('button', { name: 'Scheduled' }).getAttribute('aria-pressed')).toBe('true');
  });

  it('names another cap or pause instead', () => {
    const banners = (change: Parameters<typeof state>[1]) => scheduleBanner(state('scheduleWaiting', change) as never);
    expect(banners(snapshot => { snapshot.closed_gates = ['schedule', 'below_minimum']; })).toBeNull();
    expect(banners(snapshot => { snapshot.status.paused_by = 'user_pause'; })).toEqual({ key: 'charge.paused.user_pause' });
    expect(scheduleBanner(state('scheduleInSlot', snapshot => { snapshot.limits.binding = 'cable'; }) as never)).toBeNull();
  });
});

describe('Boost', () => {
  const stop = () => screen.getByRole('button', { name: /^Stop the Boost/ });
  const dialog = () => within(document.querySelector<HTMLElement>('dialog[open]')!);
  const open = () => fireEvent.click(screen.getByRole('button', { name: 'Boost' }));
  const boosts = () => fake.http.sent('POST', command('boost')).map(request => JSON.parse(request.body!) as unknown);

  it('scenario_start', async () => {
    await start(state('solarWaiting'));
    fake.http.on('POST', command('boost'), accepted());
    await open();
    expect(dialog().getByText('Charge now, without waiting for the sun or the hours.')).toBeTruthy();
    expect(dialog().getByRole('button', { name: 'For a time' }).getAttribute('aria-pressed')).toBe('true');
    expect(shown()).toContain('2 h');
    await fireEvent.click(dialog().getByRole('button', { name: 'Start' }));
    await advance(0);
    expect(boosts()).toEqual([{ duration_s: 7200 }]);
    expect(document.querySelector('dialog[open]')).toBeNull();
    expect(screen.getByText('In progress…')).toBeTruthy();
    await send(state('solarWaiting', snapshot => { snapshot.settings_rev = 9; snapshot.boost = { left_s: 7199 }; }));
    expect(screen.queryByText('In progress…')).toBeNull();
  });

  it('sends null for until unplugged, and no less than 15 minutes', async () => {
    await start(state('solarWaiting'));
    fake.http.on('POST', command('boost'), accepted());
    await open();
    const slider = dialog().getByRole<HTMLInputElement>('slider', { name: 'Duration' });
    await fireEvent.input(slider, { target: { value: '0' } });
    expect(slider.getAttribute('aria-valuetext')).toBe('15 min');
    expect(dialog().getByRole<HTMLButtonElement>('button', { name: 'Decrease: Duration' }).disabled).toBe(true);
    await fireEvent.click(dialog().getByRole('button', { name: 'Until unplugged' }));
    expect(dialog().queryByRole('slider')).toBeNull();
    await fireEvent.click(dialog().getByRole('button', { name: 'Start' }));
    await advance(0);
    expect(boosts()).toEqual([{ duration_s: null }]);
  });

  it('scenario_running', async () => {
    await start(state('boostTimed'));
    expect(stop().textContent).toContain('1 h 30 left');
    expect(screen.queryByRole('button', { name: 'Boost' })).toBeNull();
    fake.http.on('POST', command('stop-boost'), accepted());
    await fireEvent.click(stop());
    await advance(0);
    expect(fake.http.sent('POST', command('stop-boost'))).toHaveLength(1);
    await send(state('boostTimed', snapshot => { snapshot.settings_rev = 9; snapshot.boost = null; }));
    expect(screen.getByRole('button', { name: 'Boost' })).toBeTruthy();
  });

  it.each([['solarWaiting', true], ['scheduleSunOutsideWaiting', true], ['charging', false]])('gives Boost the accent only in a wait: %s', async (name, wait) => {
    await start(state(name, snapshot => { if (name === 'charging') snapshot.mode = 'solar'; }));
    expect(screen.getByRole('button', { name: 'Boost' }).classList.contains('accent')).toBe(wait);
    expect(document.querySelector('.main-action')!.classList.contains('plain')).toBe(wait);
  });

  it('ends a time at 24 hours', async () => {
    await start(state('solarWaiting'));
    fake.http.on('POST', command('boost'), accepted());
    await open();
    const slider = dialog().getByRole<HTMLInputElement>('slider', { name: 'Duration' });
    await fireEvent.input(slider, { target: { value: slider.max } });
    expect(slider.getAttribute('aria-valuetext')).toBe('24 h');
    expect(dialog().getByRole<HTMLButtonElement>('button', { name: 'Increase: Duration' }).disabled).toBe(true);
    await fireEvent.click(dialog().getByRole('button', { name: 'Start' }));
    await advance(0);
    expect(boosts()).toEqual([{ duration_s: 86400 }]);
  });

  it.each([['solarWaiting', /^Boost$/], ['boostTimed', /^Stop the Boost/]])('is disabled with the link down: %s', async (name, label) => {
    await start(state(name));
    const button = () => screen.getByRole<HTMLButtonElement>('button', { name: label });
    expect(button().disabled).toBe(false);
    fake.ws.last.drop();
    await advance(0);
    expect(button().disabled).toBe(true);
  });

  it('says until unplugged', async () => {
    await start(state('boostUntilUnplug'));
    expect(stop().textContent).toContain('until unplugged');
  });

  it('scenario_choice_with_a_session_limit_reached', async () => {
    await start(state('boostLimitReached', snapshot => { snapshot.boost = null; }));
    await open();
    expect(dialog().getByText('Charge now, without the session limit.')).toBeTruthy();
  });

  it('scenario_session_limit_reached_during_a_boost', async () => {
    await start(state('boostLimitReached'));
    expect(stop().textContent).toContain('2 h left');
    expect(banner()).toContain('as asked');
    expect(main()).toBe('Resume without limit');
  });

  it.each(['charging', 'modeOff'])('is not offered in %s', async name => {
    await start(state(name));
    expect(screen.queryByRole('button', { name: 'Boost' })).toBeNull();
  });

  it('says why a Boost is refused', async () => {
    await start(state('solarWaiting'));
    fake.http.on('POST', command('boost'), apiError(409, 'gate_closed', { gates: ['heartbeat_unavailable'] }));
    await open();
    await fireEvent.click(dialog().getByRole('button', { name: 'Start' }));
    await advance(0);
    expect(screen.getByText('Charging blocked: Controller heartbeat unavailable.')).toBeTruthy();
  });
});

it('scenario_save_in_a_slot: the sun decides only outside, or once the goal is reached', () => {
  const decides = (name: string) => sunDecides(state(name) as never);
  expect(['scheduleInSlot', 'scheduleWaiting', 'boostUntilUnplug'].map(decides)).toEqual([false, false, false]);
  expect(['scheduleGoalReachedSun', 'scheduleSunOutsideWaiting', 'solarWaiting'].map(decides)).toEqual([true, true, true]);
});
