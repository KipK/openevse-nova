// The settings pages by subject: the list, the old addresses, the login by page, the Access page
// and the links between pages.
import { cleanup, fireEvent, render, screen, within } from '@testing-library/svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { addPack, setLang } from '../src/lib/i18n.svelte';
import de from '../src/locales/de.json';
import ja from '../src/locales/ja.json';
import { answerFixture, apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Json, type Reply } from './fake';

const api = '/api/v1/';
const root = api + 'installer/';
const advance = vi.advanceTimersByTimeAsync;
const token = '0123456789abcdef0123456789abcdef';
let fake: FakeApi;

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  setLang('en');
  fake = installFakeApi();
  // jsdom does not implement modal dialogs.
  Object.defineProperties(HTMLDialogElement.prototype, {
    showModal: { configurable: true, value(this: HTMLDialogElement) { this.open = true; } },
    close: { configurable: true, value(this: HTMLDialogElement) { this.open = false; } },
  });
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
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'showModal');
  Reflect.deleteProperty(HTMLDialogElement.prototype, 'close');
});

const settle = async () => { for (let i = 0; i < 6; i++) await advance(0); };
const main = () => document.querySelector('main')!.textContent!.replace(/\s+/g, ' ');
const text = (value: string) => main().includes(value);
const heading = () => screen.getByRole('heading', { level: 1 }).textContent;
const login = () => document.getElementById('installer-pin') ?? screen.queryByLabelText('Installer password', { exact: true });
const hasSession = () => !!sessionStorage.length;

const topics = (names: string[]) => Object.fromEntries(names.map(name => [name + '_topic', '']));
const gridInputs = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'];
const documents: Record<string, Json> = {
  [api + 'schedule']: { enabled: false, slots: [], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: null },
  [root + 'solar']: { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 90 },
  [root + 'shedding']: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 90, fallback: 'stop', rise_filter_s: 60 },
  [root + 'wake']: { wake_vehicle: false, short_charge: false, manual_start: false },
  [root + 'vehicle']: {
    ...topics(['soc', 'range', 'charge_time_left', 'charge_limit']), range_unit: 'km', http_inputs: [], mqtt_state: 'connected', refused: [],
    readings: { soc: null, range: null, charge_time_left: null, charge_limit: null },
  },
  [root + 'system']: { hostname: 'nova-garage', wifi_ssid: 'home', wifi_psk_set: true, sntp_server: 'pool.ntp.org' },
  [root + 'mqtt']: {
    enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: 'nova', base_topic: 'nova/garage',
    home_assistant: false, accept_commands: false, password_set: true,
    status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, commands_refused: false,
      dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
  },
  [root + 'measurements']: {
    ...topics(gridInputs), grid_power_topic: 'meter/power', use_retained: false, http_inputs: [], mqtt_state: 'connected',
    readings: Object.fromEntries(gridInputs.map(name => [name, null])),
  },
  [root + 'energy']: { total_wh: 1000, import_allowed: false, controller_total_wh: null, import_wh: null },
  [root + 'limits']: { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false },
  [root + 'voltage']: { nominal_voltage_mv: 230000 },
  [root + 'host-names']: { extra_host_names: [] },
  [root + 'led']: { brightness_pct: 40, rest_brightness_pct: 5, rest_delay_s: 90 },
  [root + 'display-text']: { display_text: 'controller', off_at_rest: true },
  ...Object.fromEntries(['controller', 'controller/calibration', 'controller/display'].map(name =>
    [root + name, answerFixture(root + name)])),
};

interface Start {
  hash: string;
  open?: string[];
  session?: boolean;
  warnings?: string[];
  info?: Record<string, Json>;
  /** The documents that may be read: any other read is unscripted and fails the test. */
  reads?: string[];
}

/** The app on one page. Without `session` no request carries a token. */
async function start({ hash, open = ['schedule'], session = false, warnings = [], info = {}, reads = Object.keys(documents) }: Start) {
  const state = { ...stateFixture('charging'), warnings };
  fake.http.on('GET', api + 'state', json(200, state)).on('POST', api + 'auth/login', json(200, { token }));
  for (const path of reads) fake.http.on('GET', path, json(200, documents[path]));
  if (session) sessionStorage.setItem('nova.session', token);
  history.replaceState(null, '', hash);
  render(App);
  await advance(0);
  fake.ws.last.accept();
  const announce = async (pages: string[]) => {
    fake.ws.last.sendInfo({ ...infoFixture(), open_pages: pages, phases: 1, ...info });
    await settle();
  };
  fake.ws.last.sendState(state);
  await announce(open);
  return { state, announce };
}

