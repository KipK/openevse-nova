// Change m3-vehicle-data, tasks 5.1 to 5.3: the Vehicle section, the limit window, the Charge screen and the details.
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang, t } from '../src/lib/i18n.svelte';
import { apiError, installFakeApi, json, stateFixture, type FakeApi, type Json } from './fake';

const path = '/api/v1/installer/vehicle';
const command = '/api/v1/commands/session-limit';
const advance = vi.advanceTimersByTimeAsync;
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.open = true; } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.open = false; this.dispatchEvent(new Event('close')); } },
  });
  setLang('en');
  fake = installFakeApi();
});

afterEach(async () => {
  cleanup();
  await advance(0);
  fake.uninstall();
  history.replaceState(null, '', '/');
  vi.restoreAllMocks();
  vi.useRealTimers();
  localStorage.clear();
  sessionStorage.clear();
});

const settle = async () => { for (let i = 0; i < 4; i++) await advance(0); };

const car = (over: Record<string, Json> = {}): Json => ({ soc_pct: 62, soc_age_s: 30, ...over });
const state = (vehicle: Json | null, over: Record<string, Json> = {}): Json => ({ ...stateFixture('charging'), vehicle, ...over });
async function send(next: Json) {
  fake.ws.last.sendState(next);
  await tick();
}

async function start(first: Json, hash = '') {
  history.replaceState(null, '', hash || '/');
  fake.http.on('GET', '/api/v1/state', json(200, first));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  await send(first);
}

const squeeze = (text: string) => text.replace(/\s/g, '');
const tiles = () => squeeze(document.querySelector('.facts')!.textContent!);
const carTile = (label: string) => [...document.querySelectorAll('.facts .tile')].find(tile => tile.querySelector('dt')!.textContent === label);
const banner = () => document.querySelector('.banner')?.textContent ?? '';
const details = async () => {
  await fireEvent.click(screen.getByRole('button', { name: 'Details' }));
  await settle();
  return squeeze(document.querySelector('dialog[open]')!.textContent!);
};

