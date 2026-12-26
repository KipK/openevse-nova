// @vitest-environment jsdom
// Change m2-solar-divert, tasks 6.2 and 6.3: the scenarios of its web-ui spec.
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import type { Topic } from '../src/lib/help';
import { setLang, t } from '../src/lib/i18n.svelte';
import { quantities } from '../src/lib/mqtt';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import { apiError, infoFixture, installFakeApi, json, networkError, stateFixture, text, type FakeApi, type Json } from './fake';

const path = '/api/v1/installer/solar';
const metersPath = '/api/v1/installer/measurements';
const advance = vi.advanceTimersByTimeAsync;
const stored = { enabled: true, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 90 };
const off = { enabled: false, power_limit_w: null, current_limit_ma: null, refresh_delay_s: 90, fallback: 'stop', rise_filter_s: 60 };
const limits = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
const meters = (over: Record<string, Json> = {}, readings: Record<string, Json> = {}) => ({
  ...Object.fromEntries(quantities.map(quantity => [`${quantity}_topic`, ''])),
  grid_power_topic: 'meter/power', use_retained: false, mqtt_state: 'connected', ...over,
  readings: { ...Object.fromEntries(quantities.map(quantity => [quantity, null])), ...readings },
});
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false, accept_commands: false, password_set: false,
  status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
};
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

const settle = async () => { for (let i = 0; i < 6; i++) await advance(0); };

/** A state with solar charging on, in the mode and with the readings given. */
function solarState(over: Record<string, Json> = {}, name = 'charging', mode = 'normal') {
  const state = stateFixture(name);
  if (name === 'charging') state.mode = mode;
  state.solar = { ...state.solar, enabled: true, ...over };
  return state;
}

async function open(hash: string, state: Json) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, state));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
  fake.ws.last.sendInfo(infoFixture());
  await settle();
}

type Page = { sun?: Json; topics?: Json; phases?: 1 | 3; state?: Json; shed?: Json; hash?: string };
async function installer({ sun = stored, topics = meters(), phases = 1, state = solarState(), shed = off, hash = '#solar' }: Page = {}) {
  fake.http.on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', path, json(200, sun))
    .on('GET', metersPath, json(200, topics))
    .on('GET', '/api/v1/installer/mqtt', json(200, mqtt))
    .on('GET', '/api/v1/installer/shedding', json(200, shed))
    .on('GET', '/api/v1/installer/limits', json(200, { ...limits, phases }));
  await open(hash, state);
  const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
  pin.value = 'nova123';
  await fireEvent.submit(pin.form!);
  await settle();
}

async function go(hash: string) {
  history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await settle();
}
const send = async (state: Json) => { fake.ws.last.sendState(state); await settle(); };
const page = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
const field = <T extends HTMLElement = HTMLInputElement>(label: string) => screen.getByLabelText<T & HTMLInputElement>(label);
const choose = async (label: string, value: string) => { await fireEvent.change(field(label), { target: { value } }); await settle(); };
const hint = (id: string) => document.getElementById(id + '-hint')?.textContent;
const form = () => document.querySelector('form.installer-form')!;
const save = async () => { await fireEvent.submit(form()); await settle(); };
const links = () => screen.queryAllByRole('link').map(link => link.getAttribute('href'))
  .filter(href => href === '#mqtt' || href === '#measurements');
const enable = 'Enable solar charging';
const accepted = 'Accepted grid power (W or VA)';
const modes = () => [...document.querySelectorAll<HTMLButtonElement>('.modes button')].map(button => button.textContent);

