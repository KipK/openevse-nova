// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import written from '../../docs/help/en/extra_host_names.md?raw';
import App from '../src/App.svelte';
import { MAX_READ, topics, type Topic } from '../src/lib/help';
import { setLang } from '../src/lib/i18n.svelte';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import { infoFixture, installFakeApi, json, networkError, silence, stateFixture, stream, text, type FakeApi, type Json } from './fake';

const advance = vi.advanceTimersByTimeAsync;
const raw = (topic: Topic, lang: string, ref = 'main') => `https://raw.githubusercontent.com/KipK/openevse-nova/${ref}/docs/help/${lang}/${topic}.md`;
const help = (body: string, last = '[Guide](../../load-shedding.md#quick-setup)') => `# Title\n\n${body}\n\n${last}\n`;
const meters = {
  grid_power_topic: 'meter/power', grid_current_l1_topic: '', grid_current_l2_topic: '', grid_current_l3_topic: '',
  grid_voltage_topic: '', grid_power_limit_topic: '', use_retained: false, http_inputs: [], mqtt_state: 'connected',
  readings: { grid_power: null, grid_voltage: null, grid_current_l1: null, grid_current_l2: null, grid_current_l3: null, grid_power_limit: null,
    battery_power: null, solar_power: null },
};
const sun = { enabled: true, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'car_first', refresh_delay_s: 90 };
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false, accept_commands: false, password_set: false,
  status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
};
const settings = { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 };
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
});

const settle = async () => { for (let i = 0; i < 6; i++) await advance(0); };

/** A page of the installer. `build` null: no `info` message has arrived. */
async function start(hash: string, { build = 'main', phases = 3, state = stateFixture('sheddingActive') }:
  { build?: string | null; phases?: number; state?: Json } = {}) {
  history.replaceState(null, '', hash);
  fake.http.on('GET', '/api/v1/state', json(200, state))
    .on('POST', '/api/v1/auth/login', json(200, { token: '0123456789abcdef0123456789abcdef' }))
    .on('GET', '/api/v1/installer/measurements', json(200, meters))
    .on('GET', '/api/v1/installer/mqtt', json(200, mqtt))
    .on('GET', '/api/v1/installer/shedding', json(200, settings))
    .on('GET', '/api/v1/installer/solar', json(200, sun))
    .on('GET', '/api/v1/installer/host-names', json(200, { extra_host_names: [] }))
    .on('GET', '/api/v1/installer/system', json(200, { hostname: 'nova', wifi_ssid: 'home', wifi_psk_set: true, sntp_server: 'pool.ntp.org' }))
    .on('GET', '/api/v1/installer/rfid', json(200, {
      required: true, remote_start: false, reader_ok: true, record_ok: true, badges: ['Anna'], scan: { waiting: false, left_s: null, result: null },
    }))
    .on('GET', '/api/v1/installer/wake', json(200, { wake_vehicle: false, short_charge: false, manual_start: false }))
    .on('GET', '/api/v1/installer/vehicle', json(200, {
      soc_topic: '', range_topic: '', range_unit: 'km', charge_time_left_topic: '', charge_limit_topic: '', http_inputs: [],
      mqtt_state: 'connected', readings: { soc: null, range: null, charge_time_left: null, charge_limit: null }, refused: [],
    }));
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(state);
  if (build !== null) fake.ws.last.sendInfo({ ...infoFixture(), build, phases });
  // An open page waits for `info`: a session kept by the tab needs none.
  else expect(sessionStorage.getItem('nova.session')).toBeTruthy();
  await settle();
  const pin = document.querySelector<HTMLInputElement>('input[type=password]');
  if (pin) {
    pin.value = 'nova123';
    await fireEvent.submit(pin.form!);
    await settle();
  }
}

async function go(hash: string) {
  history.replaceState(null, '', hash);
  window.dispatchEvent(new HashChangeEvent('hashchange'));
  await settle();
}