async function enterPassword(value = 'nova123') {
  const field = screen.getByLabelText<HTMLInputElement>('Installer password', { exact: true });
  field.value = value;
  await fireEvent.submit(field.form!);
  await settle();
}

async function go(page: string) {
  history.replaceState(null, '', '#' + page);
  await fireEvent(window, new HashChangeEvent('hashchange'));
  await settle();
}

// Old addresses.

it.each([
  ['wifi', 'network', 'Network'],
  ['update', 'firmware', 'Firmware'],
  ['installer', 'settings', 'Settings'],
])('opens the new page of the old address #%s, without keeping it in the history', async (old, to, title) => {
  const length = history.length;
  await start({ hash: '#' + old, session: true });
  expect(location.hash).toBe('#' + to);
  expect(heading()).toBe(title);
  expect(history.length).toBe(length);
});

it('replaces an old address followed while the page is open', async () => {
  await start({ hash: '#settings' });
  const length = history.length;
  location.hash = '#update';
  await fireEvent(window, new HashChangeEvent('hashchange'));
  await settle();
  expect(location.hash).toBe('#firmware');
  expect(history.length).toBe(length + 1);
});

// The list.

const listed = () => [...document.querySelectorAll('.groups section')].map(section => [
  section.querySelector('h2')!.textContent,
  ...[...section.querySelectorAll('a')].map(link => link.textContent!.trim()),
]);
/** The entries that say they ask for the password, as a screen reader names them. */
const locked = () => screen.queryAllByRole('img', { name: 'Password required' })
  .map(mark => mark.closest('a')!.getAttribute('href')!.slice(1));

it('lists the pages by subject, with a named padlock on those that ask for the password', async () => {
  await start({ hash: '#settings', reads: [] });
  expect(listed().slice(1, 4)).toEqual([
    ['Charge', 'Schedule', 'Solar', 'Load shedding', 'Vehicle'],
    ['Connections', 'Network', 'MQTT', 'Measurements'],
    ['Charger', 'Electrical installation', 'Safety', 'Energy counter', 'Light and screen', 'Firmware', 'Access'],
  ]);
  expect(locked()).toEqual(['solar', 'shedding', 'vehicle', 'network', 'mqtt', 'measurements', 'electrical', 'safety', 'energy', 'display', 'firmware', 'access']);
  // Each entry is one link, reached with Tab, and the padlock is part of its name.
  expect(screen.getByRole('link', { name: /Network.*Password required|Password required.*Network/ })).toBeTruthy();
  const link = screen.getByRole<HTMLAnchorElement>('link', { name: 'Schedule' });
  link.focus();
  expect(document.activeElement).toBe(link);
  expect(screen.queryByRole('link', { name: /^Installer/ })).toBeNull();
});

it('marks no page with a session, and no open page without one', async () => {
  await start({ hash: '#settings', open: ['solar', 'firmware'], reads: [] });
  expect(locked()).not.toContain('solar');
  expect(locked()).not.toContain('firmware');
  expect(locked()).toContain('schedule');
  cleanup();
  await advance(0);
  await start({ hash: '#settings', session: true, reads: [] });
  expect(locked()).toEqual([]);
});

// One open page at a time: it reads only what the server gives for it, so no request is refused.

it.each([
  ['schedule', [api + 'schedule'], 'Schedule'],
  ['solar', [root + 'solar', root + 'measurements'], 'Solar'],
  ['shedding', [root + 'shedding', root + 'measurements'], 'Load shedding'],
  ['vehicle', [root + 'vehicle', root + 'wake'], 'Vehicle'],
  ['network', [root + 'system'], 'Network'],
  ['mqtt', [root + 'mqtt', root + 'measurements'], 'MQTT'],
  ['measurements', [root + 'measurements', root + 'shedding', root + 'solar'], 'Measurements'],
  ['energy', [root + 'energy', root + 'controller/calibration'], 'Energy counter'],
  ['display', [root + 'led', root + 'display-text', root + 'controller/display'], 'Light and screen'],
  ['firmware', [], 'Firmware'],
])('shows %s open alone without a password, and asks for nothing else', async (page, reads, title) => {
  await start({ hash: '#' + page, open: [page], reads });
  expect(heading()).toBe(title);
  // The extra host names of Network have a login of their own.
  if (page !== 'network') expect(login()).toBeNull();
  expect(text('Could not read')).toBe(false);
  expect(document.querySelectorAll('main input, main button, main select').length).toBeGreaterThan(0);
  // `uninstall` fails on any request outside this list.
  expect(fake.http.requests.map(request => request.path)).toEqual(expect.arrayContaining(reads));
});

