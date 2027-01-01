// i18n (D11): flat dotted keys, `{name}` placeholders, plurals as `<key>.one` / `<key>.other`.
import en from '../locales/en.json';
import { initialLang, storeLang, type Lang } from './prefs';

export type Messages = Record<string, string>;
/** English is in the image. Another language is here once its pack has been read from Nova. */
export const locales: Partial<Record<Lang, Messages>> & { en: Messages } = { en };

// Replaced, never changed: a pack read again for the language shown draws its texts too.
let shown = $state.raw<{ code: Lang }>({ code: 'en' });
const lang = $derived(shown.code);
// What this browser asks for, whether or not Nova keeps it.
let choice = $state<Lang>('en');
// What `Intl` is given: `pt` alone would mean Brazil.
const intl = (code: Lang) => code === 'pt' ? 'pt-PT' : code;
const locale = $derived(intl(lang));

// Share one precision (a tenth at most) and one clock across screens.
const decimal = $derived(new Intl.NumberFormat(locale, { maximumFractionDigits: 1 }));
const clock = $derived(new Intl.DateTimeFormat(locale, { hour: 'numeric', minute: '2-digit', second: '2-digit' }));
const stamp = $derived(new Intl.DateTimeFormat(locale, { dateStyle: 'short', timeStyle: 'short' }));

export function formatDate(ms: number): string {
  return stamp.format(ms);
}

export function formatNumber(value: number): string {
  return decimal.format(value);
}

export function formatTime(ms: number): string {
  return clock.format(ms);
}

export function getLang(): Lang {
  return lang;
}

export function getChoice(): Lang {
  return choice;
}

export function getLocale(): string {
  return locale;
}

/** The name of a language in that language, as the browser gives it. */
export function languageName(code: Lang): string {
  const name = new Intl.DisplayNames(code, { type: 'language' }).of(code)!;
  return name[0]!.toLocaleUpperCase(code) + name.slice(1);
}

const placeholders = (text: string) => [...new Set(text.match(/\{\w+\}/g))].sort().join();

/** Takes the texts of a pack whose key is an English one. One with other placeholders than the English text stays English. */
export function addPack(code: Lang, pack: unknown): boolean {
  const texts: Messages = {};
  for (const [key, text] of Object.entries(pack ?? {})) {
    // Some languages have plural forms that English lacks.
    const english = locales.en[key] ?? locales.en[key.replace(/\.(zero|two|few|many)$/, '.other')];
    if (typeof english === 'string' && typeof text === 'string') texts[key] = placeholders(text) === placeholders(english) ? text : english;
  }
  if (!Object.keys(texts).length) return false;
  locales[code] = texts;
  if (shown.code === code) shown = { code };
  return true;
}

/** Asks Nova for a language that it keeps. Anything else than its texts changes nothing. */
export async function loadPack(code: Lang, timeoutMs = 15_000): Promise<boolean> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), timeoutMs);
  try {
    const response = await fetch(`/api/v1/languages/${code}`, { signal: abort.signal, credentials: 'same-origin' });
    return response.ok && addPack(code, await response.json());
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

function show(code: Lang): void {
  shown = { code };
  document.documentElement.lang = intl(code);
}

/** The choice of this browser, for a language whose texts are here: English, or one that `loadPack` read. */
export function setLang(next: Lang): void {
  choice = next;
  storeLang(next);
  if (locales[next]) show(next);
}

/** Ends when the page can show its first text: in English if the language does not come within 3 s. */
export async function startLang(): Promise<void> {
  const wanted = (choice = initialLang());
  show('en');
  // At once when the texts are here.
  if (locales[wanted] || await loadPack(wanted, 3000)) show(wanted);
}

function lookup(messages: Messages, code: Lang, key: string, count: number | undefined): string | undefined {
  if (count !== undefined) {
    const category = new Intl.PluralRules(intl(code)).select(count);
    return messages[`${key}.${category}`] ?? messages[`${key}.other`] ?? messages[key];
  }
  return messages[key];
}

/** Message for `key` in `l`: that locale, then English, then the key itself. A `count` param selects the plural form. */
export function translate(l: Lang, key: string, params?: Record<string, string | number>): string {
  const count = typeof params?.count === 'number' ? params.count : undefined;
  const text = lookup(locales[l] ?? locales.en, l, key, count) ?? lookup(locales.en, 'en', key, count) ?? key;
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
}

/** Reactive: reads the current language, so a template using it updates on a language change. */
export function t(key: string, params?: Record<string, string | number>): string {
  // From `shown` itself: `lang` does not change when the same language gets other texts.
  return translate(shown.code, key, params);
}