describe('the Charge screen', () => {
  it('scenario_battery_at_sixty_two_percent', async () => {
    await start(state(car()));
    expect(carTile('Battery')!.textContent).toContain('62%');
    expect(carTile('Battery')!.classList.contains('old')).toBe(false);
    expect(carTile('Measured current')).toBeUndefined();
    const text = await details();
    expect(text).toContain('Battery62%');
    expect(text).toContain('Measuredcurrent15.8A');
  });

  it('shows the range without a state of charge', async () => {
    await start(state({ soc_pct: null, soc_age_s: null, range_km: 312, range_age_s: 30 }));
    expect(carTile('Range')!.textContent).toContain('312 km');
  });

  it('scenario_old_value', async () => {
    await start(state(car({ soc_age_s: 10800 })));
    expect(carTile('Battery')!.classList.contains('old')).toBe(true);
    expect(carTile('Battery')!.querySelector('.age')).toBeNull();
    expect(await details()).toContain('Updated3hago');
  });

  it('marks a value of unknown age as old, and one that grows old without a new state', async () => {
    await start(state(car({ soc_age_s: null })));
    expect(carTile('Battery')!.classList.contains('old')).toBe(true);
    expect(await details()).toContain('Ageunknown');
    await send(state(car({ soc_age_s: 3590 })));
    expect(carTile('Battery')!.classList.contains('old')).toBe(false);
    for (let i = 0; i < 4; i++) { await advance(4000); await send(state(car({ soc_age_s: 3601 }))); }
    expect(carTile('Battery')!.classList.contains('old')).toBe(true);
  });

  it('scenario_car_unplugged', async () => {
    await start({ ...stateFixture('status_disconnected'), vehicle: car() });
    expect(carTile('Battery')).toBeUndefined();
    expect(carTile('Measured current')).toBeTruthy();
    expect(await details()).toContain('Battery62%');
  });

  it('scenario_no_vehicle_topic', async () => {
    await start(state(null));
    expect(carTile('Measured current')).toBeTruthy();
    const text = await details();
    expect(text).not.toContain('Battery6');
    expect(text).not.toContain('Updated');
  });

  it('lists the remaining time, counting down, and the limit of the car', async () => {
    await start(state(car({ charge_time_left_s: 5400, charge_limit_pct: 90 })));
    const text = await details();
    expect(text).toContain('Timeleft,fromthecar1h30');
    expect(text).toContain('Thecar’slimit90%');
  });

  it('scenario_state_of_charge', async () => {
    await start(state(car(), { session_limit: { target_soc_pct: 80, reached: false } }));
    expect(tiles()).toContain('Battery62/80%');
    expect(banner()).not.toContain(t('charge.limit.waiting_car'));
    // The other tiles keep their figures.
    expect(carTile('Session energy')).toBeTruthy();
    expect(carTile('Charging time')).toBeTruthy();
  });

  it('scenario_state_of_charge_lost', async () => {
    await start(state(car({ soc_pct: null, soc_age_s: null }), { session_limit: { target_soc_pct: 80, reached: false } }));
    expect(tiles()).toContain('Battery–/80%');
    expect(document.querySelector('.banner')!.classList.contains('warning')).toBe(false);
    expect(banner()).not.toContain(t('charge.limit.waiting_car'));
  });

  it('scenario_waiting_for_a_new_value', async () => {
    await start(state(car({ soc_pct: 85 }), { session_limit: { target_soc_pct: 80, reached: false } }));
    expect(banner()).toContain('Waiting for a new value from the car.');
    // Another reason keeps the banner.
    await send({ ...stateFixture('sheddingActive'), vehicle: car({ soc_pct: 85 }), session_limit: { target_soc_pct: 80, reached: false } });
    expect(banner()).not.toContain('Waiting for a new value');
  });

  it('scenario_eighty_percent_reached', async () => {
    await start({ ...stateFixture('session_limit_reached_time'), vehicle: car({ soc_pct: 80 }), session_limit: { target_soc_pct: 80, reached: true } });
    expect(banner()).toContain('Stopped at 80%, as asked. Unplugging removes the limit.');
    expect(tiles()).toContain('Battery80/80%');
  });

  it('shows 62 of 100 percent and no value of 1000 miles', async () => {
    await start(state(car(), { session_limit: { target_soc_pct: 100, reached: false } }));
    expect(tiles()).toContain('Battery62/100%');
    await send(state({ range_mi: null, range_age_s: null }, { session_limit: { target_range_mi: 1000, reached: false } }));
    expect(tiles()).toContain('Range–/1,000mi');
  });

  it('never replaces the reason that limits the current with the wait for the car', async () => {
    const waiting = { vehicle: car({ soc_pct: 85 }), session_limit: { target_soc_pct: 80, reached: false } };
    await start({ ...stateFixture('cableLimited'), ...waiting });
    expect(banner()).toContain('The cable limits charging');
    await send({ ...stateFixture('link_down'), ...waiting });
    expect(banner()).not.toContain('Waiting for a new value');
  });

  it('keeps a range limit in its unit after the installer changed it, and says nothing of the plug-in', async () => {
    await start({ ...stateFixture('status_disconnected'), vehicle: { range_mi: 190, range_age_s: 5 },
      session_limit: { target_range_km: 300, reached: false } });
    expect(tiles()).toContain('Range–/300km');
    expect(banner()).not.toContain(t('charge.limit.unplugged'));
  });
});