it.each(['electrical', 'safety', 'access'])('asks for the password on %s with every other page open', async page => {
  await start({ hash: '#' + page, open: openablePages, reads: [] });
  expect(login()).not.toBeNull();
});

it('asks for the password on a protected Schedule, and saves it with the session', async () => {
  fake.http.on('PUT', api + 'schedule', json(200, { ...documents[api + 'schedule'], enabled: true }));
  await start({ hash: '#schedule', open: [], reads: [api + 'schedule'] });
  expect(screen.queryByRole('checkbox', { name: 'Schedule charging' })).toBeNull();
  await enterPassword();
  await fireEvent.click(screen.getByRole('checkbox', { name: 'Schedule charging' }));
  await fireEvent.submit(screen.getByRole('button', { name: 'Save' }).closest('form')!);
  await settle();
  expect(fake.http.sent('PUT', api + 'schedule')[0]!.headers.authorization).toBe('Bearer ' + token);
});

const save = () => screen.getByRole('button', { name: 'Save' });
const restart = async () => {
  await fireEvent.click(screen.getByRole('button', { name: 'Restart Nova' }));
  expect(fake.http.sent('POST', root + 'restart')).toHaveLength(0);
  await fireEvent.click(screen.getByRole('button', { name: 'Confirm restart' }));
  await settle();
  expect(fake.http.sent('POST', root + 'restart')[0]!.headers.authorization).toBeUndefined();
  expect(hasSession()).toBe(false);
};

it('saves an open Solar page without a password', async () => {
  fake.http.on('PUT', root + 'solar', json(200, { ...documents[root + 'solar'], enabled: true }));
  await start({ hash: '#solar', open: ['solar'], reads: [root + 'solar', root + 'measurements'] });
  await fireEvent.click(screen.getByRole('checkbox', { name: 'Enable solar charging' }));
  await fireEvent.submit(save().closest('form')!);
  await settle();
  expect(fake.http.sent('PUT', root + 'solar')[0]!.headers.authorization).toBeUndefined();
});

it('refreshes wake options on the open Vehicle page without dropping edits or saving MQTT topics', async () => {
  const path = root + 'wake';
  const both = { wake_vehicle: true, short_charge: true, manual_start: false };
  fake.http.on('GET', path, json(200, documents[path]), json(200, { ...both, wake_vehicle: false }))
    .on('PUT', path, json(200, both));
  const app = await start({ hash: '#vehicle', open: ['vehicle'], reads: [root + 'vehicle'] });
  const wake = screen.getByRole<HTMLInputElement>('checkbox', { name: 'Wake the car' });
  await fireEvent.click(wake);
  fake.ws.last.sendState({ ...app.state, installer: { ...app.state.installer, system_rev: 99 } });
  await settle();
  await fireEvent.submit(wake.form!);
  await settle();
  const sent = fake.http.sent('PUT', path)[0]!;
  expect(JSON.parse(sent.body!)).toEqual(both);
  expect(sent.headers.authorization).toBeUndefined();
  expect(fake.http.sent('PUT', root + 'vehicle')).toHaveLength(0);
});

it('saves another host name on an open Network page, then restarts Nova, without a password', async () => {
  fake.http.on('PUT', root + 'system', json(200, { ...documents[root + 'system'], hostname: 'garage' }))
    .on('POST', root + 'restart', json(202, {}));
  await start({ hash: '#network', open: ['network'], reads: [root + 'system'] });
  const name = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(name, { target: { value: 'garage' } });
  await fireEvent.submit(name.form!);
  await settle();
  const sent = fake.http.sent('PUT', root + 'system')[0]!;
  expect(JSON.parse(sent.body!).hostname).toBe('garage');
  expect(sent.headers.authorization).toBeUndefined();
  await restart();
});

