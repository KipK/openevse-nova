// The settings of the controller: the rows of Electrical installation, Safety, Energy counter and Firmware, their
// confirmation, their messages and the restart of the controller.
import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { setLang } from '../src/lib/i18n.svelte';
import { answerFixture, apiError, infoFixture, installFakeApi, json, networkError, stateFixture, type FakeApi, type Json,
  type Reply } from './fake';

const root = '/api/v1/installer/';
const controller = root + 'controller';
const restart = controller + '/restart';
const advance = vi.advanceTimersByTimeAsync;
const token = '0123456789abcdef0123456789abcdef';
let fake: FakeApi;

/** The contract's version 9 controller, with the given settings replaced. */
const settings = (patch: Record<string, Json> = {}) => {
  const all = answerFixture(controller);
  for (const [name, value] of Object.entries(patch)) all[name] = { ...all[name], ...value };
  return all;
};

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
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

const settle = async () => { for (let i = 0; i < 8; i++) await advance(0); };
const main = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
const has = (value: string) => main().includes(value);
const button = (name: string) => screen.getByRole<HTMLButtonElement>('button', { name });
const box = (name: string) => screen.getByRole<HTMLInputElement>('checkbox', { name });
const group = (name: string) => screen.getByRole('group', { name });
const puts = (path = controller) => fake.http.sent('PUT', path).map(r => JSON.parse(r.body!));
async function click(element: Element) {
  await fireEvent.click(element);
  await settle();
}

interface Start {
  page: 'electrical' | 'safety' | 'energy' | 'display' | 'firmware' | 'access';
  doc?: Json;
  state?: Record<string, Json>;
  limits?: Record<string, Json>;
  info?: Record<string, Json>;
  open?: string[];
  session?: boolean;
  /** Scripted before the defaults: the first rule of a route wins. */
  script?: (http: FakeApi['http']) => void;
}

let live: Json;
async function start({ page, doc = settings(), state = {}, limits = {}, info = {}, open = [], session = true, script }: Start) {
  const base = stateFixture('charging');
  live = { ...base, vehicle_connected: false, ...state, limits: { ...base.limits, installer_max_ma: 32000, ...limits } };
  script?.(fake.http);
  fake.http.on('GET', '/api/v1/state', json(200, live))
    .on('GET', controller, json(200, doc))
    .on('GET', controller + '/calibration', json(200, answerFixture(controller + '/calibration')))
    .on('GET', controller + '/display', json(200, answerFixture(controller + '/display')))
    .on('GET', root + 'led', json(200, { brightness_pct: 40, rest_brightness_pct: 5, rest_delay_s: 60 }))
    .on('GET', root + 'display-text', json(200, { display_text: 'controller', off_at_rest: true }))
    .on('GET', root + 'limits', json(200, { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false }))
    .on('GET', root + 'voltage', json(200, { nominal_voltage_mv: 230000 }))
    .on('GET', root + 'host-names', json(200, { extra_host_names: [] }))
    .on('GET', root + 'energy', json(200, { total_wh: 1000, import_allowed: false, controller_total_wh: null, import_wh: null }));
  if (session) sessionStorage.setItem('nova.session', token);
  history.replaceState(null, '', '#' + page);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  fake.ws.last.sendState(live);
  fake.ws.last.sendInfo({ ...infoFixture(), open_pages: open, phases: 1, ...info });
  await settle();
  return live;
}

const answer = (path: string, ...replies: Reply[]) => (http: FakeApi['http']) => { http.on('PUT', path, ...replies); };

const slider = (name: string) => screen.getByRole<HTMLInputElement>('slider', { name });
const shownAt = (name: string) => slider(name).getAttribute('aria-valuetext');
const slide = (name: string, position: number) => fireEvent.input(slider(name), { target: { value: String(position) } });

// The cable detection.

it('turns the cable detection on without confirmation and shows it on only once read back', async () => {
  await start({ page: 'electrical', script: answer(controller, { ...json(200, settings({ cable_detection: { value: true } })), delayMs: 1000 } as Reply) });
  expect(has('Turn it on for a socket with a removable cable. With an attached cable, the charger may refuse to charge.')).toBe(true);
  await click(box('Cable detection'));
  expect(box('Cable detection').checked).toBe(false);
  expect(puts()).toEqual([{ cable_detection: true }]);
  await advance(1000);
  await settle();
  expect(box('Cable detection').checked).toBe(true);
});