describe('the limit window', () => {
  const open = async (first: Json) => {
    await start(first);
    await fireEvent.click(screen.getByRole('button', { name: 'This charge' }));
  };
  const button = (name: string) => screen.queryByRole<HTMLButtonElement>('button', { name });
  const value = () => document.querySelector('.panel .stepper strong')!.textContent;
  const note = () => document.querySelector('.panel .note')!.textContent;
  const post = () => JSON.parse(fake.http.sent('POST', command).at(-1)!.body!);

  it('scenario_car_without_a_value', async () => {
    await open(state(car({ soc_pct: null, soc_age_s: null })));
    expect(button('Battery')).toBeNull();
    expect(button('Range')).toBeNull();
    expect(button('Duration')).toBeTruthy();
    expect(note()).toBe(t('limit.from_now'));
  });

  it('scenario_eighty_percent, and its fine steps', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state(car()));
    await fireEvent.click(button('Battery')!);
    expect(value()).toBe('80%');
    expect(note()).toBe('');
    await fireEvent.click(button('Increase: Battery')!);
    expect(value()).toBe('81%');
    await fireEvent.click(button('Decrease: Battery')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ soc_pct: 80 });
    expect(screen.getAllByText('In progress…').length).toBeGreaterThan(0);
    await send(state(car(), { settings_rev: 9, session_limit: { target_soc_pct: 80, reached: false } }));
    expect(screen.queryByText('In progress…')).toBeNull();
  });

  it('scenario_range_in_miles', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state({ range_mi: 187, range_age_s: 3 }));
    expect(button('Battery')).toBeNull();
    await fireEvent.click(button('Range')!);
    expect(value()).toBe('200 mi');
    const legend = document.querySelector('.panel .legend')!.textContent;
    expect(legend).toContain('10 mi');
    expect(legend).toContain('1,000 mi');
    await fireEvent.click(button('Increase: Range')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ range_mi: 210 });
  });

  it('scenario_value_lost_while_a_limit_is_in_force', async () => {
    await open(state(car({ soc_pct: null, soc_age_s: null }), { session_limit: { target_soc_pct: 80, reached: false } }));
    expect(button('Battery')!.getAttribute('aria-pressed')).toBe('true');
    expect(value()).toBe('80%');
    expect(button('Increase: Battery')!.disabled).toBe(true);
    expect(button('Apply limit')!.disabled).toBe(true);
    expect(button('Remove the limit')!.disabled).toBe(false);
  });

  it('scenario_lower_target_than_the_one_reached', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 7 }));
    const reached = { ...stateFixture('session_limit_reached_time'), vehicle: car({ soc_pct: 80 }),
      session_limit: { target_soc_pct: 80, reached: true } };
    await open(reached);
    await fireEvent.click(button('Battery')!);
    for (let i = 0; i < 10; i++) await fireEvent.click(button('Decrease: Battery')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ soc_pct: 70 });
    await send(reached);
    expect(screen.queryByText('In progress…')).toBeNull();
    await advance(6000);
    expect(screen.queryByText(t('command.not_confirmed'))).toBeNull();
    expect(banner()).toContain('Stopped at 80%');
  });

  const slider = () => document.querySelector<HTMLInputElement>('.panel input[type=range]')!;
  const increase = async (times: number) => {
    for (let i = 0; i < times; i++) await fireEvent.click(button('Increase: Battery')!);
  };

  it('scenario_car_that_stops_first, also for a limit in force above it', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state(car({ charge_limit_pct: 80 }), { session_limit: { target_soc_pct: 90, reached: false } }));
    expect(value()).toBe('80%');
    expect(note()).toBe('Limit set in the car: 80%.');
    expect(button('Increase: Battery')!.disabled).toBe(true);
    expect(slider().value).toBe(slider().max);
    expect(slider().getAttribute('aria-valuetext')).toBe('80%');
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ soc_pct: 80 });
  });

  it('scenario_car_limit_between_two_positions', async () => {
    await open(state(car({ charge_limit_pct: 87 })));
    await fireEvent.click(button('Battery')!);
    expect(note()).toBe('');
    await increase(10);
    expect(value()).toBe('87%');
    expect(note()).toBe('Limit set in the car: 87%.');
    const last = Number(slider().max);
    for (const [at, shown] of [[last - 1, '85%'], [last - 2, '80%'], [last, '87%']] as const) {
      await fireEvent.input(slider(), { target: { value: String(at) } });
      expect(value()).toBe(shown);
    }
  });

  it.each([null, 0])('scenario_no_car_limit (%s)', async limit => {
    await open(state(car({ charge_limit_pct: limit })));
    await fireEvent.click(button('Battery')!);
    await increase(30);
    expect(value()).toBe('100%');
    expect(note()).toBe('');
  });

  it('scenario_car_limit_changes_while_the_window_is_open', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state(car()));
    await fireEvent.click(button('Increase: Duration')!);
    const duration = value();
    await fireEvent.click(button('Battery')!);
    await increase(12);
    await send(state(car({ charge_limit_pct: 90 })));
    expect(value()).toBe('90%');
    expect(note()).toBe('Limit set in the car: 90%.');
    await fireEvent.click(button('Duration')!);
    expect(value()).toBe(duration);
    await fireEvent.click(button('Battery')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ soc_pct: 90 });
  });

  it.each([[90, true], [85, false], [95, false]] as const)(
    'scenario_value_lowered_by_the_charger: 95 asked, %i in force, confirmed %s', async (held, confirmed) => {
      fake.http.on('POST', command, json(200, { settings_rev: 9 }));
      await open(state(car({ charge_limit_pct: 95 })));
      await fireEvent.click(button('Battery')!);
      await increase(15);
      await fireEvent.click(button('Apply limit')!);
      await advance(0);
      expect(post()).toEqual({ soc_pct: 95 });
      await send(state(car({ charge_limit_pct: 90 }), { settings_rev: 9, session_limit: { target_soc_pct: held, reached: false } }));
      expect(screen.queryByText('In progress…') === null).toBe(confirmed);
      await advance(6000);
      expect(screen.queryByText(t('command.not_confirmed')) === null).toBe(confirmed);
    });

  it.each([[80, true], [90, false]] as const)('a limit reached at 80 asked again at %i: confirmed %s', async (asked, confirmed) => {
    fake.http.on('POST', command, json(200, { settings_rev: 7 }));
    await open({ ...stateFixture('session_limit_reached_time'), vehicle: car({ soc_pct: 80 }),
      session_limit: { target_soc_pct: 80, reached: true } });
    for (let i = 80; i < asked; i++) await fireEvent.click(button('Increase: Battery')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ soc_pct: asked });
    // With no new state at all.
    expect(screen.queryByText('In progress…') === null).toBe(confirmed);
    await advance(6000);
    expect(screen.queryByText(t('command.not_confirmed')) === null).toBe(confirmed);
  });

  it('sends a range in km', async () => {
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state({ range_km: 312, range_age_s: 3 }));
    await fireEvent.click(button('Range')!);
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ range_km: 200 });
  });

  it('keeps the chosen kind, with Apply disabled, when its value goes, and drops it at the next opening', async () => {
    await open(state(car()));
    await fireEvent.click(button('Battery')!);
    await send(state(car({ soc_pct: null, soc_age_s: null })));
    expect(button('Battery')!.getAttribute('aria-pressed')).toBe('true');
    expect(value()).toBe('80%');
    expect(button('Apply limit')!.disabled).toBe(true);
    // The window of the desktop layout is made again with the page.
    for (const hash of ['#status', '#charge']) {
      history.replaceState(null, '', hash);
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      await settle();
    }
    await fireEvent.click(button('This charge')!);
    expect(button('Battery')).toBeNull();
    expect(button('Duration')!.getAttribute('aria-pressed')).toBe('true');
  });

  it('keeps a chosen range when the unit changes, and offers the unit read now over that of a limit in force', async () => {
    await open(state({ range_km: 312, range_age_s: 3 }));
    await fireEvent.click(button('Range')!);
    await send(state({ range_mi: 190, range_age_s: 3 }));
    expect(value()).toBe('200 km');
    expect(button('Apply limit')!.disabled).toBe(true);
    cleanup();
    fake.uninstall();
    fake = installFakeApi();
    fake.http.on('POST', command, json(200, { settings_rev: 9 }));
    await open(state({ range_mi: 190, range_age_s: 3 }, { session_limit: { target_range_km: 300, reached: false } }));
    expect(value()).toBe('200 mi');
    await fireEvent.click(button('Apply limit')!);
    await advance(0);
    expect(post()).toEqual({ range_mi: 200 });
  });

  it('says in words that the value is gone when the charger refuses', async () => {
    fake.http.on('POST', command, apiError(409, 'vehicle_value_unavailable'));
    await open(state(car()));
    await fireEvent.click(button('Battery')!);
    await fireEvent.click(button('Apply limit')!);
    await settle();
    expect(screen.getAllByText('The car’s value is no longer available.').length).toBeGreaterThan(0);
  });
});

