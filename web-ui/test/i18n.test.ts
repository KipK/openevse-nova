import { afterEach, describe, expect, it, vi } from 'vitest';
import { formatNumber, formatTime, getLang, getLocale, locales, setLang, startLang, t, translate } from '../src/lib/i18n.svelte';
import en from '../src/locales/en.json';
import fr from '../src/locales/fr.json';
import { installFakeApi, json, networkError, silence, text, type Reply } from './fake';

const LANGS = ['en', 'fr'] as const;
const PLURAL = /\.(one|other)$/;

afterEach(() => {
  localStorage.clear();
});

describe('locale files', () => {
  it('uses password terminology in the UI while retaining the auth.pin key', () => {
    expect(en['auth.pin']).toBe('Installer password');
    expect(fr['auth.pin']).toBe('Mot de passe installateur');
    for (const messages of [en, fr]) {
      for (const text of Object.values(messages)) expect(text).not.toMatch(/\bPINs?\b/i);
    }
  });

  it('hold the same key set', () => {
    expect(Object.keys(fr).sort()).toEqual(Object.keys(en).sort());
  });

  it('use the same {placeholder} set for each key', () => {
    const placeholders = (text: string): string[] => [...new Set([...text.matchAll(/\{(\w+)\}/g)].map((m) => m[1]!))].sort();
    for (const [key, text] of Object.entries(en)) expect(placeholders((fr as Record<string, string>)[key] ?? ''), key).toEqual(placeholders(text));
  });

  it('hold only string values', () => {
    for (const messages of [en, fr]) for (const v of Object.values(messages)) expect(typeof v).toBe('string');
  });

  it('give every plural key both forms', () => {
    for (const messages of [en, fr]) {
      for (const key of Object.keys(messages).filter((k) => PLURAL.test(k))) {
        const base = key.replace(PLURAL, '');
        expect(messages, base).toHaveProperty([`${base}.one`]);
        expect(messages, base).toHaveProperty([`${base}.other`]);
      }
    }
  });
});

describe('t', () => {
  it('substitutes placeholders and leaves unknown ones visible', () => {
    locales.en['test.greet'] = 'Hello {name} {missing}';
    expect(translate('en', 'test.greet', { name: 'Ana' })).toBe('Hello Ana {missing}');
    delete locales.en['test.greet'];
  });

  // scenario_missing_french_key: fr -> en -> key
  it('falls back from French to English to the key', () => {
    locales.en['test.only_en'] = 'English only';
    expect(translate('fr', 'test.only_en')).toBe('English only');
    expect(translate('fr', 'test.nowhere')).toBe('test.nowhere');
    expect(translate('en', 'test.nowhere')).toBe('test.nowhere');
    delete locales.en['test.only_en'];
  });

  it('falls back to the English plural form for a plural key missing in French', () => {
    locales.en['test.files.one'] = '{count} file';
    locales.en['test.files.other'] = '{count} files';
    expect(translate('fr', 'test.files', { count: 2 })).toBe('2 files');
    delete locales.en['test.files.one'];
    delete locales.en['test.files.other'];
  });

  // Every plural key at 0, 1 and 2 in both locales; French puts 0 in `one` (F26).
  const bases = [...new Set(Object.keys(en).filter((k) => PLURAL.test(k)).map((k) => k.replace(PLURAL, '')))];
  it('has plural keys to test', () => {
    expect(bases.length).toBeGreaterThan(0);
  });
  describe.each(bases)('plural key %s', (base) => {
    it.each(LANGS)('renders at 0, 1 and 2 in %s', (lang) => {
      const [zero, one, two] = [0, 1, 2].map((count) => translate(lang, base, { count }));
      expect(zero).toBe(lang === 'fr' ? locales.fr![`${base}.one`]!.replace('{count}', '0') : locales.en[`${base}.other`]!.replace('{count}', '0'));
      expect(one).toBe(locales[lang]![`${base}.one`]!.replace('{count}', '1'));
      expect(two).toBe(locales[lang]![`${base}.other`]!.replace('{count}', '2'));
      for (const text of [zero, one, two]) expect(text).not.toMatch(/[{}]|\.one|\.other/);
    });
  });

  it('reads like French for 0, 1 and 2 networks', () => {
    expect([0, 1, 2].map((count) => translate('fr', 'scan.networks', { count }))).toEqual(['0 réseau', '1 réseau', '2 réseaux']);
    expect([0, 1, 2].map((count) => translate('en', 'scan.networks', { count }))).toEqual(['0 networks', '1 network', '2 networks']);
  });
});