it('asks to unplug and to confirm before the cable detection is turned off', async () => {
  await start({ page: 'electrical', doc: settings({ cable_detection: { value: true } }), script: answer(controller, json(200, settings())) });
  await click(box('Cable detection'));
  const block = group('Cable detection').textContent;
  expect(block).toContain('Unplug the vehicle first.');
  expect(block).toContain('A cable rated below the charger’s current is no longer protected.');
  expect(puts()).toEqual([]);
  await click(button('Cancel'));
  expect(box('Cable detection').checked).toBe(true);
  await click(box('Cable detection'));
  await click(button('Turn off'));
  expect(puts()).toEqual([{ cable_detection: false, confirm: 'cable_detection' }]);
  expect(box('Cable detection').checked).toBe(false);
});

it('shows a setting that cannot be changed without a control, and one the controller lacks as not available', async () => {
  await start({ page: 'electrical', doc: settings({
    cable_detection: { value: true, changeable: false }, max_current_ma: { value: null, changeable: false },
    service_level: { value: null, changeable: false }, hardware_max_current_ma: { value: null, changeable: false },
  }) });
  expect(screen.queryByRole('checkbox', { name: 'Cable detection' })).toBeNull();
  expect(has('Cable detection : On')).toBe(true);
  expect(has('This charger cannot change this setting.')).toBe(true);
  expect(has('Voltage level : Not available on this charger')).toBe(true);
  expect(screen.queryByRole('slider', { name: 'Hardware maximum' })).toBeNull();
  expect(screen.queryByRole('slider', { name: 'Controller maximum' })).toBeNull();
});

it('disables every control while a vehicle is plugged in', async () => {
  await start({ page: 'electrical', state: { vehicle_connected: true } });
  expect(has('Unplug the vehicle first.')).toBe(true);
  expect(box('Cable detection').disabled).toBe(true);
  expect(slider('Controller maximum').disabled).toBe(true);
});

it.each([
  ['refused', apiError(409, 'command_refused'), 'normal', 'The controller refused. Check the value shown.'],
  ['unknown', apiError(504, 'outcome_unknown'), 'normal', 'The reply was lost.'],
  ['not ready in Off', apiError(409, 'controller_state_unknown'), 'off', 'Leave the Off mode, wait until the charger is ready and try again.'],
  ['vehicle', apiError(409, 'vehicle_connected'), 'normal', 'Unplug the vehicle first.'],
])('says why the cable detection did not change: %s', async (_, reply, mode, message) => {
  await start({ page: 'electrical', state: { mode }, script: answer(controller, reply) });
  await click(box('Cable detection'));
  expect(has(message)).toBe(true);
  expect(box('Cable detection').checked).toBe(false);
  expect(fake.http.sent('GET', controller)).toHaveLength(2);
});

// The maximums and the level.

it('saves the controller maximum in mA', async () => {
  await start({ page: 'electrical', script: answer(controller, json(200, settings({ max_current_ma: { value: 24000 } }))) });
  expect(button('Save – Controller maximum').disabled).toBe(true);
  await slide('Controller maximum', 24 - 6);
  await click(button('Save – Controller maximum'));
  expect(puts()).toEqual([{ max_current_ma: 24000 }]);
  expect(has('The controller limits the charge to 24 A.')).toBe(true);
});

it.each([
  [24000, 32000, 'normal', 'The controller limits the charge to 24 A.'],
  [32000, 16000, 'normal', 'After a restart, the controller may use up to 32 A, until Nova sets the current.'],
  [40000, 32000, 'off', 'Lower this maximum before leaving Off.'],
])('says what a controller maximum of %i mA means under an installer maximum of %i mA', async (value, installer, mode, message) => {
  await start({ page: 'electrical', doc: settings({ max_current_ma: { value } }), state: { mode }, limits: { installer_max_ma: installer } });
  expect(has(message)).toBe(true);
});

// scenario_controller_slider: up to the lower of the installer maximum and the hardware maximum.
it.each([[32000, 80000, 2, 32], [40000, 32000, 2, 32], [16500, 80000, 2, 16], [80000, 80000, 2, 80], [32000, null, 1, 24]])(
  'bounds the controller maximum under an installer maximum of %i mA and a hardware maximum of %s mA at level %i', async (installer, hardware, level, top) => {
    await start({ page: 'electrical', limits: { installer_max_ma: installer },
      doc: settings({ max_current_ma: { value: 10000 }, hardware_max_current_ma: { value: hardware, changeable: false }, service_level: { value: level } }) });
    expect(slider('Controller maximum').max).toBe(String(top - 6));
  });

// scenario_circuit_slider: the circuit up to what the hardware takes, 80 A while it was never set.
it.each([[32000, 2, 32], [80000, 2, 80], [null, 1, 24]])(
  'bounds the circuit by a hardware maximum of %s mA at level %i', async (hardware, level, top) => {
    await start({ page: 'electrical',
      doc: settings({ hardware_max_current_ma: { value: hardware, changeable: hardware === 80000 }, service_level: { value: level } }) });
    expect(slider('Maximum current of the circuit').max).toBe(String(top - 6));
    expect(fake.http.sent('GET', controller)).toHaveLength(1);
  });