it('restarts Nova from an open Firmware page without a password', async () => {
  fake.http.on('POST', root + 'restart', json(202, {}));
  await start({ hash: '#firmware', open: ['firmware'], reads: [] });
  await restart();
});

// A page closed from another device while it is on display.

const soc = () => document.getElementById('vehicle-soc-topic') as HTMLInputElement;
const closedNotice = 'This page now asks for the password. Nothing was saved.';
async function typeSoc(topic: string) {
  await fireEvent.change(document.getElementById('vehicle-soc-source')!, { target: { value: 'mqtt' } });
  await fireEvent.input(soc(), { target: { value: topic } });
}

it('shows the login when info says the page was closed, and keeps what was typed', async () => {
  const { announce } = await start({ hash: '#vehicle', open: ['vehicle'], reads: [root + 'vehicle', root + 'wake'] });
  await typeSoc('car/soc');
  await announce([]);
  expect(text(closedNotice)).toBe(true);
  expect(login()).not.toBeNull();
  expect(soc().closest('div[hidden]')).not.toBeNull();
  await enterPassword();
  expect(soc().closest('div[hidden]')).toBeNull();
  expect(soc().value).toBe('car/soc');
});

it('shows the login when a save is refused before info, and keeps what was typed', async () => {
  fake.http.on('PUT', root + 'vehicle', apiError(401, 'unauthorized'));
  await start({ hash: '#vehicle', open: ['vehicle'], reads: [root + 'vehicle', root + 'wake'] });
  await typeSoc('car/soc');
  await fireEvent.submit(soc().form!);
  await settle();
  expect(text(closedNotice)).toBe(true);
  expect(login()).not.toBeNull();
  await enterPassword();
  expect(soc().value).toBe('car/soc');
});

// Links between pages.

it.each([
  ['ap_password_default', 'network', 'Change access-point password'],
  ['system_config_unreadable', 'electrical', 'Electrical installation'],
  ['extra_host_names_dropped', 'network', 'Network'],
  ['mqtt_config_unreadable', 'mqtt', 'MQTT'],
])('links the warning %s to #%s', async (code, page, name) => {
  await start({ hash: '#charge', warnings: [code], reads: [] });
  await fireEvent.click(screen.getByText(/warning/i, { selector: 'summary, summary *' }));
  await settle();
  await fireEvent.click(document.querySelector<HTMLButtonElement>('details .badge')!);
  const dialog = document.getElementById('charge-warning-title')!.closest('dialog')!;
  const link = within(dialog).getByRole('link', { name, hidden: true });
  expect(link.getAttribute('href')).toBe('#' + page);
});

it('names the voltage in the warning on the system settings', async () => {
  await start({ hash: '#charge', warnings: ['system_config_unreadable'], reads: [] });
  const { default: en } = await import('../src/locales/en.json');
  const { default: fr } = await import('../src/locales/fr.json');
  expect(en['warning_detail.system_config_unreadable']).toContain('until the voltage is stored');
  expect(fr['warning_detail.system_config_unreadable']).toContain('tension soit enregistrée');
});

it('links the locked console to Access', async () => {
  await start({ hash: '#settings', reads: [] });
  await fireEvent.click(screen.getByText('Developer'));
  await fireEvent.click(screen.getByRole('button', { name: 'Open console' }));
  await settle();
  expect(screen.getByRole('link', { name: 'Access', hidden: true }).getAttribute('href')).toBe('#access');
});

it('links the missing phase count of load shedding to Electrical installation', async () => {
  await start({ hash: '#shedding', session: true, info: { phases: null }, reads: [root + 'shedding', root + 'measurements'] });
  expect(screen.getByRole('link', { name: 'Open Electrical installation' }).getAttribute('href')).toBe('#electrical');
});

// The Access page.