describe('solar charging is an option', () => {
  it('scenario_open_solar', async () => {
    await installer({ sun: { ...stored, enabled: false } });
    expect(screen.getByRole('heading', { name: 'Solar' })).toBeTruthy();
    expect(field(enable).checked).toBe(false);
    expect(screen.queryByText('Planned for a later version.')).toBeNull();
  });

  it('scenario_option_off', async () => {
    await installer({ sun: { ...stored, enabled: false }, state: stateFixture('charging') });
    expect([...form().querySelectorAll('input, select, textarea')]).toEqual([field(enable)]);
    expect(page()).toContain(en['solar.enabled_hint']);
    expect(page()).not.toContain('Right now');
    // An edit made before turning the option off again is dropped.
    await fireEvent.click(field(enable));
    await fireEvent.input(field(accepted), { target: { value: '700' } });
    await fireEvent.click(field(enable));
    await fireEvent.click(field(enable));
    expect(field(accepted).value).toBe('0');
  });

  it('scenario_mode_offered', async () => {
    await open('#charge', stateFixture('charging'));
    expect(modes()).toEqual(['Normal', 'Off']);
    await send(solarState());
    expect(modes()).toEqual(['Normal', 'Solar', 'Off']);
    // The mode in force stays offered, option or not.
    const state = solarState({ enabled: false }, 'charging', 'solar');
    await send(state);
    expect(modes()).toEqual(['Normal', 'Solar', 'Off']);
  });

  it('scenario_turned_off_in_mode_solar', async () => {
    fake.http.on('PUT', path, apiError(409, 'solar_mode_active'));
    await installer();
    await fireEvent.click(field(enable));
    expect(screen.queryByText(en['solar.mode_active'])).toBeNull();
    await save();
    expect(JSON.parse(fake.http.sent('PUT', path)[0]!.body!)).toEqual({ ...stored, enabled: false });
    expect(screen.getByText(en['solar.mode_active'])).toBeTruthy();
    expect(page()).not.toContain(en['system.save_failed']);
  });
});