// scenario_controller_above
it('offers its bound for a controller maximum above it, and sends nothing before Save', async () => {
  await start({ page: 'electrical', limits: { installer_max_ma: 16000 }, script: answer(controller, json(200, settings({ max_current_ma: { value: 16000 } }))) });
  expect(shownAt('Controller maximum')).toBe('16 A');
  expect(screen.getByText('The controller is still at 32 A.').closest('[data-notice]')?.textContent).toContain('Save to lower it to 16 A.');
  expect(button('Increase: Controller maximum').disabled).toBe(true);
  expect(puts()).toEqual([]);
  await click(button('Save – Controller maximum'));
  expect(puts()).toEqual([{ max_current_ma: 16000 }]);
  expect(has('The controller is still at 32 A.')).toBe(false);
  expect(button('Save – Controller maximum').disabled).toBe(true);
});

it('offers the hardware maximum only when it can be set, and confirms it', async () => {
  await start({ page: 'electrical', script: answer(controller, json(200, settings({ hardware_max_current_ma: { value: 32000, changeable: false } }))) });
  // scenario_hardware_slider: from the installer maximum to 79 A, and nothing to save before it is moved.
  const save = button('Save – Hardware maximum');
  expect([shownAt('Hardware maximum'), slider('Hardware maximum').max]).toEqual(['32 A', String(79 - 32)]);
  expect(save.disabled).toBe(true);
  expect(has('Never set. Choose the rating of the charger itself, not of the circuit.')).toBe(true);
  await slide('Hardware maximum', 1);
  await slide('Hardware maximum', 0);
  await click(save);
  expect(group('Hardware maximum').textContent).toContain(
    '32 A for the charger’s hardware. It can never be changed again.');
  expect(puts()).toEqual([]);
  await click(within(group('Hardware maximum')).getByRole('button', { name: /^Save/ }));
  expect(puts()).toEqual([{ hardware_max_current_ma: 32000, confirm: 'hardware_max_current_ma' }]);
  expect(screen.queryByRole('slider', { name: 'Hardware maximum' })).toBeNull();
  expect(has('Hardware maximum : 32 A')).toBe(true);
});

it('asks for the Off mode before the level', async () => {
  await start({ page: 'electrical' });
  expect(screen.queryByLabelText('Voltage level')).toBeNull();
  expect(has('To change it, choose the Off mode first.')).toBe(true);
});

it('saves the level in Off, and names the timer of the charger when Nova cannot tell the state', async () => {
  await start({ page: 'electrical', state: { mode: 'off' }, script: answer(controller, apiError(409, 'controller_state_unknown')) });
  const select = screen.getByLabelText<HTMLSelectElement>('Voltage level');
  expect(select.value).toBe('2');
  await fireEvent.change(select, { target: { value: '1' } });
  await click(within(select.parentElement!).getByRole('button', { name: /^Save/ }));
  expect(puts()).toEqual([{ service_level: 1 }]);
  expect(has('Clear the timer set on the charger’s own screen, if there is one, and try again.')).toBe(true);
});

// Safety: the sentences of D5, in both languages.

const sentences: [string, string, string, string, string][] = [
  ['gfi_self_test', 'GFCI self-test', 'Test du différentiel',
    'Turn it off only if the circuit has its own GFCI. Then restart the controller before the next charge.',
    'Ne le désactivez que si le circuit a son propre différentiel. Redémarrez ensuite le contrôleur avant la prochaine charge.'],
  ['diode', 'Diode check', '', 'The charger no longer makes sure that a real vehicle is at the end of the cable.',
    'La borne ne vérifie plus qu’un vrai véhicule est au bout du câble.'],
  ['vent', 'Ventilation check', '', 'The charger also charges a vehicle that asks for a ventilated room.',
    'La borne charge aussi un véhicule qui demande un local ventilé.'],
  ['ground', 'Ground check', '', 'The charger may charge without an earth connection.', 'La borne peut charger sans liaison à la terre.'],
  ['stuck_relay', 'Stuck relay check', '',
    'If the relay is stuck, the plug can be live now, even without a vehicle, and nothing in the charger can cut it. Switch the circuit off at the breaker and have the relay checked.',
    'Si le relais est collé, la prise peut être sous tension en ce moment, même sans véhicule, et rien dans la borne ne peut la couper. Coupez le circuit au disjoncteur et faites vérifier le relais.'],
  ['temperature', 'Temperature check', '', 'The charger no longer reduces or stops the charge when it is too hot. On some controllers, the overcurrent check goes off and on with it.',
    'La borne ne réduit plus et n’arrête plus la charge quand elle est trop chaude. Sur certains contrôleurs, le contrôle de surintensité s’arrête et se réactive avec lui.'],
  ['over_current', 'Overcurrent check', '', 'The charger no longer stops a vehicle that draws more than allowed. On some controllers, the temperature check goes off and on with it.',
    'La borne n’arrête plus un véhicule qui tire plus que le courant autorisé. Sur certains contrôleurs, le contrôle de température s’arrête et se réactive avec lui.'],
  ['boot_lock', 'Start-up lock', '',
    'After a restart, the charger may start a charge by itself, even in Off or paused, at its own maximum, until Nova takes over.',
    'Après un redémarrage, la borne peut lancer seule une charge, même en mode Arrêt ou en pause, à son propre maximum, jusqu’à ce que Nova reprenne la main.'],
];