const words = {
  en: {
    intro: 'Without the password, anyone on your home network or on the charger’s own Wi-Fi can change the page. From the Internet too, if you opened access to it.',
    ap: 'The charger’s own Wi-Fi still has its factory password, which anyone can find. It starts by itself if your home Wi-Fi is lost. Change it on the Network page.',
    grid: 'Wrong values can stop load shedding from protecting your main breaker.',
    network: 'The charger can then be connected to another network, which can receive the MQTT password.',
    firmware: 'Any firmware can then be installed. It could change everything, electrical limits and safety checks included, read your Wi-Fi and MQTT passwords, and stay even if you protect the page again.',
    energy: 'The current calibration can then be changed too. Wrong values can stop load shedding and the overcurrent check from protecting your installation.',
    always: 'Access, Electrical installation and Safety always ask for the password.',
    ask: 'Ask for the password',
  },
  fr: {
    intro: 'Sans mot de passe, toute personne sur votre réseau ou sur le Wi-Fi de la borne peut modifier la page. Depuis Internet aussi, si vous y avez ouvert l’accès.',
    ap: 'Le Wi-Fi de la borne a encore son mot de passe d’usine, que tout le monde peut trouver. Il démarre tout seul si votre Wi-Fi est coupé. Changez-le dans Réseau.',
    grid: 'De mauvaises valeurs peuvent empêcher le délestage de protéger votre disjoncteur général.',
    network: 'La borne peut alors être connectée à un autre réseau, qui peut recevoir le mot de passe MQTT.',
    firmware: 'N’importe quel firmware peut alors être installé. Il pourrait tout modifier, limites électriques et contrôles de sécurité compris, lire vos mots de passe Wi-Fi et MQTT, et rester même si vous protégez à nouveau la page.',
    energy: 'Le calibrage du courant peut alors être modifié aussi. De mauvaises valeurs peuvent empêcher le délestage et le contrôle de surintensité de protéger votre installation.',
    always: 'Accès, Installation électrique et Sécurité demandent toujours le mot de passe.',
    ask: 'Demander le mot de passe',
  },
} as const;

const openablePages = ['schedule', 'solar', 'shedding', 'vehicle', 'network', 'mqtt', 'measurements', 'energy', 'display', 'firmware'];
/** The switch of a page, on: it asks for the password. */
const switches = () => Object.fromEntries(openablePages.map(page =>
  [page, within(document.querySelector('fieldset')!).getAllByRole<HTMLInputElement>('checkbox')[openablePages.indexOf(page)]!]));
const notices = () => [...document.querySelectorAll('main [data-notice]')].map(note => note.textContent!.trim());
const toggle = async (page: string) => { await fireEvent.click(switches()[page]!); };
const access = (extra: Partial<Start> = {}) => start({ hash: '#access', session: true, reads: [], ...extra });

it('shows every switch on but Schedule on a first visit, and no switch for the protected pages', async () => {
  await access();
  expect(Object.entries(switches()).filter(([, box]) => !box.checked).map(([page]) => page)).toEqual(['schedule']);
  const list = within(screen.getByRole('group', { name: 'Ask for the password' }));
  expect(list.getAllByRole('checkbox', { description: 'The ticked pages ask for the installer password.' }).map(box => box.parentElement!.textContent!.trim()))
    .toEqual(['Schedule', 'Solar', 'Load shedding', 'Vehicle', 'Network', 'MQTT', 'Measurements', 'Energy counter', 'Light and screen', 'Firmware']);
  expect(screen.queryByRole('checkbox', { name: /Access|Electrical|Safety/ })).toBeNull();
  expect(notices()).toEqual([]);
});

it.each(['en', 'fr'] as const)('says in %s what each open page allows, before any save', async lang => {
  setLang(lang);
  const t = words[lang];
  await access();
  expect(text(t.intro)).toBe(true);
  expect(text(t.always)).toBe(true);
  expect(screen.getByRole('group', { name: t.ask })).toBeTruthy();
  const regions = document.querySelector('fieldset')!.closest('form')!.querySelectorAll('[role="status"]');
  expect([...regions].map(region => region.textContent!.trim())).toEqual(['', '']);
  for (const [page, sentence] of [
    ['solar', t.grid], ['shedding', t.grid], ['measurements', t.grid], ['mqtt', t.grid],
    ['network', t.network], ['energy', t.energy], ['firmware', t.firmware],
  ] as const) {
    await toggle(page);
    const name = switches()[page]!.parentElement!.textContent!.trim();
    expect(notices()).toEqual([name + sentence]);
    expect(regions[1]!.textContent).toContain(sentence);
    expect(switches()[page]!.getAttribute('aria-describedby')!.split(' ')).toHaveLength(2);
    await toggle(page);
    expect(notices()).toEqual([]);
  }
  for (const page of ['vehicle']) {
    await toggle(page);
    expect(notices()).toEqual([]);
  }
  expect(fake.http.sent('PUT', root + 'access')).toHaveLength(0);
});

