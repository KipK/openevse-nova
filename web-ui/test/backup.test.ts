// @vitest-environment jsdom
// The settings as a file, and back (change m5-config-backup-restore).
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { compare, sections, toFile, type Unit } from '../src/lib/backup';
import { locales, setLang, t } from '../src/lib/i18n.svelte';
import { quantities } from '../src/lib/mqtt';
import { vehicleInputs } from '../src/lib/vehicle';
import { apiError, infoFixture, installFakeApi, json, networkError, stateFixture, type FakeApi, type Json } from './fake';

const session = '0123456789abcdef0123456789abcdef';
const limitPath = '/api/v1/commands/permanent-limit';
const pathOf = (name: string) => name === 'schedule' ? '/api/v1/schedule' : '/api/v1/installer/' + name;
const topics = (names: readonly string[]) => Object.fromEntries(names.map(name => [`${name}_topic`, '']));

/** What the resources answer, live values included. */
function documents(): Record<string, Json> {
  return {
    limits: { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false },
    voltage: { nominal_voltage_mv: 230000 },
    shedding: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 },
    measurements: { ...topics(quantities), grid_power_topic: 'meter/power', use_retained: false, http_inputs: ['grid_voltage'], grid_overrun_delay_s: 15,
      mqtt_state: 'connected', readings: { grid_power: { value_milli: 777777, age_ms: 1 } } },
    vehicle: { ...topics(vehicleInputs), range_unit: 'km', http_inputs: [], mqtt_state: 'connected', readings: { soc: { value_milli: 777777, age_ms: 1 } }, refused: [] },
    solar: { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 60 },
    schedule: { enabled: true, slots: [{ days: 31, start_minute: 1320, end_minute: 360 }], sun_outside: false, goal_wh: null, random_start_min: 0,
      time_zone: { name: 'Europe/Paris', offset_min: 60, summer: null } },
    wake: { wake_vehicle: false, short_charge: false, manual_start: false },
    led: { brightness_pct: 40, rest_brightness_pct: 5, rest_delay_s: 60 },
    'display-text': { display_text: 'controller', off_at_rest: true },
  };
}
/** The same charger as `readUnit` gives it. */
function unit(): Unit {
  const { limits: _, voltage: __, ...settings } = documents();
  for (const name of ['measurements', 'vehicle']) for (const live of ['mqtt_state', 'readings', 'refused']) delete settings[name][live];
  settings['permanent-limit'] = { limit_ma: 16000 };
  return { circuit: { max_current_ma: 32000, phases: 1, nominal_voltage_mv: 230000 }, settings, lost: false };
}
/** A file of that charger, changed. */
function fileOf(change: (file: Json) => void = () => {}): string {
  const file = JSON.parse(toFile(unit()));
  change(file);
  return JSON.stringify(file);
}
const names = (found: ReturnType<typeof compare>) => typeof found === 'string' ? found : found.map(({ name }) => name);