it.each(sentences.flatMap(([name, english, , en, fr]) => [['en', name, english, en], ['fr', name, english, fr]]))(
  'says in %s what turning %s off takes away', async (lang, name, _, sentence) => {
    setLang(lang as 'en' | 'fr');
    await start({ page: 'safety' });
    const { locale } = { locale: (await import(`../src/locales/${lang}.json`)).default as Record<string, string> };
    const label = locale['status.check.' + name]!;
    await click(box(label));
    // The stuck relay sentence starts with the breaker: a plug that may be live is not touched first.
    expect(group(label).textContent!.includes(locale['ctl.unplug']!)).toBe(name !== 'stuck_relay');
    expect(group(label).textContent).toContain(sentence);
    expect(puts()).toEqual([]);
  });

it.each([
  ['en', 'Start-up lock', 'If on, after a restart the charger waits for Nova before it charges.'],
  ['fr', 'Verrou au démarrage', 'Activé, après un redémarrage la borne attend Nova avant de charger.'],
])('says in %s what the start-up lock does before it is turned on', async (lang, label, sentence) => {
  setLang(lang as 'en' | 'fr');
  await start({ page: 'safety', doc: settings({ boot_lock: { value: false } }), script: answer(controller, json(200, settings())) });
  expect(has(sentence)).toBe(true);
  await click(box(label));
  expect(puts()).toEqual([{ boot_lock: true }]);
  expect(box(label).checked).toBe(true);
  expect(has(sentence)).toBe(false);
});

it('keeps one short sentence under a self-test that is off, without a warning', async () => {
  await start({ page: 'safety', doc: settings({ gfi_self_test: { value: false } }) });
  expect(has('Off: the circuit must have its own GFCI.')).toBe(true);
  expect(main()).not.toContain('Turn it off only');
  expect(document.querySelector('[data-warning], [data-notice]')).toBeNull();
});

async function turnOff(label: string) {
  await click(box(label));
  await click(button('Turn off'));
}

it('asks for the temperature check first when the overcurrent check cannot be seen on', async () => {
  const both = settings({ temperature: { value: false }, over_current: { value: false } });
  await start({ page: 'safety', doc: both, script: answer(controller, apiError(409, 'command_refused')) });
  await click(box('Overcurrent check'));
  expect(puts()).toEqual([{ over_current: true }]);
  expect(has('Turn the temperature check on first.')).toBe(true);
});

it.each([['en', 'Restart the controller before the next charge.'], ['fr', 'Redémarrez le contrôleur avant la prochaine charge.']])(
  'asks in %s for a restart after the self-test is turned off', async (lang, sentence) => {
    setLang(lang as 'en' | 'fr');
    await start({ page: 'safety', script: answer(controller, json(200, settings({ gfi_self_test: { value: false } }))) });
    await click(box(lang === 'en' ? 'GFCI self-test' : 'Test du différentiel'));
    await click(button(lang === 'en' ? 'Turn off' : 'Désactiver'));
    expect(puts()).toEqual([{ gfi_self_test: false, confirm: 'gfi_self_test' }]);
    expect(has(sentence)).toBe(true);
    expect(screen.getByRole('link', { name: lang === 'en' ? 'Restart the controller' : 'Redémarrer le contrôleur' })
      .getAttribute('href')).toBe('#firmware');
  });

it.each([
  ['ground', 'Ground check', 7, true],
  ['ground', 'Ground check', null, false],
  ['stuck_relay', 'Stuck relay check', 8, false],
])('after %s is turned off in fault %s, asks for a restart: %s', async (name, label, fault, asked) => {
  const status = fault ? { ...stateFixture('charging').status, kind: 'fault', fault_state: fault } : stateFixture('charging').status;
  await start({ page: 'safety', state: { status }, script: answer(controller, json(200, settings({ [name]: { value: false } }))) });
  await turnOff(label);
  expect(!!screen.queryByRole('link', { name: 'Restart the controller' })).toBe(asked);
});

