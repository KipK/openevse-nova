// The languages that Nova keeps, from the page (m6-language-packs, D5 and D6): the offer, Settings, and an update.
import { cleanup, fireEvent, render, screen } from '@testing-library/svelte';
import { tick } from 'svelte';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import App from '../src/App.svelte';
import { getLang, locales, startLang } from '../src/lib/i18n.svelte';
import { chooseLanguage } from '../src/lib/languages.svelte';
import { apiError, infoFixture, installFakeApi, json, stateFixture, type FakeApi, type Reply } from './fake';

const path = (code: string) => `/api/v1/languages/${code}`;
const german = json(200, { 'nav.settings': 'Einstellungen', 'charge.title': 'Laden', 'lang.remove': '{name} entfernen' });
const newGerman = json(200, { 'charge.title': 'Aufladen' });
const stored = json(200);
let fake: FakeApi;

const advance = (ms = 0) => vi.advanceTimersByTimeAsync(ms);
const offer = () => screen.queryByRole('button', { name: 'Deutsch' });
const puts = (code = 'de') => fake.http.sent('PUT', path(code)).length;
const said = () => screen.queryAllByRole('status').map(status => status.textContent).join('');
const title = () => screen.getByRole('heading', { level: 1 });

function info(languages?: { code: string; version: string }[], network: object = {}) {
  const base = infoFixture();
  return { ...base, languages, network: { ...base.network, access_point: null, ...network } };
}

/** A page whose browser asks for German, which Nova does not have, then `sent` as the `info` of the stream. */
async function open(sent: ReturnType<typeof info>, state = 'modeOff', hash = '') {
  history.replaceState(null, '', '/' + hash);
  localStorage.setItem('nova.lang', 'de');
  fake.http.on('GET', '/api/v1/state', json(200, stateFixture(state)));
  void startLang();
  await advance();
  render(App);
  await advance();
  fake.ws.last.accept();
  fake.ws.last.sendState(stateFixture(state));
  fake.ws.last.sendInfo(sent);
  await tick();
}

/** What Nova sends at each change of what it keeps. */
async function keeps(...codes: string[]) {
  fake.ws.last.sendInfo(info(codes.map(code => ({ code, version: infoFixture().build }))));
  await advance();
}

async function press(name: string) {
  await fireEvent.click(screen.getByRole('button', { name }));
  await advance();
}

beforeEach(() => {
  vi.useFakeTimers();
  vi.spyOn(window, 'scrollTo').mockImplementation(() => {});
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue('visible');
  delete locales.de;
  fake = installFakeApi();
});

/** What Nova answers to the first read at the start: German is not kept. */
const notKept = apiError(404, 'not_found');
const downloads = (reply: Reply, ...more: Reply[]) => fake.http.on('PUT', path('de'), reply, ...more);
const reads = (...replies: Reply[]) => fake.http.on('GET', path('de'), ...replies);

afterEach(async () => {
  cleanup();
  await advance(120_000);
  fake.uninstall();
  history.replaceState(null, '', '/');
  localStorage.clear();
  // English, and no request left to speak of.
  await chooseLanguage('en', false);
  vi.restoreAllMocks();
  vi.useRealTimers();
});