describe('the installer configures solar charging', () => {
  it('saves the whole document', async () => {
    const next = { ...stored, battery: 'car_first', accepted_grid_power_w: 700, hold_s: 600, refresh_delay_s: 120 };
    fake.http.on('PUT', path, json(200, next));
    await installer();
    await choose('Home battery', 'car_first');
    await fireEvent.input(field(accepted), { target: { value: '700' } });
    await fireEvent.input(field('Keep charging when the sun drops (seconds)'), { target: { value: '600' } });
    await fireEvent.input(field('Meter value is too old after (seconds)'), { target: { value: '120' } });
    await save();
    expect(JSON.parse(fake.http.sent('PUT', path)[0]!.body!)).toEqual(next);
    expect(screen.getByText(en['shedding.saved'])).toBeTruthy();
    expect(hint('solar-refresh_delay_s')).toBe(en['solar.refresh_delay_s_hint']);
  });

  it('refuses an emptied number and shows the range of a refusal', async () => {
    fake.http.on('PUT', path, apiError(422, 'invalid_field', { field: 'accepted_grid_power_w', min: 0, max: 5000 }));
    await installer();
    await fireEvent.input(field(accepted), { target: { value: '' } });
    await save();
    expect(fake.http.sent('PUT', path)).toHaveLength(0);
    expect(page()).toContain(en['shedding.need_number']);
    await fireEvent.input(field(accepted), { target: { value: '6000' } });
    await save();
    expect(page()).toContain('Enter a number from 0 to 5,000.');
    expect(field(accepted).getAttribute('aria-invalid')).toBe('true');
  });

  it('scenario_battery_first', async () => {
    await installer();
    await choose('Home battery', 'battery_first');
    expect(screen.queryByLabelText(accepted)).toBeNull();
    expect(hint('solar-battery')).toBe('Nova leaves about 200 W to the grid, so that the battery keeps priority.');
    // Optional: nothing is said to be missing.
    expect(page()).not.toContain(t('solar.needs', { name: 'Battery power' }));
  });

  it('scenario_battery_power_missing', async () => {
    await installer({ sun: { ...stored, battery: 'car_first' } });
    expect(screen.getByText(/Nova needs “Battery power” in Measurements\./)).toBeTruthy();
    expect(links()).toContain('#measurements');
  });

  it('scenario_solar_power_for_the_car', async () => {
    await installer({ sun: { ...stored, battery: 'battery_first' } });
    await choose('What Nova follows', 'solar_power');
    expect(hint('solar-reference')).toBe('Nova uses this value as it is: it does not subtract the house.');
    expect(screen.queryByLabelText('Home battery')).toBeNull();
    // Battery first says nothing about this reference.
    expect(field(accepted)).toBeTruthy();
    expect(screen.getByText(/Nova needs “Solar power for the car” in Measurements\./)).toBeTruthy();
  });

  it.each([[1, 1379, false], [1, 1380, true], [3, 4139, false], [3, 4140, true]] as const)(
    'scenario_accepted_grid_power_enough_to_charge_alone: %i phase, %i W', async (phases, watts, said) => {
      await installer({ phases });
      await fireEvent.input(field(accepted), { target: { value: String(watts) } });
      expect(!!screen.queryByText(en['solar.no_sun_needed'])).toBe(said);
    });

  it('scenario_what_accepted_grid_power_does', async () => {
    await installer();
    expect(hint('solar-accepted_grid_power_w')).toBe('Only to reach the 6 A that a car needs. Above that, the sun alone.');
  });

  it('scenario_three_phase_charger', async () => {
    await installer({ phases: 3 });
    expect(page()).toContain('Charging starts at about 4,100 W of surplus, also for a car that uses one phase.');
  });

  it('says nothing about three phases on one', async () => {
    await installer();
    expect(page()).not.toContain(en['solar.three_phases']);
  });

  it('scenario_panels_that_never_export', async () => {
    await installer();
    expect(hint('solar-reference')).toBe('Nova follows what your meter shows going to the grid.');
    // The rest, zero export included, is in the help of this setting.
    expect(screen.getByRole('button', { name: 'Help: What Nova follows' })).toBeTruthy();
  });

  it('warns that MQTT is off', async () => {
    await installer({ topics: meters({ mqtt_state: 'disabled' }) });
    expect(screen.getByText(new RegExp(en['shedding.mqtt_off']))).toBeTruthy();
    expect(links()).toContain('#mqtt');
  });

  it('scenario_solar_setting_typed_but_not_saved', async () => {
    await installer();
    await choose('Home battery', 'car_first');
    expect(page()).toContain('Save first, then open Measurements.');
    expect(links()).toEqual([]);
  });

  it.each([['en', en], ['fr', fr]] as const)('scenario_solar_settings_without_help (%s)', async (lang, messages) => {
    setLang(lang);
    for (const topic of ['solar', 'solar_reference', 'home_battery', 'accepted_grid_power', 'solar_hold', 'refresh_delay']) {
      for (const code of new Set([lang, 'en'])) {
        fake.http.on('GET', `https://raw.githubusercontent.com/KipK/openevse-nova/main/docs/help/${code}/${topic}.md`, networkError());
      }
    }
    await installer({ sun: { ...stored, battery: 'car_first', accepted_grid_power_w: 1380 }, phases: 1 });
    for (const [id, key] of [
      ['solar-enabled', 'solar.enabled_hint'], ['solar-reference', 'solar.reference_grid_hint'],
      ['solar-battery', 'solar.battery_car_first_hint'], ['solar-accepted_grid_power_w', 'solar.accepted_grid_power_w_hint'],
      ['solar-hold_s', 'solar.hold_s_hint'], ['solar-refresh_delay_s', 'solar.refresh_delay_s_hint'],
    ] as const) expect(hint(id), id).toBe(messages[key]);
    expect(page()).toContain(messages['solar.no_sun_needed']);
    expect(page()).toContain(t('solar.needs', { name: messages['mqtt.battery_power'] }));
    const help = [...form().querySelectorAll<HTMLButtonElement>('button.help')];
    expect(help).toHaveLength(6);
    // Without Internet the window of each says that the help is there.
    for (const button of help) {
      const before = fake.http.requests.length;
      await fireEvent.click(button);
      await settle();
      const dialog = document.querySelector<HTMLDialogElement>('dialog[open]')!;
      expect(dialog.textContent).toContain(messages['help.source']);
      expect(fake.http.requests.length).toBeGreaterThan(before);
      dialog.close();
      await settle();
    }
  });

  it.each([['en', en], ['fr', fr]] as const)('keeps every line at most 90 characters (%s)', (_, messages) => {
    const lines = Object.entries(messages).filter(([key]) => /^(solar\..*_hint|measurements\.hint\.(battery|solar)_power)$/.test(key));
    expect(lines).toHaveLength(10);
    for (const [key, value] of lines) expect(value.length, key).toBeLessThanOrEqual(90);
  });

  it('scenario_help_of_a_solar_setting', async () => {
    setLang('fr');
    const topic: Topic = 'home_battery';
    const url = `https://raw.githubusercontent.com/KipK/openevse-nova/main/docs/help/fr/${topic}.md`;
    fake.http.on('GET', url, text(200, '# Batterie\n\nTexte de la batterie.\n\n[Guide](../../solar-charging.md#batterie)\n'));
    await installer();
    await fireEvent.click(screen.getByRole('button', { name: 'Aide : Batterie de la maison' }));
    await settle();
    expect(document.querySelector('dialog[open]')!.textContent).toContain('Texte de la batterie.');
  });
});