it.each([
  ['boot_lock', 'Start-up lock', 'normal', null, 'To change it, choose the Off mode first.'],
  ['boot_lock', 'Start-up lock', 'off', null, 'Clear the timer set on the charger’s own screen, if there is one, and try again.'],
  ['temperature', 'Temperature check', 'normal', 10, 'Choose the Off mode, switch the charger off and on at the breaker, then try again.'],
  ['ground', 'Ground check', 'normal', null, 'The charger is not ready. Try again in a moment.'],
])('says the way out when %s cannot be turned off (%s, mode %s, fault %s)', async (name, label, mode, fault, message) => {
  const status = { ...stateFixture('charging').status, fault_state: fault };
  await start({ page: 'safety', state: { mode, status }, script: answer(controller, apiError(409, 'controller_state_unknown')) });
  await turnOff(label);
  expect(puts()).toEqual([{ [name]: false, confirm: name }]);
  expect(has(message)).toBe(true);
});

it('resets the fault counters after saying what else is erased', async () => {
  const zero = settings({ fault_counters: { value: { gfci: 0, ground: 0, stuck_relay: 0 } } });
  await start({ page: 'safety', script: answer(controller, json(200, zero)) });
  expect(has('14')).toBe(true);
  await click(button('Reset to zero'));
  expect(group('Fault counters').textContent).toContain('The controller’s own energy total is erased too. Nova’s total is kept.');
  expect(puts()).toEqual([]);
  await click(button('Reset to zero'));
  expect(puts()).toEqual([{ fault_counters: 0, confirm: 'fault_counters' }]);
  expect(has('14')).toBe(false);
});

// Calibration and display.

it('fills the calibration with the values read and saves both', async () => {
  const path = controller + '/calibration';
  await start({ page: 'energy', script: answer(path, json(200, { current_calibration: { value: { scale: 214, offset_ma: -5 }, changeable: true } })) });
  const scale = screen.getByLabelText<HTMLInputElement>('Scale factor');
  const offset = screen.getByLabelText<HTMLInputElement>('Offset (mA)');
  expect([scale.value, offset.value]).toEqual(['220', '0']);
  expect(has('The energy, load shedding and the overcurrent check use this value. Check it against a clamp meter.')).toBe(true);
  await fireEvent.input(scale, { target: { value: '214' } });
  await fireEvent.input(offset, { target: { value: '-5' } });
  await click(within(scale.parentElement!).getByRole('button', { name: /^Save/ }));
  expect(puts(path)).toEqual([{ current_calibration: { scale: 214, offset_ma: -5 } }]);
  expect([scale.value, offset.value]).toEqual(['214', '-5']);
});

it('has no calibration field while the controller gives none', async () => {
  await start({ page: 'energy', script: http => { http.on('GET', controller + '/calibration', json(200, { current_calibration: { value: null, changeable: false } })); } });
  expect(screen.queryByLabelText('Scale factor')).toBeNull();
  expect(has('Not available on this charger')).toBe(false);
  await waitOut();
  expect(has('Not available on this charger')).toBe(true);
  // The first read, then four more: no endless reading.
  expect(fake.http.sent('GET', controller + '/calibration')).toHaveLength(5);
});

it('saves the screen type on an open page Light and screen without a session', async () => {
  const path = controller + '/display';
  await start({ page: 'display', session: false, open: ['display'],
    script: answer(path, json(200, { display_type: { value: 'monochrome', changeable: true } })) });
  const select = screen.getByLabelText<HTMLSelectElement>('Screen type');
  expect(select.value).toBe('colour');
  await fireEvent.change(select, { target: { value: 'monochrome' } });
  await click(within(select.parentElement!).getByRole('button', { name: /^Save/ }));
  expect(puts(path)).toEqual([{ display_type: 'monochrome' }]);
  expect(fake.http.sent('PUT', path)[0]!.headers.authorization).toBeUndefined();
});

// The restart of the controller.

const restarting = (...replies: Reply[]) => (http: FakeApi['http']) => { http.on('POST', restart, ...replies); };
const health = (bootLock: boolean | null) => ({ controller: { firmware: '9.0.0', rapi: '5.2.1',
  health: { fault_counts: null, safety_checks: { boot_lock: bootLock } } } });
const resumes = 'A charge stopped with the charger’s button can start again.';

async function askRestart() {
  await click(button('Restart the controller'));
}
/** Past the reads of a value that is still null. */
async function waitOut() {
  // The stream goes on, or the page would hold the charger for lost.
  for (let i = 0; i < 6; i++) { await advance(3000); fake.ws.last.sendState(live); await settle(); }
}