it('keeps the sentence of a page that is already open', async () => {
  await access({ open: ['schedule', 'solar'] });
  expect(switches().solar!.checked).toBe(false);
  expect(notices()).toEqual(['Solar' + words.en.grid]);
});

it('says a shared sentence once, naming each opened page', async () => {
  await access({ open: ['schedule', 'solar', 'mqtt', 'network'] });
  expect(notices()).toEqual(['Solar, MQTT' + words.en.grid, 'Network' + words.en.network]);
});

it.each(['en', 'fr'] as const)('warns in %s about the factory password of the charger’s own Wi-Fi only when a page is opened', async lang => {
  setLang(lang);
  const t = words[lang];
  await access({ warnings: ['ap_password_default'] });
  expect(text(t.ap)).toBe(false);
  await toggle('vehicle');
  expect(notices()).toEqual([t.ap]);
  expect(document.querySelector('fieldset')!.closest('form')!.querySelector('[role="status"]')!.textContent).toContain(t.ap);
  await toggle('vehicle');
  expect(text(t.ap)).toBe(false);
});

it('does not warn about that password once it was changed', async () => {
  await access({ open: ['schedule', 'vehicle'] });
  expect(text(words.en.ap)).toBe(false);
});

it('warns about that password while a page other than Schedule is open', async () => {
  await access({ open: ['vehicle'], warnings: ['ap_password_default'] });
  expect(notices()).toEqual([words.en.ap]);
});

const saveChoice = async (password: string) => {
  const field = document.getElementById('access-pin') as HTMLInputElement;
  field.value = password;
  await fireEvent.submit(field.form!);
  await settle();
};

it('keeps the unsaved choice and the session after a wrong password, then saves it', async () => {
  fake.http.on('PUT', root + 'access', apiError(401, 'wrong_pin'), json(200, { open_pages: ['schedule', 'solar'] }));
  await access();
  await toggle('solar');
  await saveChoice('wrong12');
  expect(text('Incorrect password.')).toBe(true);
  expect(hasSession()).toBe(true);
  expect(switches().solar!.checked).toBe(false);
  await saveChoice('nova123');
  const sent = fake.http.sent('PUT', root + 'access')[1]!;
  expect(JSON.parse(sent.body!)).toEqual({ open_pages: ['schedule', 'solar'], current_pin: 'nova123' });
  expect(sent.headers.authorization).toBe('Bearer ' + token);
  expect((document.getElementById('access-pin') as HTMLInputElement).value).toBe('');
  expect(text('Saved.')).toBe(true);
  expect(switches().solar!.checked).toBe(false);
});

it('holds the password change', async () => {
  await access();
  expect(screen.getByLabelText('New password')).toBeTruthy();
});

// Network: the extra host names always need the password.

it('asks for the password for the extra host names alone on an open Network page', async () => {
  await start({ hash: '#network', open: ['network'], reads: [root + 'system', root + 'host-names'] });
  expect(screen.getByRole('heading', { name: 'Extra host names' })).toBeTruthy();
  expect(screen.queryByLabelText('Extra host names')).toBeNull();
  expect(fake.http.sent('GET', root + 'host-names')).toHaveLength(0);
  const hostname = screen.getByLabelText<HTMLInputElement>('Host name');
  await fireEvent.input(hostname, { target: { value: 'typed' } });
  await enterPassword();
  expect(screen.getByLabelText<HTMLTextAreaElement>('Extra host names').disabled).toBe(false);
  expect(fake.http.sent('GET', root + 'host-names')[0]!.headers.authorization).toBe('Bearer ' + token);
  expect(hostname.isConnected && hostname.value).toBe('typed');
});

it('shows one login, and no extra host name, once an open Network page is closed elsewhere', async () => {
  const { announce } = await start({ hash: '#network', open: ['network'], reads: [root + 'system'] });
  await announce(['schedule']);
  expect(document.querySelectorAll('#pin-pin')).toHaveLength(1);
  expect(screen.queryByRole('heading', { name: 'Extra host names' })).toBeNull();
});

it('shows its login when the session ends', async () => {
  fake.http.on('PUT', root + 'access', apiError(401, 'unauthorized'));
  await access();
  await toggle('solar');
  await saveChoice('nova123');
  expect(login()).not.toBeNull();
});