describe('language choice', () => {
  it('uses the stored choice first', () => {
    localStorage.setItem('nova.lang', 'fr');
    startLang();
    expect(getLang()).toBe('fr');
    expect(document.documentElement.lang).toBe('fr');
  });

  it('follows the browser language when nothing is stored, English otherwise', () => {
    setNavigatorLanguage('fr-CA');
    startLang();
    expect(getLang()).toBe('fr');
    setNavigatorLanguage('sv-SE');
    startLang();
    expect(getLang()).toBe('en');
  });

  it('updates the shared decimal and clock formatters when the language changes', () => {
    for (const lang of ['en', 'fr', 'en'] as const) {
      setLang(lang);
      expect(formatNumber(12.3456)).toBe(lang === 'fr' ? '12,3' : '12.3');
      const clock = new Intl.DateTimeFormat(lang, { hour: 'numeric', minute: '2-digit', second: '2-digit' });
      expect(formatTime(123456)).toBe(clock.format(123456));
    }
  });

  it('switches t() and stores nova.lang', () => {
    setLang('en');
    expect(t('app.loading')).toBe('Loading…');
    setLang('fr');
    expect(t('app.loading')).toBe('Chargement…');
    expect(localStorage.getItem('nova.lang')).toBe('fr');
    setLang('en');
  });
});

describe('a language read from Nova', () => {
  const path = (code: string) => `/api/v1/languages/${code}`;
  async function start(code: 'nl' | 'cs' | 'pt', reply: Reply) {
    const fake = installFakeApi();
    fake.http.on('GET', path(code), reply);
    localStorage.setItem('nova.lang', code);
    await startLang();
    expect(fake.http.sent('GET', path(code))).toHaveLength(1);
    fake.uninstall();
  }

  afterEach(() => {
    vi.useRealTimers();
    for (const code of ['nl', 'cs', 'pt'] as const) delete locales[code];
  });

  it('is shown once its texts are there, for a browser that never chose', async () => {
    const fake = installFakeApi();
    fake.http.on('GET', path('nl'), json(200, { 'app.loading': 'Laden…' }));
    setNavigatorLanguage('nl-BE');
    const started = startLang();
    expect(getLang()).toBe('en');
    await started;
    expect([getLang(), document.documentElement.lang, t('app.loading')]).toEqual(['nl', 'nl', 'Laden…']);
    expect(localStorage.getItem('nova.lang')).toBeNull();
    fake.uninstall();
  });

  it.each<[string, Reply]>([
    ['Nova does not keep it', json(404, { error: { code: 'not_found' } })],
    ['the request fails', networkError()],
    ['the answer is not JSON', text(200, '<!DOCTYPE html>')],
    ['the answer is a list', json(200, ['Laden…'])],
    ['the answer is a number', json(200, 7)],
    ['the answer is null', json(200, null)],
    ['no text of the answer is known', json(200, { 'no.such': 'x', 'app.loading': 3 })],
  ])('leaves the page in English when %s, and the choice stored', async (_, reply) => {
    await start('nl', reply);
    expect([getLang(), document.documentElement.lang, t('app.loading')]).toEqual(['en', 'en', 'Loading…']);
    expect(localStorage.getItem('nova.lang')).toBe('nl');
  });

  it('is given up after 3 s', async () => {
    vi.useFakeTimers();
    const fake = installFakeApi();
    fake.http.on('GET', path('nl'), silence());
    localStorage.setItem('nova.lang', 'nl');
    let ended = false;
    void startLang().then(() => { ended = true; });
    await vi.advanceTimersByTimeAsync(2999);
    expect(ended).toBe(false);
    await vi.advanceTimersByTimeAsync(1);
    expect(ended).toBe(true);
    expect(getLang()).toBe('en');
    fake.uninstall();
  });

  it('shows English where the placeholders differ, and markup as characters', async () => {
    locales.en['test.max'] = 'Max {current} A';
    await start('nl', json(200, { 'test.max': 'Max {amps} A', 'app.loading': '<b>Laden</b>' }));
    expect(t('test.max', { current: 16 })).toBe('Max 16 A');
    expect(t('app.loading')).toBe('<b>Laden</b>');
    delete locales.en['test.max'];
  });

  it('keeps the plural forms that English lacks', async () => {
    await start('cs', json(200, { 'scan.networks.one': '{count} síť', 'scan.networks.few': '{count} sítě', 'scan.networks.other': '{count} sítí' }));
    expect([1, 2, 5].map(count => t('scan.networks', { count }))).toEqual(['1 síť', '2 sítě', '5 sítí']);
  });

  it('is the Portuguese of Portugal for Intl', async () => {
    await start('pt', json(200, { 'scan.networks.one': '{count} rede', 'scan.networks.other': '{count} redes' }));
    expect([getLang(), getLocale(), document.documentElement.lang]).toEqual(['pt', 'pt-PT', 'pt-PT']);
    // 0 is singular in Brazil only.
    expect(t('scan.networks', { count: 0 })).toBe('0 redes');
  });
});

function setNavigatorLanguage(language: string): void {
  Object.defineProperty(navigator, 'language', { value: language, configurable: true });
}