describe('a hidden solar setting is saved as stored', () => {
  const sent = () => JSON.parse(fake.http.sent('PUT', path)[0]!.body!);

  it.each(['', '6000'])('keeps the accepted grid power behind battery first (%j)', async typed => {
    fake.http.on('PUT', path, json(200, stored));
    await installer();
    await fireEvent.input(field(accepted), { target: { value: typed } });
    await choose('Home battery', 'battery_first');
    await save();
    expect(sent()).toEqual({ ...stored, battery: 'battery_first' });
  });

  it('keeps the battery setting behind solar power for the car', async () => {
    fake.http.on('PUT', path, json(200, stored));
    await installer();
    await choose('Home battery', 'car_first');
    await choose('What Nova follows', 'solar_power');
    await save();
    expect(sent()).toEqual({ ...stored, reference: 'solar_power' });
  });
});

describe('the Solar section shows the meter in words', () => {
  it('scenario_exporting', async () => {
    await installer({ state: solarState({ grid_power_w: -1200 }) });
    expect(screen.getByText('Right now: 1,200 W go to the grid.')).toBeTruthy();
    expect(screen.getByText(en['solar.compare'])).toBeTruthy();
    await send(solarState({ grid_power_w: 300 }));
    expect(screen.getByText('Right now: 300 W come from the grid.')).toBeTruthy();
  });

  it('scenario_battery_charging', async () => {
    await installer({ sun: { ...stored, battery: 'car_first' }, topics: meters({ battery_power_topic: 'meter/battery' }),
      state: solarState({ grid_power_w: 0, battery_power_w: -800 }) });
    expect(screen.getByText('Right now: the battery is charging with 800 W.')).toBeTruthy();
  });

  it('shows the solar power for the car', async () => {
    await installer({ sun: { ...stored, reference: 'solar_power' }, topics: meters({ solar_power_topic: 'sun' }),
      state: solarState({ solar_power_w: 2500 }) });
    expect(screen.getByText('Right now: 2,500 W of solar power for the car.')).toBeTruthy();
  });

  it('shows no reading as current once the connection is lost', async () => {
    await installer({ state: solarState({ grid_power_w: -1200 }) });
    fake.ws.last.drop();
    await advance(20_000);
    await settle();
    expect(page()).not.toContain('Right now');
    expect(page()).not.toContain('No recent value');
  });

  it('scenario_no_value', async () => {
    await installer({ state: solarState({ grid_power_w: null }) });
    expect(screen.getByText(/No recent value arrives for “Grid power”\./)).toBeTruthy();
    expect(links()).toContain('#measurements');
  });
});