const helpButtons = () => [...document.querySelectorAll<HTMLButtonElement>('main button[aria-haspopup=dialog].help')];
const button = (name: string) => helpButtons().find(b => b.getAttribute('aria-label') === name)!;
const dialog = () => document.querySelector<HTMLDialogElement>('dialog[open]')!;
const shown = () => dialog().querySelector('.text')!.textContent!.replace(/\s+/g, ' ').trim();
const open = async (name = 'Help: Grid power') => { await fireEvent.click(button(name)); await settle(); };
const close = async () => { dialog().close(); await settle(); };
const foreign = () => fake.http.requests.filter(r => r.path.startsWith('https:'));
const nova = () => fake.http.requests.filter(r => !r.path.startsWith('https:'));
const online = () => document.querySelector('.connection')!.textContent;

const pages: Record<string, [string, Topic][]> = {
  '#measurements': [
    ['Help: Measurements', 'measurements'], ['Help: Grid power', 'grid_power'], ['Help: Voltage', 'grid_voltage'],
    ['Help: Grid current L1', 'grid_current'], ['Help: Grid current L2', 'grid_current'], ['Help: Grid current L3', 'grid_current'],
    ['Help: Power limit received', 'grid_power_limit'], ['Help: Use retained values', 'use_retained'],
    ['Help: Battery power', 'battery_power'], ['Help: Solar power for the car', 'solar_power'], ['Help: Limit exceeded signal', 'grid_overrun'],
  ],
  '#mqtt': [['Help: Enable MQTT', 'mqtt'], ['Help: Home Assistant', 'home_assistant']],
  '#shedding': [
    ['Help: Enable load shedding', 'shedding'], ['Help: Power limit (W or VA)', 'power_limit'],
    ['Help: Current limit per phase (A)', 'current_limit'], ['Help: Meter value is too old after (seconds)', 'refresh_delay'],
    ['Help: When meter values stop arriving', 'fallback'], ['Help: Wait before raising the current (seconds)', 'rise_filter'],
  ],
  '#solar': [
    ['Help: Enable solar charging', 'solar'], ['Help: What Nova follows', 'solar_reference'], ['Help: Home battery', 'home_battery'],
    ['Help: Accepted grid power (W or VA)', 'accepted_grid_power'], ['Help: Keep charging when the sun drops (seconds)', 'solar_hold'],
    ['Help: Meter value is too old after (seconds)', 'refresh_delay'],
  ],
  '#vehicle': [['Help: Wake the car', 'wake'], ['Help: Short charge at plug-in', 'wake'], ['Help: Manual start', 'wake'], ['Help: Vehicle', 'vehicle']],
  '#network': [['Help: Extra host names', 'extra_host_names']],
  '#schedule': [['Help: Schedule charging', 'schedule'], ['Help: Stop at a goal', 'goal'], ['Help: Time zone', 'time_zone']],
  '#access': [['Help: Badges', 'badge'], ['Help: HTTP token', 'input_token']],
  '#status': [['Help: Controller firmware', 'old_controller']],
  '#update': [['Help: Online update', 'update']],
  '#settings': [['Help: Language', 'language']],
  '#charge': [['Help: This charge', 'session_limit'], ['Help: Boost', 'boost']],
};

describe('the "?" buttons', () => {
  it('stand beside their settings, each reads its own text, and together they use every topic', async () => {
    const used = Object.values(pages).flat();
    expect([...new Set(used.map(([, topic]) => topic))].sort()).toEqual([...topics].sort());
    for (const [, topic] of used) fake.http.on('GET', raw(topic, 'en'), text(200, help(`About ${topic}.`)));
    fake.http.on('GET', '/api/v1/schedule', json(200, {
      enabled: true, slots: [{ days: 127, start_minute: 1320, end_minute: 360 }], sun_outside: false, goal_wh: 15000, random_start_min: 0, time_zone: null,
    }));
    // Mode Solar offers Boost, which has its own "?".
    await start('#measurements', { state: { ...stateFixture('sheddingActive'), mode: 'solar' } });
    // An old controller has its "?" on Charger status.
    const info = infoFixture();
    info.controller.firmware = '7.1.3';
    fake.ws.last.sendInfo({ ...info, build: 'main', phases: 3 });
    for (const [hash, table] of Object.entries(pages)) {
      await go(hash);
      if (hash === '#charge') {
        await fireEvent.click(screen.getByRole('button', { name: 'This charge' }));
        await fireEvent.click(screen.getByRole('button', { name: 'Boost' }));
        await settle();
      }
      expect(helpButtons().map(b => b.getAttribute('aria-label')).sort(), hash).toEqual(table.map(([name]) => name).sort());
      const ids = new Set<string>();
      for (const [name, topic] of table) {
        const before = foreign().length;
        await open(name);
        expect(foreign().slice(before).map(r => r.path), name).toEqual([raw(topic, 'en')]);
        expect(shown(), name).toContain(`About ${topic}.`);
        const id = dialog().getAttribute('aria-labelledby')!;
        expect(document.getElementById(id)!.textContent, name).toBe(name.slice('Help: '.length));
        ids.add(id);
        await close();
      }
      // The three current rows share a text, never a window.
      expect(ids.size, hash).toBe(table.length);
    }
  });

  it('names the single current row of a one-phase unit', async () => {
    fake.http.on('GET', raw('grid_current', 'en'), text(200, help('Current.')));
    await start('#measurements', { phases: 1 });
    await open('Help: Current of the phase the charger is on');
    expect(shown()).toContain('Current.');
  });

  it('are absent from the setup steps', async () => {
    const state = stateFixture('charging');
    state.installer = { ...state.installer, pin_status: 'unclaimed', commissioned: false };
    await start('#measurements', { state });
    expect(document.querySelector('.provisioning')).not.toBeNull();
    expect(helpButtons()).toEqual([]);
  });
});