it.each([[true, false], [false, true], [null, true]])('with a start-up lock read as %s, warns of a charge that can resume: %s', async (lock, warned) => {
  await start({ page: 'firmware', info: health(lock), script: restarting(json(200, {})) });
  await askRestart();
  expect(has('Restart the controller? It can take 25 s.')).toBe(true);
  expect(has(resumes)).toBe(warned);
  expect(fake.http.sent('POST', restart)).toEqual([]);
});

it('shows the restart in progress for as long as Nova takes, then the fault of the start', async () => {
  const status = { ...stateFixture('charging').status, kind: 'fault', fault_state: 9 };
  await start({ page: 'firmware', session: false, open: ['firmware'], state: { status },
    script: restarting({ ...json(200, {}), delayMs: 22_000 } as Reply) });
  await askRestart();
  await click(button('Confirm restart'));
  await advance(20_000);
  expect(screen.getByRole('progressbar', { name: 'Restarting…' })).toBeTruthy();
  expect(main().match(/Restarting…/g)).toHaveLength(1);
  await advance(2_000);
  await settle();
  expect(has('The controller has restarted.')).toBe(true);
  expect(has('It reports a fault: GFCI self-test failed.')).toBe(true);
  expect(fake.http.sent('POST', restart)).toHaveLength(1);
  expect(fake.http.sent('POST', restart)[0]!.headers.authorization).toBeUndefined();
});

it.each([
  ['charge_in_progress', apiError(409, 'charge_in_progress'), 'Pause the charge first.'],
  ['vehicle_connected', apiError(409, 'vehicle_connected'), 'Unplug the vehicle first.'],
  ['too_soon', apiError(409, 'too_soon', { retry_after_s: 30 }), 'Wait a minute, then try again.'],
  ['busy', apiError(503, 'busy'), 'Wait a minute, then try again.'],
  ['stuck_relay', apiError(409, 'stuck_relay'), 'Switch the circuit off at the breaker and have the relay checked.'],
  ['link_not_ready in 0x0A without a vehicle', apiError(409, 'link_not_ready'), 'Switch the charger off and on at the breaker.'],
  ['controller_state_unknown', apiError(409, 'controller_state_unknown'), 'Switch the charger off and on at the breaker.'],
  ['outcome_unknown', apiError(504, 'outcome_unknown'), 'The reply was lost.'],
  ['a lost reply', networkError(), 'The reply was lost.'],
])('says what a refused restart needs: %s', async (_, reply, message) => {
  const status = { ...stateFixture('charging').status, kind: 'fault', fault_state: 10 };
  await start({ page: 'firmware', state: { status, vehicle_connected: false }, script: restarting(reply) });
  await askRestart();
  await click(button('Confirm restart'));
  expect(has(message)).toBe(true);
  expect(fake.http.sent('POST', restart)).toHaveLength(1);
});

it.each([
  ['vehicle_connected', apiError(409, 'vehicle_connected')],
  ['charge_in_progress', apiError(409, 'charge_in_progress')],
  ['link_not_ready', apiError(409, 'link_not_ready')],
  ['controller_state_unknown', apiError(409, 'controller_state_unknown')],
])('names the breaker and never the plug when a restart is refused in 0x08: %s', async (_, reply) => {
  const status = { ...stateFixture('charging').status, kind: 'fault', fault_state: 8 };
  await start({ page: 'firmware', state: { status, vehicle_connected: true }, script: restarting(reply) });
  await askRestart();
  await click(button('Confirm restart'));
  expect(has('Switch the circuit off at the breaker and have the relay checked.')).toBe(true);
  expect(main()).not.toContain('Unplug the vehicle first.');
  expect(main()).not.toContain('Switch the charger off and on at the breaker.');
});

it('names the breaker, not the plug, on the settings pages with a vehicle in 0x08', async () => {
  const status = { ...stateFixture('charging').status, kind: 'fault', fault_state: 8 };
  await start({ page: 'safety', state: { status, vehicle_connected: true } });
  expect(has('Switch the circuit off at the breaker and have the relay checked.')).toBe(true);
  expect(main()).not.toContain('Unplug the vehicle first.');
});

// The restart asked after the self-test stays until it is done with.

const selfTestLink = () => screen.queryByRole('link', { name: 'Restart the controller' });
const off = (name: string) => settings({ [name]: { value: false } });
async function go(page: string) {
  history.replaceState(null, '', '#' + page);
  await fireEvent(window, new HashChangeEvent('hashchange'));
  await settle();
}

it('keeps the restart asked when another check is turned off and the page is left', async () => {
  const both = settings({ gfi_self_test: { value: false }, ground: { value: false } });
  await start({ page: 'safety', script: http => {
    http.on('PUT', controller, json(200, off('gfi_self_test')), json(200, both))
      .on('GET', controller, json(200, settings()), json(200, both));
  } });
  await turnOff('GFCI self-test');
  await turnOff('Ground check');
  expect(selfTestLink()).toBeTruthy();
  await go('settings');
  await go('safety');
  expect(box('GFCI self-test').checked).toBe(false);
  expect(selfTestLink()).toBeTruthy();
});