describe('the Measurements page with solar charging', () => {
  const row = (quantity: string) => document.getElementById(`measurement-${quantity}-topic`)!;
  const folded = (quantity: string) => !!row(quantity).closest('details');
  const rowText = (quantity: string) => row(quantity).closest('.row')!.textContent!.replace(/\s+/g, ' ');
  const measurements = (over: Page = {}) => installer({ hash: '#measurements', ...over });

  it('scenario_car_first', async () => {
    await measurements({ sun: { ...stored, battery: 'car_first' } });
    expect(folded('grid_power')).toBe(false);
    expect(folded('battery_power')).toBe(false);
    expect(folded('solar_power')).toBe(true);
    for (const quantity of ['grid_power', 'battery_power']) expect(rowText(quantity)).toContain('Used by solar charging');
  });

  it('scenario_battery_first_without_battery_power', async () => {
    await measurements({ sun: { ...stored, battery: 'battery_first' } });
    expect(folded('battery_power')).toBe(false);
    expect(rowText('battery_power')).not.toContain('Used by');
    expect(rowText('grid_power')).toContain('Used by solar charging');
  });

  it('scenario_solar_option_off', async () => {
    await measurements({ sun: { ...stored, enabled: false, battery: 'car_first' } });
    expect(folded('battery_power')).toBe(true);
    expect(folded('solar_power')).toBe(true);
  });

  it('scenario_used_by_both', async () => {
    await measurements({ shed: { ...off, enabled: true, power_limit_w: 9000 } });
    expect(rowText('grid_power')).toContain('Used by load shedding and solar charging');
  });

  it('scenario_battery_that_charges', async () => {
    await measurements({ topics: meters({ battery_power_topic: 'meter/battery' }, { battery_power: { value_milli: -800000, age_ms: 1000 } }) });
    expect(rowText('battery_power')).toContain('The battery is charging with 800 W');
    expect(rowText('battery_power')).not.toContain('-800');
  });

  it.each(['#measurements', '#mqtt'])('scenario_save_in_mode_solar (%s)', async hash => {
    await installer({ hash, state: solarState({}, 'solarHolding') });
    const button = screen.getByRole('button', { name: t('system.save') });
    expect(button.getAttribute('aria-describedby')).toBe(screen.getByText(en['mqtt.solar_save_warning']).id);
    expect(screen.queryByText(en['mqtt.shedding_save_warning'])).toBeNull();
    // With load shedding on too, both stand beside the button.
    const both = solarState({}, 'solarHolding');
    both.shedding = stateFixture('sheddingActive').shedding;
    await send(both);
    expect(button.getAttribute('aria-describedby')!.split(' ')).toHaveLength(2);
  });

  it.each(['#measurements', '#mqtt'])('scenario_topics_too_long (%s)', async hash => {
    const target = '/api/v1/installer/' + hash.slice(1);
    fake.http.on('PUT', target, apiError(422, 'texts_too_long', { over_bytes: 12 }));
    await installer({ hash });
    await save();
    expect(page()).toContain('too long together: remove 12 characters from the topics or the MQTT texts.');
    expect(form().querySelectorAll('[aria-invalid="true"]')).toHaveLength(0);
    if (hash === '#measurements') expect((row('grid_power') as HTMLInputElement).value).toBe('meter/power');
  });

  it('scenario_save_in_a_slot: warns only once the sun can decide', async () => {
    const inSlot = solarState({}, 'scheduleInSlot');
    await installer({ hash: '#mqtt', state: inSlot });
    expect(screen.queryByText(en['mqtt.solar_save_warning'])).toBeNull();
    const outside = solarState({}, 'scheduleSunOutsideWaiting');
    outside.seq += 1;
    await send(outside);
    expect(screen.getByText(en['mqtt.solar_save_warning'])).toBeTruthy();
  });

  it('opens the page from the settings and keeps the warning away in mode Normal', async () => {
    await installer({ hash: '#mqtt' });
    expect(screen.queryByText(en['mqtt.solar_save_warning'])).toBeNull();
    await go('#settings');
    expect(screen.getByRole('link', { name: 'Solar' }).getAttribute('href')).toBe('#solar');
  });
});