// MQTT: a new address asks for its password.

it.each([['Broker host (IP address or DNS name, not .local)', 'other.lan'], ['Broker port', '8883']])('asks for the password as soon as %s is edited', async (label, value) => {
  fake.http.on('PUT', root + 'mqtt', apiError(422, 'invalid_field', { field: 'password' }));
  await start({ hash: '#mqtt', open: ['mqtt'], reads: [root + 'mqtt', root + 'measurements'] });
  const sentence = 'New address: type the MQTT password again, or clear it.';
  expect(text(sentence)).toBe(false);
  const field = screen.getByLabelText<HTMLInputElement>(label);
  await fireEvent.input(field, { target: { value } });
  expect(text(sentence)).toBe(true);
  const password = screen.getByLabelText<HTMLInputElement>('Password', { exact: true });
  expect(password.getAttribute('aria-describedby')).toContain('mqtt-password-moved');
  await fireEvent.submit(field.form!);
  await settle();
  expect(JSON.parse(fake.http.sent('PUT', root + 'mqtt')[0]!.body!)).not.toHaveProperty('password');
  expect(password.getAttribute('aria-invalid')).toBe('true');
  expect(field.value).toBe(value);
});

// The page Light.

const slider = (name: string) => screen.getByRole<HTMLInputElement>('slider', { name });
const shownAt = (name: string) => slider(name).getAttribute('aria-valuetext');
const slide = (name: string, position: number) => fireEvent.input(slider(name), { target: { value: String(position) } });
const press = async (name: string) => { await fireEvent.click(screen.getByRole('button', { name })); };
const saveLight = async () => {
  await fireEvent.submit(screen.getByRole('button', { name: 'Save – Light brightness' }).closest('form')!);
  await settle();
};
const lights = (brightness_pct = 40, rest_brightness_pct = 5, rest_delay_s = 60) =>
  ({ brightness_pct, rest_brightness_pct, rest_delay_s });
async function openLight(stored = lights(), display_text = 'controller') {
  fake.http.on('GET', root + 'led', json(200, stored)).on('PUT', root + 'led', json(200, stored))
    .on('GET', root + 'display-text', json(200, { display_text, off_at_rest: true }))
    .on('PUT', root + 'display-text', json(200, { display_text: 'fr', off_at_rest: true }));
  await start({ hash: '#display', session: true, reads: [root + 'controller/display'] });
}
const sentLight = () => fake.http.sent('PUT', root + 'led').map(request => JSON.parse(request.body!));

it('scenario_open_light, scenario_delay_in_minutes, with no restart asked', async () => {
  await openLight();
  expect(['Light brightness', 'Brightness at rest', 'Time before rest'].map(shownAt)).toEqual(['40%', '5%', '1 min']);
  // scenario_light_off_at_rest
  expect(text('goes to the brightness at rest (0: off). A change or a fault brings it back.')).toBe(true);
  // Position 4 of the slider is 5 minutes.
  await slide('Time before rest', 4);
  expect(shownAt('Time before rest')).toBe('5 min');
  await saveLight();
  expect(sentLight()).toEqual([lights(40, 5, 300)]);
  expect(text('Saved and applied.')).toBe(true);
  expect(text('restart')).toBe(false);
});

it('moves by one percent or one minute with the buttons, by five with the slider, and reaches 0 % at rest', async () => {
  await openLight();
  await press('Increase: Light brightness');
  await press('Increase: Time before rest');
  await slide('Brightness at rest', 0);
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Decrease: Brightness at rest' }).disabled).toBe(true);
  await saveLight();
  await slide('Light brightness', 20);
  await press('Decrease: Light brightness');
  await saveLight();
  expect(sentLight()).toEqual([lights(41, 0, 120), lights(99, 0, 120)]);
});

it.each([[10, '1 min'], [90, '2 min'], [100, '2 min'], [3600, '1 h']])(
  'shows a stored delay of %s s as %s, and sends it back as it is when only a brightness changed', async (seconds, shown) => {
    await openLight(lights(40, 5, seconds));
    expect(shownAt('Time before rest')).toBe(shown);
    await press('Increase: Light brightness');
    await saveLight();
    expect(sentLight()).toEqual([lights(41, 5, seconds)]);
  });