describe('the file', () => {
  it('restores what it was made from, and then changes nothing', () => {
    expect(compare(toFile(unit()), unit())).toEqual([]);
  });

  it('keeps the manual start of the charger when the file lacks it', () => {
    const held = unit();
    held.settings.wake!.manual_start = true;
    const older = fileOf(file => { delete file.wake.manual_start; file.wake.short_charge = true; });
    expect(compare(older, held)).toMatchObject([{ name: 'wake', body: { short_charge: true, manual_start: true } }]);
  });

  it.each([
    ['over HTTP', ['grid_voltage', 'grid_overrun'], ''],
    ['on a topic', ['grid_voltage'], 'meter/over'],
  ])('keeps the overrun signal %s when the file is older than it', (_, http, topic) => {
    const held = unit();
    Object.assign(held.settings.measurements!, { http_inputs: http, grid_overrun_topic: topic, grid_overrun_delay_s: 20 });
    const older = fileOf(file => {
      delete file.measurements.grid_overrun_topic;
      delete file.measurements.grid_overrun_delay_s;
      file.measurements.grid_power_topic = 'meter/other';
    });
    expect(compare(older, held)).toMatchObject([{
      name: 'measurements', fields: [['grid_power_topic', '"meter/power"', '"meter/other"']],
      body: { http_inputs: http, grid_overrun_topic: topic, grid_overrun_delay_s: 20 },
    }]);
  });

  it('clears the signal over HTTP when a file that knows it has none', () => {
    const held = unit();
    held.settings.measurements!.http_inputs = ['grid_voltage', 'grid_overrun'];
    expect(compare(fileOf(), held)).toMatchObject([{ name: 'measurements', body: { http_inputs: ['grid_voltage'] } }]);
  });

  it('lists each field that changes, with the document to send', () => {
    const [change, ...others] = compare(fileOf(file => { file.led.brightness_pct = 80; }), unit()) as Exclude<ReturnType<typeof compare>, string>;
    expect(others).toEqual([]);
    expect(change).toEqual({
      name: 'led', fields: [['brightness_pct', '40', '80']], body: { brightness_pct: 80, rest_brightness_pct: 5, rest_delay_s: 60 },
    });
  });

  it.each([
    ['not JSON', '\u0089PNG'], ['a list', '[]'], ['null', 'null'], ['a number', '1'],
    ['another version', fileOf(file => { file.nova_settings = 2; })],
    ['no version', fileOf(file => { delete file.nova_settings; })],
    ['no circuit', fileOf(file => { delete file.circuit; })],
    ['a section that Nova does not have', fileOf(file => { file.mqtt = { host: 'broker.lan' }; })],
    ...['limits', 'voltage', 'access', 'mode', 'network', 'system', 'input-token', 'rfid', 'controller']
      .map(name => [`the section ${name}`, fileOf(file => { file[name] = {}; })]),
    ['a name that every object has', fileOf(file => { file.toString = {}; })],
    ['a prototype', fileOf().replace('"led":', '"__proto__":{"a":1},"led":')],
    ['a field that Nova does not have', fileOf(file => { file.measurements.host = 'broker.lan'; })],
    ['a section that is not an object', fileOf(file => { file.led = 3; })],
    ['a section that is null', fileOf(file => { file.led = null; })],
  ])('refuses %s', (_, text) => {
    expect(compare(text, unit())).toBe('backup.invalid');
  });

  it.each(['max_current_ma', 'phases', 'nominal_voltage_mv'])('refuses another circuit: %s', field => {
    expect(compare(fileOf(file => { file.circuit[field] = 3; }), unit())).toBe('backup.circuit');
    expect(compare(fileOf(file => { delete file.circuit[field]; }), unit())).toBe('backup.circuit');
  });

  it('keeps what the file does not hold', () => {
    const now = unit();
    now.settings.led.new_option = 7;
    const found = compare(fileOf(file => { file.led.brightness_pct = 80; delete file.schedule; }), now);
    expect(found).toEqual([expect.objectContaining({ name: 'led', body: { ...now.settings.led, brightness_pct: 80 } })]);
  });

  it('sends load shedding first when it is on, last when it is off', () => {
    const others = (file: Json) => { file.measurements.grid_power_topic = 'other'; file.schedule.goal_wh = 5000; };
    expect(names(compare(fileOf(file => { others(file); file.shedding.power_limit_w = 6000; }), unit())))
      .toEqual(['shedding', 'measurements', 'schedule']);
    expect(names(compare(fileOf(file => { others(file); file.shedding.enabled = false; }), unit())))
      .toEqual(['measurements', 'schedule', 'shedding']);
  });

  it('stores the shared delay of load shedding, whatever solar says', () => {
    const found = compare(fileOf(file => { file.shedding.refresh_delay_s = 90; file.solar.refresh_delay_s = 3600; }), unit());
    expect(found).toEqual([
      expect.objectContaining({ name: 'shedding', body: expect.objectContaining({ refresh_delay_s: 90 }) }),
      expect.objectContaining({ name: 'solar', body: expect.objectContaining({ refresh_delay_s: 90 }) }),
    ]);
  });

  it('keeps the delay in use until load shedding is turned off', () => {
    const found = compare(fileOf(file => {
      Object.assign(file.shedding, { enabled: false, refresh_delay_s: 600 });
      Object.assign(file.solar, { hold_s: 60, refresh_delay_s: 600 });
    }), unit());
    expect(found).toEqual([
      expect.objectContaining({ name: 'solar', body: expect.objectContaining({ hold_s: 60, refresh_delay_s: 60 }) }),
      expect.objectContaining({ name: 'shedding', body: expect.objectContaining({ enabled: false, refresh_delay_s: 600 }) }),
    ]);
  });
});