describe('the Vehicle section', () => {
  const topics = { soc_topic: '', range_topic: '', range_unit: 'km', charge_time_left_topic: '', charge_limit_topic: '' };
  const nothing = { soc: null, range: null, charge_time_left: null, charge_limit: null };
  const doc = (over: Record<string, Json> = {}, readings: Record<string, Json> = {}): Json =>
    ({ ...topics, mqtt_state: 'connected', refused: [], ...over, readings: { ...nothing, ...readings } });
  const field = (input: string) => document.getElementById(`vehicle-${input}-topic`) as HTMLInputElement;
  const row = (input: string) => field(input).closest('.row')!.textContent!.replace(/\s+/g, ' ');
  const unit = () => document.getElementById('vehicle-unit') as HTMLSelectElement | null;
  const save = async () => {
    await fireEvent.submit(screen.getByRole('button', { name: 'Save' }).closest('form')!);
    await settle();
  };

  async function section(document_: Json, first: Json = stateFixture('charging')) {
    fake.http.on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
      .on('GET', path, json(200, document_));
    await start(first, '#vehicle');
    await settle();
    const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
    pin.value = 'nova123';
    await fireEvent.submit(pin.form!);
    await settle();
  }

  it('scenario_nothing_set', async () => {
    await section(doc());
    expect(document.querySelectorAll('main input').length).toBe(4);
    for (const input of ['soc', 'range', 'charge_time_left', 'charge_limit']) expect(field(input).value).toBe('');
    expect(screen.getByText('Nova reads these values of the car over MQTT.')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Help: Vehicle' })).toBeTruthy();
    expect(unit()).toBeNull();
  });

  it('offers the unit with a range topic and stores the whole document', async () => {
    fake.http.on('PUT', path, json(200, doc({ range_topic: 'car/range', range_unit: 'mi' })));
    await section(doc());
    await fireEvent.input(field('range'), { target: { value: 'car/range' } });
    await fireEvent.change(unit()!, { target: { value: 'mi' } });
    await save();
    expect(JSON.parse(fake.http.sent('PUT', path)[0]!.body!)).toEqual({ ...topics, range_topic: 'car/range', range_unit: 'mi' });
  });

  it('scenario_value_not_readable, and a number out of range', async () => {
    await section(doc({ soc_topic: 'car/soc', charge_limit_topic: 'car/limit', range_topic: 'car/range' }, {
      soc: { error: 'not_a_number', age_ms: 500, retained: false },
      range: { value_milli: 312500, age_ms: 30000, retained: true },
      charge_limit: { value_milli: 140000, age_ms: 0, retained: false },
    }));
    expect(row('soc')).toContain('not a number');
    expect(row('range')).toContain('312.5 km · 0:30 ago');
    expect(row('range')).toContain(t('mqtt.retained_marker'));
    expect(row('charge_limit')).toContain('out of range');
    expect(row('charge_time_left')).toContain('Not set up');
  });

  it('scenario_topic_refused_by_the_broker', async () => {
    await section(doc({ range_topic: 'car/range', refused: ['range_topic'] }));
    expect(row('range')).toContain('The broker does not allow this topic.');
    expect(row('soc')).not.toContain('broker');
  });

  it('scenario_mqtt_off', async () => {
    await section(doc({ mqtt_state: 'disabled' }));
    expect(screen.getByText(/MQTT is off/)).toBeTruthy();
    expect(screen.getByRole('link', { name: /MQTT/ }).getAttribute('href')).toBe('#mqtt');
  });

  it('shows a refused topic on its field and warns while load shedding is on', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'range_topic' }));
    await section(doc(), stateFixture('sheddingActive'));
    expect(document.getElementById('vehicle-warning')!.textContent).toBe('Nova reconnects; charging may slow or pause if the meter value is late.');
    await fireEvent.input(field('range'), { target: { value: 'car/#' } });
    await save();
    expect(field('range').getAttribute('aria-invalid')).toBe('true');
    expect(row('range')).toContain('Topic refused');
  });
});