it('says a value that changed on the unit, and takes it', async () => {
  fake.http.on('GET', root + 'led', json(200, lights()), json(200, lights(40, 5, 600)))
    .on('GET', root + 'display-text', json(200, { display_text: 'controller', off_at_rest: true }));
  const app = await start({ hash: '#display', session: true, reads: [root + 'controller/display'] });
  await slide('Time before rest', 4);
  fake.ws.last.sendState({ ...app.state, installer: { ...(app.state.installer as Json), system_rev: 99 } });
  await settle();
  expect(text('10 min')).toBe(true);
  await press('Use the charger’s value: Time before rest');
  expect(shownAt('Time before rest')).toBe('10 min');
});

it('scenario_light_protected_by_default', async () => {
  await start({ hash: '#display', reads: [] });
  expect(login()).not.toBeNull();
  await go('settings');
  expect(locked()).toContain('display');
});

const writer = () => screen.getByRole<HTMLSelectElement>('combobox', { name: 'Screen text' });
const saveScreen = () => screen.getByRole<HTMLButtonElement>('button', { name: 'Save – Screen text' });
const sentScreen = () => fake.http.sent('PUT', root + 'display-text').map(request => JSON.parse(request.body!));

it('scenario_nothing_chosen_yet, scenario_turned_on, without the typed light settings', async () => {
  await openLight();
  expect(writer().value).toBe('controller');
  expect([...writer().options].map(option => option.text)).toEqual(['The charger itself', 'English', 'Français', 'Español', 'Deutsch', 'Čeština', 'Nederlands', 'Italiano', 'Português', 'Magyar']);
  expect(text('Takes a two-line screen and a controller of version 8.2 or later.')).toBe(true);
  expect(text('The same time applies to a screen written by Nova.')).toBe(true);
  await press('Increase: Light brightness');
  await fireEvent.change(writer(), { target: { value: 'fr' } });
  await fireEvent.submit(saveScreen().form!);
  await settle();
  expect(sentScreen()).toEqual([{ display_text: 'fr', off_at_rest: true }]);
  expect(sentLight()).toEqual([]);
  expect(shownAt('Light brightness')).toBe('41%');
  expect(text('Saved and applied.')).toBe(true);
  expect(text('restart')).toBe(false);
});

it.each([['de', 'Deutsch', false], ['ja', 'English', true]] as const)(
  'scenario_page_in_%s: proposes %s first, and says what the screen cannot show', async (lang, proposed, said) => {
    addPack(lang, lang === 'de' ? de : ja);
    setLang(lang);
    await openLight();
    const select = () => document.getElementById('display-text') as HTMLSelectElement;
    const options = () => [...select().options];
    expect(options()[1]!.text).toBe(proposed);
    expect(options().map(option => option.value).slice(1).sort()).toEqual(['cs', 'de', 'en', 'es', 'fr', 'hu', 'it', 'nl', 'pt']);
    // Only once Nova is to write.
    expect(text(de['installer.screen_no_cjk'])).toBe(false);
    expect(text(ja['installer.screen_no_cjk'])).toBe(false);
    await fireEvent.change(select(), { target: { value: options()[1]!.value } });
    expect(text(ja['installer.screen_no_cjk'])).toBe(said);
  });

it('shows no choice for a value of a newer unit, and sends only a chosen one', async () => {
  await openLight(lights(), 'xx');
  expect(writer().selectedIndex).toBe(-1);
  expect(saveScreen().disabled).toBe(true);
  expect(shownAt('Light brightness')).toBe('40%');
  await fireEvent.change(writer(), { target: { value: 'en' } });
  await fireEvent.submit(saveScreen().form!);
  await settle();
  expect(sentScreen()).toEqual([{ display_text: 'en', off_at_rest: true }]);
});

it('scenario_screen_stays_lit: offers the rest of the screen only when Nova writes it', async () => {
  await openLight();
  const rest = () => screen.queryByRole<HTMLInputElement>('checkbox', { name: 'Turn the screen off at rest' });
  expect(rest()).toBeNull();
  await fireEvent.change(writer(), { target: { value: 'fr' } });
  expect(rest()!.checked).toBe(true);
  await fireEvent.click(rest()!);
  await fireEvent.submit(saveScreen().form!);
  await settle();
  expect(sentScreen()).toEqual([{ display_text: 'fr', off_at_rest: false }]);
});