describe('on Firmware', () => {
  let fake: FakeApi;
  let docs: Record<string, Json>;
  let state: Json;
  const advance = vi.advanceTimersByTimeAsync;

  beforeEach(() => {
    vi.useFakeTimers();
    vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
    vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
    setLang('en');
    fake = installFakeApi();
    docs = documents();
    state = stateFixture('charging');
    state.mode = 'off';
    state.warnings = [];
    state.limits.permanent_ma = 16000;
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

  async function settle() {
    for (let i = 0; i < 40; i++) await advance(0);
  }
  /** `on`, scripted before the page starts, wins over these answers. */
  async function start(open: string[] = ['schedule']) {
    history.replaceState(null, '', '#firmware');
    fake.http.byDefault('GET', '/api/v1/state', json(200, state))
      .byDefault('POST', '/api/v1/auth/login', json(200, { token: session }))
      .byDefault('POST', '/api/v1/auth/logout', json(200, {}))
      .byDefault('POST', limitPath, json(200, {}));
    for (const [name, document] of Object.entries(docs)) {
      fake.http.byDefault('GET', pathOf(name), json(200, document));
      if (name in sections) fake.http.byDefault('PUT', pathOf(name), json(200, document));
    }
    render(App);
    await advance(0);
    fake.ws.last.accept();
    fake.ws.last.sendState(state);
    fake.ws.last.sendInfo({ ...infoFixture(), open_pages: open });
    await settle();
  }
  async function unlock() {
    const pin = document.querySelector<HTMLInputElement>('input[type=password]')!;
    pin.value = 'nova123';
    await fireEvent.submit(pin.form!);
    await settle();
  }
  const input = () => document.querySelector<HTMLInputElement>('#backup-file')!;
  async function choose(text: string) {
    Object.defineProperty(input(), 'files', { configurable: true, value: [new File([text], 'nova.json')] });
    await fireEvent.change(input());
    await settle();
  }
  const press = async (key: string) => {
    await fireEvent.click(screen.getByRole('button', { name: t(key) }));
    await settle();
  };
  const restore = () => screen.getByRole<HTMLButtonElement>('button', { name: t('backup.restore') });
  /** The settings written, in order. */
  const writes = () => fake.http.requests.filter(({ method, path }) => method !== 'GET' && !path.includes('/auth/'))
    .map(({ path }) => path.split('/').pop());
  const text = () => input().closest('section')!.textContent;

  async function download() {
    let blob: Blob | undefined;
    let name = '';
    URL.createObjectURL = vi.fn((made: Blob) => { blob = made; return 'blob:nova'; }) as typeof URL.createObjectURL;
    URL.revokeObjectURL = vi.fn();
    vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(function (this: HTMLAnchorElement) { name = this.download; });
    await press('backup.download');
    return { name, text: await blob?.text() };
  }

  it('downloads the settings, and nothing private or live', async () => {
    await start();
    await unlock();
    const before = fake.http.requests.length;
    const { name, text } = await download();
    expect(name).toMatch(new RegExp(`^${infoFixture().hostname}-\\d{4}-\\d\\d-\\d\\d\\.json$`));
    expect(JSON.parse(text!)).toEqual(JSON.parse(toFile(unit())));
    expect(text).not.toContain('777777');
    // Only these resources were read for it: none holds a password, a token, a badge or the broker.
    expect(fake.http.requests.slice(before).map(({ method, path }) => `${method} ${path}`).sort())
      .toEqual(['/api/v1/state', ...Object.keys(documents()).map(pathOf)].map(path => 'GET ' + path).sort());
    expect(writes()).toEqual([]);
  });

  it.each<[string, () => void]>([
    ['a read fails', () => { fake.http.on('GET', pathOf('vehicle'), networkError()); }],
    ['no circuit is set', () => { docs.limits.max_current_ma = null; }],
    ['the phase count is a default', () => { docs.limits.phases_defaulted = true; }],
    ...['installer_config_unreadable', 'mqtt_config_unreadable', 'system_config_unreadable', 'user_settings_lost']
      .map((warning): [string, () => void] => [warning, () => { state.warnings = [warning]; }]),
  ])('makes no file when %s', async (_, arrange) => {
    arrange();
    await start();
    await unlock();
    expect((await download()).text).toBeUndefined();
    expect(text()).toContain(t('system.read_failed'));
  });

  it('asks for the password with every other page open', async () => {
    await start(['schedule', 'solar', 'shedding', 'vehicle', 'network', 'mqtt', 'measurements', 'energy', 'display', 'firmware']);
    expect(input()).toBeNull();
    expect(screen.queryByText(t('backup.download'))).toBeNull();
  });

  it('asks for the password on request when Firmware is open without one', async () => {
    await start(['schedule', 'firmware']);
    expect(document.querySelector('input[type=password]')).toBeNull();
    expect(input()).toBeNull();
    await press('auth.login');
    expect(input()).toBeNull();
    await unlock();
    expect(input()).not.toBeNull();
  });

  it('shows the changes and says that load shedding goes off, and sends nothing', async () => {
    await start();
    await unlock();
    await choose(fileOf(file => {
      file.shedding.enabled = false;
      file.measurements.grid_power_topic = '';
      file.measurements.http_inputs = ['grid_power', 'grid_voltage'];
    }));
    expect(text()).toContain('enabled: true → false');
    expect(text()).toContain('grid_power_topic: "meter/power" → ""');
    expect(text()).toContain(t('backup.shedding_off'));
    expect(writes()).toEqual([]);
  });

  it('shows hostile text as text, and stores nothing of it', async () => {
    await start();
    await unlock();
    await choose(fileOf(file => { file.measurements.grid_power_topic = '<img src=x onerror=alert(1)>'; }));
    expect(text()).toContain('<img src=x onerror=alert(1)>');
    expect(document.querySelector('img[src=x]')).toBeNull();
    expect(JSON.stringify({ ...localStorage, ...sessionStorage })).not.toContain('onerror');
  });

  it('restores in Off, load shedding first, then says what to do', async () => {
    docs.shedding.enabled = false;
    await start();
    await unlock();
    await choose(fileOf(file => {
      file.measurements.grid_power_topic = 'other/power';
      file.schedule.goal_wh = 5000;
      file['permanent-limit'].limit_ma = 10000;
    }));
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['shedding', 'measurements', 'schedule', 'permanent-limit']);
    expect(JSON.parse(fake.http.sent('PUT', pathOf('measurements'))[0].body!)).toEqual({ ...unit().settings.measurements, grid_power_topic: 'other/power' });
    expect(JSON.parse(fake.http.sent('POST', limitPath)[0].body!)).toEqual({ limit_ma: 10000 });
    expect(text()).toContain(t('backup.done'));
    expect(input().value).toBe('');
  });

  it('says when there is nothing to change, and what the file does not hold', async () => {
    await start();
    await unlock();
    expect(text()).toContain(t('backup.without'));
    await choose(fileOf());
    expect(text()).toContain(t('backup.same'));
    expect(screen.queryByRole('button', { name: t('backup.restore') })).toBeNull();
  });

  it('refuses another circuit in both languages', async () => {
    await start();
    await unlock();
    for (const lang of ['en', 'fr'] as const) {
      setLang(lang);
      await choose(fileOf(file => { file.circuit.max_current_ma = 16000; }));
      expect(text()).toContain(locales[lang]!['backup.circuit']);
    }
    expect(writes()).toEqual([]);
  });

  it('waits for Off', async () => {
    state.mode = 'normal';
    await start();
    await unlock();
    await choose(fileOf(file => { file.led.brightness_pct = 80; }));
    await press('backup.restore');
    expect(writes()).toEqual([]);
    expect(text()).toContain(t('backup.off_first'));
    fake.ws.last.sendState({ ...state, mode: 'off' });
    await press('backup.restore');
    expect(writes()).toEqual(['led']);
  });

  it('shows the list again when the charger changed meanwhile', async () => {
    docs.shedding.enabled = false;
    await start();
    await unlock();
    const wanted = fileOf(file => { file.shedding.enabled = false; file.led.brightness_pct = 80; });
    await choose(wanted);
    expect(text()).not.toContain(t('backup.shedding_off'));
    docs.shedding.enabled = true;
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual([]);
    expect(text()).toContain(t('backup.shedding_off'));
    expect(text()).toContain(t('backup.changed'));
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['led', 'shedding']);
  });

  const twoSections = () => fileOf(file => { file.measurements.grid_power_topic = 'car/soc'; file.led.brightness_pct = 80; });

  it('stops when the mode changes', async () => {
    fake.http.on('PUT', pathOf('measurements'), json(200, {}, 500));
    await start();
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['measurements']);
    fake.ws.last.sendState({ ...state, mode: 'normal' });
    await advance(500);
    await settle();
    expect(writes()).toEqual(['measurements']);
    expect(text()).toContain(t('backup.stopped', { page: t('nav.display'), why: t('backup.off_first') }));
  });

  it('does not say that the charger is in Off when the mode changed during the last section', async () => {
    fake.http.on('PUT', pathOf('led'), json(200, {}, 500));
    await start();
    await unlock();
    await choose(fileOf(file => { file.led.brightness_pct = 80; }));
    await fireEvent.click(restore());
    await settle();
    fake.ws.last.sendState({ ...state, mode: 'normal' });
    await advance(500);
    await settle();
    expect(writes()).toEqual(['led']);
    expect(text()).toContain(t('backup.done'));
    expect(text()).not.toMatch(/\bOff\b/);
  });

  it('stops when the charger is lost', async () => {
    fake.http.on('PUT', pathOf('measurements'), json(200, {}, 500));
    await start();
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    fake.ws.last.drop();
    await advance(500);
    await settle();
    expect(writes()).toEqual(['measurements']);
    expect(text()).toContain(t('backup.stopped', { page: t('nav.display'), why: t('auth.not_sent') }));
  });

  it('sends once for two presses', async () => {
    await start();
    await unlock();
    await choose(twoSections());
    const button = restore();
    await Promise.all([fireEvent.click(button), fireEvent.click(button)]);
    await settle();
    expect(writes()).toEqual(['measurements', 'led']);
  });

  it('stops at the permanent limit without the controller', async () => {
    state.link = 'down';
    await start();
    await unlock();
    await choose(fileOf(file => {
      file.led.brightness_pct = 80;
      file['permanent-limit'].limit_ma = 10000;
      file.shedding.enabled = false;
    }));
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['led']);
    expect(text()).toContain(t('backup.stopped', { page: t('limit.title'), why: t('auth.not_sent') }));
  });

  it('forgets the file when locked, before and during a restore', async () => {
    fake.http.on('PUT', pathOf('measurements'), json(200, {}, 500));
    await start(['schedule', 'measurements', 'display']);
    await unlock();
    await choose(twoSections());
    await press('auth.lock');
    expect(writes()).toEqual([]);
    await unlock();
    expect(screen.queryByRole('button', { name: t('backup.restore') })).toBeNull();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    await press('auth.lock');
    await advance(5000);
    await settle();
    await unlock();
    expect(input()).not.toBeNull();
    await advance(5000);
    await settle();
    expect(writes()).toEqual(['measurements']);
  });

  it('stops at a refusal, names the field, and sends the rest once the file is chosen again', async () => {
    fake.http.on('PUT', pathOf('led'), apiError(422, 'invalid_field', { field: 'brightness_pct' }));
    await start();
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['measurements', 'led']);
    expect(text()).toContain(t('backup.stopped', { page: t('nav.display'), why: t('system.save_failed') + ' brightness_pct' }));
    await advance(5000);
    expect(writes()).toHaveLength(2);
    docs.measurements.grid_power_topic = 'car/soc';
    await choose(twoSections());
    expect(text()).toContain('brightness_pct: 40 → 80');
    expect(text()).not.toContain('car/soc');
    expect(writes()).toHaveLength(2);
  });

  it('says that a lost answer is unknown, and sends nothing again', async () => {
    fake.http.on('PUT', pathOf('measurements'), networkError());
    await start();
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    expect(text()).toContain(t('nav.measurements'));
    expect(text()).toContain(t('installer.action_unknown'));
    await advance(30_000);
    expect(writes()).toEqual(['measurements']);
  });

  it('stops when the page is left, also for resources whose page is open', async () => {
    fake.http.on('PUT', pathOf('measurements'), json(200, {}, 500));
    await start(['schedule', 'measurements', 'display']);
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    history.replaceState(null, '', '#settings');
    window.dispatchEvent(new HashChangeEvent('hashchange'));
    await advance(500);
    await settle();
    expect(writes()).toEqual(['measurements']);
  });

  it('stops when the session ends', async () => {
    fake.http.on('PUT', pathOf('measurements'), apiError(401, 'unauthorized'));
    await start(['schedule', 'display']);
    await unlock();
    await choose(twoSections());
    await fireEvent.click(restore());
    await settle();
    expect(writes()).toEqual(['measurements']);
    expect(input()).toBeNull();
  });

  it('says that a read failed, and sends nothing', async () => {
    await start();
    await unlock();
    fake.http.on('GET', pathOf('vehicle'), networkError(), json(200, docs.vehicle), networkError());
    await choose(twoSections());
    expect(text()).toContain(t('system.read_failed'));
    await choose(twoSections());
    await press('backup.restore');
    expect(text()).toContain(t('system.read_failed'));
    expect(writes()).toEqual([]);
  });

  it('refuses the file when the circuit changed after the list', async () => {
    await start();
    await unlock();
    await choose(twoSections());
    docs.limits.max_current_ma = 16000;
    await press('backup.restore');
    expect(text()).toContain(t('backup.circuit'));
    expect(writes()).toEqual([]);
  });

  it('forgets the file when the page is left before confirming', async () => {
    await start();
    await unlock();
    await choose(twoSections());
    for (const hash of ['#settings', '#firmware']) {
      history.replaceState(null, '', hash);
      window.dispatchEvent(new HashChangeEvent('hashchange'));
      await settle();
    }
    expect(input()).not.toBeNull();
    expect(screen.queryByRole('button', { name: t('backup.restore') })).toBeNull();
    expect(writes()).toEqual([]);
  });

  it('forgets the first file when another is chosen', async () => {
    await start();
    await unlock();
    await choose(twoSections());
    await choose('not a settings file');
    expect(text()).toContain(t('backup.invalid'));
    expect(screen.queryByRole('button', { name: t('backup.restore') })).toBeNull();
    expect(writes()).toEqual([]);
  });
});