describe('the help window', () => {
  it('scenario_help: the French text of the limit of this charge', async () => {
    setLang('fr');
    fake.http.on('GET', raw('session_limit', 'fr'), text(200, help('Ce qui compte.')));
    await start('#charge');
    await fireEvent.click(screen.getByRole('button', { name: 'Cette charge' }));
    await open('Aide : Cette charge');
    expect(shown()).toContain('Ce qui compte.');
  });

  it('Help for a proxy: says what to type for an https address, links to the guide and keeps the unsaved edit', async () => {
    fake.http.on('GET', raw('extra_host_names', 'en'), text(200, written));
    await start('#network');
    const names = screen.getByLabelText<HTMLTextAreaElement>('Extra host names');
    await fireEvent.input(names, { target: { value: 'typed.example.org' } });
    await open('Help: Extra host names');
    expect(shown()).toContain('nova.example.org, without "https"');
    expect(dialog().querySelector('a')!.getAttribute('href')).toBe('https://github.com/KipK/openevse-nova/blob/main/docs/en/https-access.md#set-up-nova');
    await close();
    expect(names.value).toBe('typed.example.org');
    // The warning stays in the page, without the window.
    expect(screen.getByText(/Only add names you control\. A site/)).toBeTruthy();
  });

  it('Help of a setting: the French text of that topic, titled with the setting', async () => {
    setLang('fr');
    fake.http.on('GET', raw('grid_power', 'fr'), text(200, help('La **maison** entière.\n\n- un\n- deux', '[Guide complet](../../a/b.md#réglage)')));
    await start('#measurements');
    await open('Aide : Puissance réseau');
    expect(dialog().querySelector('h2')!.textContent).toBe('Puissance réseau');
    expect([...dialog().querySelectorAll('li')].map(li => li.textContent)).toEqual(['un', 'deux']);
    expect(dialog().querySelector('strong')!.textContent).toBe('maison');
    expect(dialog().querySelector('p')!.textContent).toBe('La maison entière.');
    expect(dialog().querySelector('[lang]')!.getAttribute('lang')).toBe('fr');
    const anchor = dialog().querySelector('a')!;
    expect(anchor.textContent).toBe('Guide complet');
    expect(anchor.getAttribute('href')).toBe('https://github.com/KipK/openevse-nova/blob/main/docs/a/b.md#réglage');
    expect([anchor.target, anchor.rel]).toEqual(['_blank', 'noopener']);
    expect(shown()).toContain(fr['help.source']);
    expect(shown()).not.toContain('Title');
  });

  it('Code in a help text shows as characters', async () => {
    const hostile = '<img src=x onerror="alert(1)"> [x](javascript:alert(1))';
    fake.http.on('GET', raw('grid_power', 'en'), text(200, help(`${hostile}\n\n- <script>alert(2)</script>`)));
    await start('#measurements');
    await open();
    expect(dialog().querySelector('p')!.textContent).toBe(hostile);
    expect(dialog().querySelector('li')!.textContent).toBe('<script>alert(2)</script>');
    expect(dialog().querySelectorAll('img, script, iframe')).toHaveLength(0);
    expect(dialog().querySelectorAll('a')).toHaveLength(1);
  });

  it.each([
    ['Published version', 'v0.1.0', 'v0.1.0'], ['Development build', '1a2b3c4', 'main'], ['Dirty build', '1a2b3c4-dirty', 'main'],
    ['Dirty tag', 'v0.1.0-dirty', 'main'], ['No info yet', null, 'main'],
  ])('%s', async (_, build, ref) => {
    fake.http.on('GET', raw('grid_power', 'en', ref), text(200, help('Body.')));
    if (build === null) sessionStorage.setItem('nova.session', '0123456789abcdef0123456789abcdef');
    await start('#measurements', { build });
    await open();
    expect(foreign().map(r => r.path)).toEqual([raw('grid_power', 'en', ref)]);
    expect(dialog().querySelector('a')!.getAttribute('href')).toBe(`https://github.com/KipK/openevse-nova/blob/${ref}/docs/load-shedding.md#quick-setup`);
  });

  it('Tag not published: the failure text, and no request for main', async () => {
    setLang('fr');
    fake.http.on('GET', raw('grid_power', 'fr', 'v0.1.0'), text(404, '404: Not Found'))
      .on('GET', raw('grid_power', 'en', 'v0.1.0'), text(404, '404: Not Found'));
    await start('#measurements', { build: 'v0.1.0' });
    await open('Aide : Puissance réseau');
    expect(shown()).toBe(`${fr['help.failed']} ${fr['help.source']}`);
    expect(foreign().map(r => r.path)).toEqual([raw('grid_power', 'fr', 'v0.1.0'), raw('grid_power', 'en', 'v0.1.0')]);
  });

  it('Translation not written yet: the English text, marked as English', async () => {
    setLang('fr');
    fake.http.on('GET', raw('grid_power', 'fr'), text(404, '404: Not Found'))
      .on('GET', raw('grid_power', 'en'), text(200, help('English body.')));
    await start('#measurements');
    await open('Aide : Puissance réseau');
    const region = dialog().querySelector('[aria-live=polite]')!;
    expect(region.querySelector('[lang=en]')!.textContent).toContain('English body.');
    expect(shown()).toContain(fr['help.source']);
  });

  /** What must hold after any failure (INV3). */
  async function failedAndUntouched(requests = 1) {
    const before = nova().length;
    expect(shown()).toBe(`${en['help.failed']} ${en['help.source']}`);
    expect(dialog().querySelector('a')).toBeNull();
    expect(foreign()).toHaveLength(requests);
    expect(online()).toBe(en['charge.online']);
    await close();
    expect(nova()).toHaveLength(before);
    expect(document.querySelector<HTMLInputElement>('#measurement-grid_power-topic')!.value).toBe('typed/topic');
  }
  const openTyped = async (...replies: Parameters<FakeApi['http']['on']>[2][]) => {
    fake.http.on('GET', raw('grid_power', 'en'), ...replies);
    await start('#measurements');
    await fireEvent.input(document.querySelector('#measurement-grid_power-topic')!, { target: { value: 'typed/topic' } });
    await open();
  };

  it('No Internet', async () => {
    await openTyped(networkError());
    await failedAndUntouched();
  });

  it('No answer: dropped after 10 s', async () => {
    await openTyped(silence());
    await advance(9990);
    expect(shown()).toContain(en['app.loading']);
    await advance(10);
    await settle();
    expect(foreign()[0]!.aborted).toBe(true);
    await failedAndUntouched();
  });

  it('No answer: a body that never comes counts in the same 10 s', async () => {
    await openTyped(stream(''));
    await advance(10_000);
    await settle();
    expect(foreign()[0]!.aborted).toBe(true);
    await failedAndUntouched();
  });

  it('keeps the 10 s for the English fallback too', async () => {
    setLang('fr');
    fake.http.on('GET', raw('grid_power', 'fr'), text(404, 'no', 6000)).on('GET', raw('grid_power', 'en'), silence());
    await start('#measurements');
    await open('Aide : Puissance réseau');
    await advance(6000);
    await settle();
    expect(foreign()).toHaveLength(2);
    await advance(4000);
    await settle();
    expect(shown()).toContain(fr['help.failed']);
  });

  it('Login page instead of the help', async () => {
    await openTyped(text(200, '<!DOCTYPE html><title>Sign in</title><p>Portal</p>'));
    expect(dialog().textContent).not.toContain('Portal');
    await failedAndUntouched();
  });

  it('does not turn to English after a French answer that is not a help text', async () => {
    setLang('fr');
    fake.http.on('GET', raw('grid_power', 'fr'), text(200, '<!DOCTYPE html><p>Portail</p>'))
      .on('GET', raw('grid_power', 'en'), text(200, help('English body.')));
    await start('#measurements');
    await open('Aide : Puissance réseau');
    expect(shown()).toBe(`${fr['help.failed']} ${fr['help.source']}`);
    expect(foreign().map(r => r.path)).toEqual([raw('grid_power', 'fr')]);
  });

  it('Guide link to another place', async () => {
    await openTyped(text(200, help('Body.', '[g](https://example.com/x.md#y)')));
    expect(dialog().textContent).not.toContain('Body.');
    await failedAndUntouched();
  });

  it('Endless answer: the reading stops', async () => {
    await openTyped(stream('a'.repeat(1000)));
    expect(foreign()[0]!.aborted).toBe(true);
    expect(foreign()[0]!.taken).toBeLessThanOrEqual(MAX_READ + 1000);
    await failedAndUntouched();
  });

  it.each([[MAX_READ, true], [MAX_READ + 1, false]])('reads a text of %i characters: %s', async (length, accepted) => {
    const body = 'é'.repeat(length - help('').length);
    fake.http.on('GET', raw('grid_power', 'en'), text(200, help(body)));
    await start('#measurements');
    await open();
    expect(shown().includes(body)).toBe(accepted);
    expect(shown().includes(en['help.failed'])).toBe(!accepted);
  });

  it('tries again when opened again', async () => {
    await openTyped(networkError(), text(200, help('Second try.')));
    expect(shown()).toContain(en['help.failed']);
    await close();
    await open();
    expect(shown()).toContain('Second try.');
    expect(foreign()).toHaveLength(2);
  });

  it('Window closed early: the request is dropped, and a late text is shown nowhere', async () => {
    fake.http.on('GET', raw('grid_power', 'en'), text(200, help('Late body.'), 2000));
    await start('#measurements');
    await open();
    await close();
    expect(foreign()[0]!.aborted).toBe(true);
    await advance(3000);
    expect(document.body.textContent).not.toContain('Late body.');
    expect(document.body.textContent).not.toContain(en['help.failed']);
  });

  it('does not read again when Nova sends its info while the window is open', async () => {
    fake.http.on('GET', raw('grid_power', 'en'), text(200, help('Body.')));
    await start('#measurements');
    await open();
    fake.ws.last.sendInfo({ ...infoFixture(), build: 'main' });
    await settle();
    expect(foreign()).toHaveLength(1);
    expect(shown()).toContain('Body.');
  });

  it('Installer session open: GitHub gets no header at all', async () => {
    fake.http.on('GET', raw('grid_power', 'en'), text(200, help('Body.')));
    await start('#measurements');
    expect(nova().some(r => r.headers.authorization?.startsWith('Bearer '))).toBe(true);
    await open();
    expect(foreign().map(r => [r.method, r.headers, r.body, r.credentials, r.referrerPolicy])).toEqual([['GET', {}, null, 'omit', 'no-referrer']]);
  });

  it('Slow help text: a request to Nova is sent at once', async () => {
    fake.http.on('GET', raw('grid_power', 'en'), silence());
    await start('#measurements');
    await open();
    const reads = () => fake.http.sent('GET', '/api/v1/installer/measurements').length;
    const before = reads();
    fake.ws.last.sendState(stateFixture('sheddingActive'));
    await advance(5000);
    await settle();
    expect(reads()).toBe(before + 1);
    expect(shown()).toContain(en['app.loading']);
  });
});