describe('the offer', () => {
  beforeEach(() => reads(notKept, german));

  it.each([
    ['through the setup network', info([], { access_point: { ssid: 'nova', clients: 1 } })],
    ['without a home network', info([], { station: null })],
    ['while Nova still reads what it keeps', info(undefined)],
    ['when Nova keeps it', info([{ code: 'de', version: infoFixture().build }])],
  ])('is not made %s', async (_, sent) => {
    await open(sent);
    expect(offer()).toBeNull();
  });

  it('adds the language, and shows it only once its texts are here', async () => {
    await open(info([]));
    downloads(stored);
    expect(screen.getByRole('button', { name: 'English' })).toBeTruthy();
    await press('Deutsch');
    await advance();
    expect(puts()).toBe(1);
    expect([getLang(), offer()]).toEqual(['de', null]);
    expect(screen.getByRole('heading', { level: 1, name: 'Laden' })).toBeTruthy();
    expect(localStorage.getItem('nova.lang')).toBe('de');
  });

  it('has its status before it says anything, so that it is announced', async () => {
    await open(info([]));
    const status = screen.getByRole('status');
    expect(status.textContent).toBe('');
    downloads(json(200, undefined, 20_000));
    await press('Deutsch');
    expect(status.textContent).toBe('Downloading…');
    await advance(20_000);
  });

  it.each(['Deutsch', 'English'])('gives the focus to the page heading once it goes after %s', async name => {
    await open(info([]));
    downloads(stored);
    await press(name);
    await advance();
    expect([offer(), document.activeElement]).toEqual([null, title()]);
  });

  it('stays in English while the pack is read', async () => {
    await open(info([]));
    downloads(json(200, undefined, 20_000));
    await press('Deutsch');
    expect([getLang(), said()]).toEqual(['en', 'Downloading…']);
    await advance(20_000);
    expect([getLang(), said()]).toEqual(['de', '']);
  });

  it.each([
    ['during a charge with MQTT', apiError(409, 'charge_in_progress'), 'Try again after the charge.'],
    ['without the name of the site', apiError(502, 'download_failed', { reason: 'dns' }), 'The charger cannot reach the Internet.'],
    ['with a file that is not there', apiError(502, 'download_failed', { reason: 'not_published' }), 'The download failed.'],
    ['with three kept', apiError(409, 'languages_full'), 'Remove a language first.'],
    ['after too many', apiError(409, 'too_soon', { retry_after_s: 900 }), 'Too many tries. Try again later.'],
  ])('says %s at once why, and asks no more', async (_, reply, text) => {
    await open(info([]));
    downloads(reply);
    await press('Deutsch');
    expect([getLang(), said()]).toEqual(['en', text]);
    await advance(70_000);
    expect(puts()).toBe(1);
    expect(offer()!.getAttribute('aria-disabled')).toBe('false');
  });

  it.each([
    ['busy', 503, 'Charger busy. Try again.'],
    ['clock_not_set', 409, 'The charger cannot reach the Internet.'],
    ['image_not_confirmed', 409, 'The download failed.'],
  ])('asks again every 10 s for 60 s on %s', async (code, status, text) => {
    await open(info([]));
    downloads(apiError(status, code));
    await press('Deutsch');
    await advance(59_000);
    expect([puts(), said()]).toEqual([6, 'Downloading…']);
    await advance(11_000);
    expect([puts(), said()]).toEqual([7, text]);
  });

  it('keeps the focus on the button pressed', async () => {
    await open(info([]));
    downloads(apiError(409, 'languages_full', undefined));
    (offer() as HTMLButtonElement).focus();
    await press('Deutsch');
    expect(document.activeElement).toBe(offer());
  });

  it('never comes back once English is picked, and that stops the asking', async () => {
    await open(info([]));
    downloads(apiError(503, 'busy'));
    await press('Deutsch');
    await press('English');
    await advance(30_000);
    expect([puts(), offer(), localStorage.getItem('nova.lang')]).toEqual([1, null, 'en']);
  });
});

it('does not call a language added when its texts do not come', async () => {
  reads(notKept);
  await open(info([]));
  downloads(stored);
  await press('Deutsch');
  expect([getLang(), said()]).toEqual(['en', 'The download failed.']);
});

describe('a kept language that did not come at the start', () => {
  const kept = info([{ code: 'de', version: infoFixture().build }]);

  it('is read again, without an offer', async () => {
    reads(apiError(503, 'busy'), apiError(503, 'busy'), german);
    await open(kept);
    expect([getLang(), offer()]).toEqual(['en', null]);
    await advance(5000);
    expect([getLang(), title().textContent, puts()]).toEqual(['de', 'Laden', 0]);
  });

  it('is not asked for without end', async () => {
    reads(apiError(503, 'busy'));
    await open(kept);
    await advance(60_000);
    fake.ws.last.sendInfo({ ...kept, hostname: 'other' });
    await advance(60_000);
    expect([getLang(), fake.http.sent('GET', path('de')).length]).toEqual(['en', 4]);
  });
});