it('asks for the restart when the reply was lost and the self-test reads off', async () => {
  await start({ page: 'safety', script: http => {
    http.on('PUT', controller, apiError(504, 'outcome_unknown'))
      .on('GET', controller, json(200, settings()), json(200, off('gfi_self_test')));
  } });
  await turnOff('GFCI self-test');
  expect(selfTestLink()).toBeTruthy();
});

it.each([
  ['refused', apiError(409, 'command_refused'), 'gfi_self_test'],
  ['unknown but read on', apiError(504, 'outcome_unknown'), 'ground'],
])('asks for no restart when the self-test write is %s', async (_, reply, readOff) => {
  await start({ page: 'safety', script: http => {
    http.on('PUT', controller, reply).on('GET', controller, json(200, settings()), json(200, off(readOff)));
  } });
  await turnOff('GFCI self-test');
  expect(selfTestLink()).toBeNull();
});

it.each(['the self-test on again', 'a controller restart'])('drops the restart asked after %s', async how => {
  await start({ page: 'safety', script: http => {
    http.on('PUT', controller, json(200, off('gfi_self_test')), json(200, settings()))
      .on('POST', restart, json(200, {}))
      .on('GET', controller, json(200, settings()), json(200, off('gfi_self_test')));
  } });
  await turnOff('GFCI self-test');
  if (how === 'the self-test on again') await click(box('GFCI self-test'));
  else {
    await go('firmware');
    await askRestart();
    await click(button('Confirm restart'));
    await go('safety');
  }
  expect(selfTestLink()).toBeNull();
});

it('offers no restart after the stuck relay check is turned off in 0x08, only the breaker', async () => {
  const status = { ...stateFixture('charging').status, kind: 'fault', fault_state: 8 };
  const both = settings({ gfi_self_test: { value: false }, stuck_relay: { value: false } });
  await start({ page: 'safety', state: { status }, script: http => {
    http.on('PUT', controller, json(200, both)).on('GET', controller, json(200, off('gfi_self_test')));
  } });
  await turnOff('Stuck relay check');
  expect(has('Switch the circuit off at the breaker and have the relay checked.')).toBe(true);
  expect(selfTestLink()).toBeNull();
});

// What the fields and the card show after a write.

it('shows the calibration read again after a refusal, not the typed one', async () => {
  const path = controller + '/calibration';
  await start({ page: 'energy', script: answer(path, apiError(409, 'command_refused')) });
  const scale = screen.getByLabelText<HTMLInputElement>('Scale factor');
  await fireEvent.input(scale, { target: { value: '214' } });
  await click(button('Save – Current calibration'));
  expect(scale.value).toBe('220');
  expect(button('Save – Current calibration').disabled).toBe(true);
});

it('shows the maximum read again after an unknown outcome, not the typed one', async () => {
  await start({ page: 'electrical', script: http => {
    http.on('PUT', controller, apiError(504, 'outcome_unknown'))
      .on('GET', controller, json(200, settings()), json(200, settings({ max_current_ma: { value: 28000 } })));
  } });
  await slide('Controller maximum', 24 - 6);
  await click(button('Save – Controller maximum'));
  expect(shownAt('Controller maximum')).toBe('28 A');
});

it('says that the read after a write failed', async () => {
  await start({ page: 'safety', script: http => {
    http.on('PUT', controller, apiError(504, 'outcome_unknown')).on('GET', controller, json(200, settings()), networkError());
  } });
  await click(button('Reset to zero'));
  await click(button('Reset to zero'));
  expect(has('Could not read the settings.')).toBe(true);
  expect(button('Try again')).toBeTruthy();
});

it('reads a counter that is null just after a sync again', async () => {
  await start({ page: 'safety', script: http => {
    http.on('GET', controller, json(200, settings({ fault_counters: { value: null, changeable: true } })), json(200, settings()));
  } });
  expect(has('Not available on this charger')).toBe(false);
  await advance(3000);
  await settle();
  expect(has('14')).toBe(true);
});

// scenario_nova_and_controller_apart
it('keeps the settings of Nova apart from those of the controller', async () => {
  await start({ page: 'electrical' });
  const nova = within(screen.getByRole('region', { name: 'Nova settings' }));
  const module = within(screen.getByRole('region', { name: 'Controller settings (EVSE module)' }));
  expect(nova.getByRole('slider', { name: 'Maximum current of the circuit' })).toBeTruthy();
  expect(nova.queryByRole('slider', { name: 'Controller maximum' })).toBeNull();
  expect(module.getByRole('slider', { name: 'Controller maximum' })).toBeTruthy();
});