describe('the short lines', () => {
  const lines = [
    'measurements.intro', 'measurements.hint.grid_power', 'measurements.hint.grid_voltage', 'measurements.hint.grid_current',
    'measurements.hint.grid_power_limit', 'mqtt.use_retained_hint', 'mqtt.client_id_hint', 'shedding.enabled_hint', 'shedding.limits_hint',
    'shedding.power_limit_w_hint', 'shedding.current_limit_a_hint', 'shedding.current_limit_a_hint_single',
    'shedding.refresh_delay_s_hint', 'shedding.fallback_hint', 'shedding.rise_filter_s_hint',
  ] as const;

  it.each([['en', en], ['fr', fr]] as const)('are at most 90 characters, and the labels never say W/VA (%s)', (_, messages) => {
    for (const key of lines) expect(messages[key].length, key).toBeLessThanOrEqual(90);
    for (const [key, value] of Object.entries(messages)) expect(value, key).not.toContain('W/VA');
  });

  const described = (id: string) => document.getElementById(document.getElementById(id)!.getAttribute('aria-describedby')!.split(' ')[0]!)!.textContent;

  it.each([
    ['en', {
      power: [/W or VA \(not kW\)/, /car included/i, /Positive = taken from the grid/], current: [/In A, car included/],
      voltage: [/Optional, in V/, /What the charger receives, for example 230 or 240, not 120 or 400/],
      received: [/^Optional/, /a topic, not a number/, /W or VA/, /retained message/], retained: [/Leave off, even with a received limit/],
      powerLimit: [/car included/, /9 kVA: 9000/], three: [/Car included/, /3 × 25 A main breaker: 25/],
      delay: [/90 for 30 s/], wait: [/Keep 60: shorter, the house can go over the limit/], fallback: [/If in doubt, pause/],
    }],
    ['fr', {
      power: [/W ou VA \(pas en kW\)/, /voiture comprise/i, /Positif = pris au réseau/], current: [/En A, voiture comprise/],
      voltage: [/Facultatif, en V/, /reçoit la borne, par exemple 230 ou 240, pas 120 ni 400/],
      received: [/^Facultatif/, /un topic, pas un nombre/, /W ou VA/, /message retenu/], retained: [/Laissez décoché, même avec une limite reçue/],
      powerLimit: [/voiture comprise/, /9 kVA : 9000/], three: [/Voiture comprise/, /3 × 25 A : 25/],
      delay: [/90 pour 30 s/], wait: [/Gardez 60 : plus court, la maison peut dépasser la limite/], fallback: [/Dans le doute, la pause/],
    }],
  ] as const)('say what to type without the help (%s)', async (lang, want) => {
    setLang(lang);
    const all = (value: string | null, patterns: readonly RegExp[]) => patterns.forEach(pattern => expect(value).toMatch(pattern));
    await start('#measurements');
    all(described('measurement-grid_power-topic'), want.power);
    all(described('measurement-grid_current_l1-source'), want.current);
    all(described('measurement-grid_voltage-source'), want.voltage);
    all(described('measurement-grid_power_limit-source'), want.received);
    all(document.getElementById('measurement-retained-hint')!.textContent, want.retained);
    await go('#shedding');
    all(described('shedding-power_limit_w'), want.powerLimit);
    all(described('shedding-current_limit_a'), want.three);
    all(described('shedding-refresh_delay_s'), want.delay);
    all(described('shedding-rise_filter_s'), want.wait);
    all(described('shedding-fallback'), want.fallback);
    expect(foreign()).toEqual([]);
  });

  it.each([
    ['en', [/only amps/, /45 A main breaker: 45/]], ['fr', [/que des ampères/, /45 A : 45/]],
  ] as const)('say on one phase that the current limit is for a meter in amps (%s)', async (lang, patterns) => {
    setLang(lang);
    await start('#shedding', { phases: 1 });
    for (const pattern of patterns) expect(described('shedding-current_limit_a')).toMatch(pattern);
  });

  it('Meter in VA: the field says W or VA, the power in use stays in W', async () => {
    await start('#shedding');
    expect(screen.getByLabelText('Power limit (W or VA)')).toBeTruthy();
    const inUse = [...document.querySelectorAll('dt')].find(dt => dt.textContent === en['shedding.power_in_use'])!;
    expect(inUse.nextElementSibling!.textContent).toMatch(/\d W$/);
  });
});