it('stays while the pack just stored is read, and says that it did not come', async () => {
  reads(notKept, apiError(503, 'busy'));
  await open(info([]));
  downloads(json(200, undefined, 1000));
  await press('Deutsch');
  await keeps('de');
  expect([offer()!.getAttribute('aria-disabled'), said()]).toEqual(['true', 'Downloading…']);
  await advance(20_000);
  expect([getLang(), said()]).toEqual(['en', 'The download failed.']);
  // Its own read, then three more, and no more.
  await advance(60_000);
  expect([fake.http.sent('GET', path('de')).length, puts()]).toEqual([5, 1]);
});

it('shows HTML in a text as characters', async () => {
  reads(json(200, { 'charge.title': '<b>Laden</b>' }));
  await open(info([{ code: 'de', version: infoFixture().build }]));
  expect([title().textContent, title().querySelector('b')]).toEqual(['<b>Laden</b>', null]);
});

describe('Settings', () => {
  const select = () => screen.getByRole<HTMLSelectElement>('combobox', { name: /Language|Sprache/ });
  const pick = async (code: string) => {
    await fireEvent.change(select(), { target: { value: code } });
    await advance();
  };

  it('lists the languages, each in its own', async () => {
    reads(notKept);
    await open(info([]), 'modeOff', '#settings');
    expect([...select().options].map(option => option.text)).toEqual(
      ['English', 'Français', 'Español', 'Deutsch', 'Čeština', 'Nederlands', 'Italiano', 'Português', '中文', '日本語', '한국어', 'Magyar']);
    expect(screen.getByRole('button', { name: 'Help: Language' })).toBeTruthy();
  });

  it('reads a kept language without a download, and removes it: English, without an offer', async () => {
    reads(notKept, german);
    await open(info([{ code: 'de', version: infoFixture().build }]), 'modeOff', '#settings');
    await pick('de');
    expect([getLang(), puts()]).toEqual(['de', 0]);
    fake.http.on('DELETE', path('de'), json(204));
    await press('Deutsch entfernen');
    expect(document.activeElement).toBe(select());
    await keeps();
    expect([getLang(), offer(), localStorage.getItem('nova.lang')]).toEqual(['en', null, 'en']);
    expect(screen.queryByRole('button', { name: /^Remove/ })).toBeNull();
  });

  it('adds one that is not kept, then has its button', async () => {
    reads(notKept, german);
    await open(info([]), 'modeOff', '#settings');
    downloads(stored);
    await pick('de');
    expect([getLang(), puts()]).toEqual(['de', 1]);
    await keeps('de');
    expect(screen.getByRole('button', { name: 'Deutsch entfernen' })).toBeTruthy();
  });

  it('says to remove one of three, then adds the one asked for', async () => {
    reads(notKept);
    fake.http.on('GET', path('es'), json(200, { 'charge.title': 'Carga' }));
    fake.http.on('PUT', path('es'), apiError(409, 'languages_full'), stored);
    await open(info(['fr', 'it', 'nl'].map(code => ({ code, version: infoFixture().build }))), 'modeOff', '#settings');
    await pick('es');
    expect(said()).toBe('Remove a language first.');
    fake.http.on('DELETE', path('it'), json(204));
    await press('Remove Italiano');
    await keeps('fr', 'nl');
    await pick('es');
    expect([getLang(), puts('es')]).toEqual(['es', 2]);
    delete locales.es;
  });

  it('says a failure once, even with the offer above, and no more once another page added the language', async () => {
    reads(notKept);
    fake.http.on('PUT', path('es'), apiError(502, 'download_failed', { reason: 'dns' }));
    await open(info([]), 'modeOff', '#settings');
    await pick('es');
    expect(screen.getAllByText('The charger cannot reach the Internet.')).toHaveLength(1);
    await keeps('es');
    expect(said()).toBe('');
  });

  it('says once what the offer asked for', async () => {
    reads(notKept);
    await open(info([]), 'modeOff', '#settings');
    downloads(apiError(409, 'languages_full'));
    await press('Deutsch');
    expect(screen.getAllByText('Remove a language first.')).toHaveLength(1);
  });

  it('keeps the focus on the list during a download, and ignores another choice', async () => {
    reads(notKept, german);
    await open(info([]), 'modeOff', '#settings');
    downloads(json(200, undefined, 1000));
    const list = select();
    list.focus();
    await pick('de');
    await pick('fr');
    expect([document.activeElement, list.value, list.getAttribute('aria-disabled')]).toEqual([list, 'de', 'true']);
    await advance(1000);
  });

  it('says that a removal failed, not a download', async () => {
    reads(notKept);
    await open(info([{ code: 'it', version: infoFixture().build }]), 'modeOff', '#settings');
    fake.http.on('DELETE', path('it'), apiError(500, 'internal'));
    await press('Remove Italiano');
    expect(screen.getByRole('alert').textContent).toBe('Request failed. Please try again later.');
  });

  it('goes back to its language when the addition fails', async () => {
    reads(notKept);
    await open(info([]), 'modeOff', '#settings');
    downloads(apiError(409, 'languages_full'));
    await pick('de');
    expect([select().value, said()]).toEqual(['en', 'Remove a language first.']);
  });
});