describe('the Charging screen says what the sun allows', () => {
  const banner = () => document.querySelector('.banner')?.textContent!.replace(/\s+/g, ' ');
  const main = () => document.querySelector<HTMLButtonElement>('.main-action');
  /** What a screen reader hears of the banner. */
  const heard = () => {
    const copy = document.querySelector('.banner')!.cloneNode(true) as HTMLElement;
    copy.querySelectorAll('[aria-hidden="true"]').forEach(node => node.remove());
    return copy.textContent!.replace(/\s+/g, ' ');
  };
  const paused = (by: string) => {
    const state = stateFixture('solarWaiting');
    state.status.paused_by = by;
    return state;
  };

  it('scenario_hold', async () => {
    await open('#charge', stateFixture('solarHolding'));
    expect(banner()).toContain('Not enough sun: 6 A for 4:00 more, then a pause.');
    const said = heard();
    expect(said).toContain('Not enough sun: 6 A, then a pause.');
    await advance(1000);
    expect(banner()).toContain('6 A for 3:59 more');
    expect(heard()).toBe(said);
  });

  it('keeps one polite region when the hold begins', async () => {
    const state = stateFixture('solarHolding');
    state.solar = { ...state.solar, state: 'following', hold_left_ms: null };
    await open('#charge', state);
    const region = document.querySelector('.banner')!;
    expect(region.getAttribute('aria-live')).toBe('polite');
    await send(stateFixture('solarHolding'));
    expect(document.querySelector('.banner')).toBe(region);
    expect(region.getAttribute('aria-live')).toBe('polite');
    expect(heard()).toContain('Not enough sun');
  });

  it('scenario_waiting', async () => {
    await open('#charge', stateFixture('solarWaiting'));
    expect(banner()).toContain(en['solar.banner.waiting']);
    expect(page()).not.toContain(en['charge.gate.below_minimum']);
    expect(document.querySelector('.banner-count')).toBeNull();
  });

  it('scenario_waiting_for_sun', async () => {
    await open('#charge', stateFixture('solarWaiting'));
    expect(main()!.textContent!.trim()).toBe('Stay paused');
    expect(page()).not.toContain('Resumes in');
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Normal' }).disabled).toBe(false);
    // Another gate than the sun: nothing to hold back.
    const state = stateFixture('solarWaiting');
    state.closed_gates = ['below_minimum', 'controller_fault'];
    await send(state);
    expect(main()).toBeNull();
    expect(banner()).toContain(en['charge.gate.controller_fault']);
  });

  it('scenario_paused_by_the_user_in_mode_solar', async () => {
    await open('#charge', paused('user_pause'));
    expect(banner()).toContain(en['charge.paused.user_pause']);
    expect(main()!.textContent!.trim()).toBe('Resume');
    expect(page().split(en['charge.paused.user_pause'])).toHaveLength(2);
  });

  it.each(['user_pause', 'external'])('says who paused while load shedding decides too (%s)', async by => {
    const state = paused(by);
    state.limits.binding = 'load_shedding';
    state.shedding = stateFixture('sheddingActive').shedding;
    await open('#charge', state);
    expect(page().split(t(`charge.paused.${by}`))).toHaveLength(2);
  });

  it('says that solar charging was turned off elsewhere', async () => {
    fake.http.on('POST', '/api/v1/commands/mode', apiError(409, 'solar_off'));
    await open('#charge', solarState());
    await fireEvent.click(screen.getByRole('button', { name: 'Solar' }));
    await settle();
    expect(page()).toContain('Solar charging is turned off.');
  });

  it('scenario_paused_by_the_user_without_sun', async () => {
    const state = paused('user_pause');
    state.closed_gates = ['below_minimum'];
    await open('#charge', state);
    expect(main()!.textContent!.trim()).toBe('Resume');
    expect(main()!.disabled).toBe(false);
  });

  it('scenario_resume_without_sun, then scenario_resume_undone', async () => {
    const answer = json(200, { settings_rev: 7 });
    fake.http.on('POST', '/api/v1/commands/resume', answer).on('POST', '/api/v1/commands/pause', answer);
    await open('#charge', paused('user_pause'));
    await fireEvent.click(main()!);
    await settle();
    await send(paused('gate'));
    await advance(6000);
    expect(page()).not.toContain(en['command.not_confirmed']);
    expect(banner()).toContain(en['solar.banner.waiting']);
    await fireEvent.click(main()!);
    await settle();
    await send(paused('user_pause'));
    expect(banner()).toContain(en['charge.paused.user_pause']);
    expect(main()!.textContent!.trim()).toBe('Resume');
  });

  it('scenario_no_recent_value', async () => {
    const state = stateFixture('solarNoData');
    await open('#charge', state);
    expect(banner()).toContain('At 6 A, pause in 5:00: the meter has not sent a recent value.');
    const gone = stateFixture('solarWaiting');
    gone.solar = { ...gone.solar, state: 'no_data', reason: 'input_stale', hold_left_ms: null };
    await send(gone);
    expect(banner()).toContain('Charging paused: the meter has not sent a recent value.');
  });

  it('names another cap that decides', async () => {
    const state = stateFixture('solarHolding');
    state.limits.binding = 'user';
    await open('#charge', state);
    expect(banner()).toContain(en['charge.binding.user']);
  });

  it('follows the sun', async () => {
    const state = stateFixture('solarHolding');
    state.solar = { ...state.solar, state: 'following', hold_left_ms: null };
    await open('#charge', state);
    expect(banner()).toContain('Following the sun: up to 6 A.');
  });

  it('lists the solar cap in the details', async () => {
    await open('#charge', stateFixture('solarHolding'));
    await fireEvent.click(screen.getByRole('button', { name: 'Details' }));
    await settle();
    const term = [...document.querySelectorAll('dt')].find(dt => dt.textContent === 'Solar')!;
    expect(term.nextElementSibling!.textContent).toBe('6 A');
  });
});