it('says what each maximum is for', async () => {
  await start({ page: 'electrical' });
  expect(slider('Maximum current of the circuit')).toBeTruthy();
  expect(has('The charge never goes above this current, even without Nova.')).toBe(true);
  expect(has('The slider stops at the current of the circuit.')).toBe(true);
});

it('says nothing of the timer when the link is not ready', async () => {
  await start({ page: 'electrical', state: { mode: 'off' }, script: answer(controller, apiError(409, 'link_not_ready')) });
  const select = screen.getByLabelText<HTMLSelectElement>('Voltage level');
  await fireEvent.change(select, { target: { value: '1' } });
  await click(button('Save – Voltage level'));
  expect(has('The charger is not ready. Try again in a moment.')).toBe(true);
});

it('has no control and no claim for a hardware maximum that cannot be set', async () => {
  await start({ page: 'electrical', doc: settings({ hardware_max_current_ma: { value: 80000, changeable: false } }) });
  expect(screen.queryByRole('slider', { name: 'Hardware maximum' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Save – Hardware maximum' })).toBeNull();
  const row = document.getElementById('row-hardware_max_current_ma')!;
  expect(row.textContent!.trim()).toBe('Hardware maximum : 80 A');
});

// Keyboard, focus and interruptions.

it('saves with Enter, once however often it is asked', async () => {
  const path = controller + '/calibration';
  await start({ page: 'energy', script: answer(path, { ...json(200, answerFixture(path)), delayMs: 1000 } as Reply) });
  const input = screen.getByLabelText('Scale factor');
  await fireEvent.input(input, { target: { value: '230' } });
  await fireEvent.keyDown(input, { key: 'Enter' });
  await settle();
  await fireEvent.keyDown(input, { key: 'Enter' });
  await fireEvent.click(button('Save – Current calibration'));
  await advance(1000);
  await settle();
  expect(puts(path)).toHaveLength(1);
});

it.each(['Cancel', 'Turn off'])('gives the focus back to the row after %s', async action => {
  await start({ page: 'safety', script: answer(controller, json(200, off('ground'))) });
  await click(box('Ground check'));
  await click(button(action));
  expect(document.activeElement).toBe(box('Ground check'));
});

it('saves the calibration on an open page without a session', async () => {
  const path = controller + '/calibration';
  await start({ page: 'energy', session: false, open: ['energy'], script: answer(path, json(200, answerFixture(path))) });
  await fireEvent.input(screen.getByLabelText('Scale factor'), { target: { value: '214' } });
  await click(button('Save – Current calibration'));
  expect(puts(path)).toEqual([{ current_calibration: { scale: 214, offset_ma: 0 } }]);
  expect(fake.http.sent('PUT', path)[0]!.headers.authorization).toBeUndefined();
});

it('asks for the password when the session ends during a write', async () => {
  await start({ page: 'safety', script: answer(controller, apiError(401, 'unauthorized')) });
  await turnOff('Ground check');
  expect(screen.getAllByLabelText('Installer password', { exact: true }).length).toBeGreaterThan(0);
  expect(fake.http.sent('GET', controller)).toHaveLength(1);
});

it('asks for the password when the page is protected during a write', async () => {
  const path = controller + '/display';
  await start({ page: 'display', session: false, open: ['display'],
    script: answer(path, { ...apiError(401, 'unauthorized'), delayMs: 1000 } as Reply) });
  await fireEvent.change(screen.getByLabelText('Screen type'), { target: { value: 'monochrome' } });
  await click(button('Save – Screen type'));
  fake.ws.last.sendInfo({ ...infoFixture(), open_pages: [], phases: 1 });
  await advance(1000);
  await settle();
  expect(screen.getAllByLabelText('Installer password', { exact: true }).length).toBeGreaterThan(0);
  expect(puts(path)).toHaveLength(1);
});

// Access.

it.each([
  ['en', 'Energy counter', 'The current calibration can then be changed too. Wrong values can stop load shedding and the overcurrent check from protecting your installation.'],
  ['fr', 'Compteur d’énergie', 'Le calibrage du courant peut alors être modifié aussi. De mauvaises valeurs peuvent empêcher le délestage et le contrôle de surintensité de protéger votre installation.'],
])('says in %s what opening the Energy counter lets change', async (lang, _, sentence) => {
  setLang(lang as 'en' | 'fr');
  await start({ page: 'access', open: [] });
  const locale = (await import(`../src/locales/${lang}.json`)).default as Record<string, string>;
  await click(box(locale['nav.energy']!));
  expect(has(sentence)).toBe(true);
});