describe('a language of a former version', () => {
  const old = info([{ code: 'de', version: 'v0.9.0' }]);
  beforeEach(() => {
    reads(german, newGerman);
  });

  it('is downloaded again, once per load, and shows its new texts', async () => {
    downloads(json(200, undefined, 1000));
    await open(old);
    expect(title().textContent).toBe('Laden');
    await advance(1000);
    expect([puts(), title().textContent]).toEqual([1, 'Aufladen']);
    fake.ws.last.sendInfo({ ...old, hostname: 'other' });
    await advance();
    expect(puts()).toBe(1);
  });

  it('waits for the end of a charge', async () => {
    downloads(stored);
    await open(old, 'charging');
    await advance(1000);
    expect(puts()).toBe(0);
    fake.ws.last.sendState(stateFixture('modeOff'));
    await advance();
    expect(puts()).toBe(1);
  });

  const updating = { ...stateFixture('modeOff'), firmware_update: { received_bytes: 0, total_bytes: 1000 } };

  it('asks for nothing during an update', async () => {
    downloads(stored);
    fake.http.on('GET', '/api/v1/state', json(200, updating));
    await open(old, 'charging');
    fake.ws.last.sendState(updating);
    await advance(30_000);
    expect(puts()).toBe(0);
  });

  it.each<[string, () => void]>([
    ['a charge starts', () => fake.ws.last.sendState(stateFixture('charging'))],
    ['an update starts', () => fake.ws.last.sendState(updating)],
    ['the language is removed', () => fake.ws.last.sendInfo(info([]))],
    ['another page has had it stored', () => fake.ws.last.sendInfo(info([{ code: 'de', version: infoFixture().build }]))],
  ])('is not asked for again once %s between two tries', async (_, change) => {
    downloads(apiError(503, 'busy'));
    await open(old);
    change();
    await advance(30_000);
    expect(puts()).toBe(1);
  });

  it('is read again once another page has brought it to the version', async () => {
    downloads(apiError(503, 'busy'));
    await open(old);
    await keeps('de');
    await advance(30_000);
    expect([puts(), title().textContent]).toEqual([1, 'Aufladen']);
  });

  it('says nothing when it fails', async () => {
    downloads(apiError(502, 'download_failed', { reason: 'dns' }));
    await open(old, 'modeOff', '#settings');
    expect([puts(), screen.getByRole('status').textContent, getLang()]).toEqual([1, '', 'de']);
  });
});
