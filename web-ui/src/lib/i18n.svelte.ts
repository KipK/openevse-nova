// i18n (D11): flat dotted keys, `{name}` placeholders, plurals as `<key>.one` / `<key>.other`.
import en from '../locales/en.json';
import fr from '../locales/fr.json';
import { initialLang, storeLang, type Lang } from './prefs';

export type Messages = Record<string, string>;
export const locales: Record<Lang, Messages> = { en, fr };

let lang = $state<Lang>('en');

// Share one precision (a tenth at most) and one clock across screens.
const decimal = $derived(new Intl.NumberFormat(lang, { maximumFractionDigits: 1 }));
const clock = $derived(new Intl.DateTimeFormat(lang, { hour: 'numeric', minute: '2-digit', second: '2-digit' }));
const stamp = $derived(new Intl.DateTimeFormat(lang, { dateStyle: 'short', timeStyle: 'short' }));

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

export function setLang(next: Lang): void {
  lang = next;
  storeLang(next);
  document.documentElement.lang = next;
}

export function startLang(): void {
  lang = initialLang();
  document.documentElement.lang = lang;
}

function lookup(messages: Messages, locale: string, key: string, count: number | undefined): string | undefined {
  if (count !== undefined) {
    const category = new Intl.PluralRules(locale).select(count);
    return messages[`${key}.${category}`] ?? messages[`${key}.other`] ?? messages[key];
  }
  return messages[key];
}

/** Message for `key` in `l`: that locale, then English, then the key itself. A `count` param selects the plural form. */
export function translate(l: Lang, key: string, params?: Record<string, string | number>): string {
  const count = typeof params?.count === 'number' ? params.count : undefined;
  const text = lookup(locales[l], l, key, count) ?? lookup(locales.en, 'en', key, count) ?? key;
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
}

/** Reactive: reads the current language, so a template using it updates on a language change. */
export function t(key: string, params?: Record<string, string | number>): string {
  return translate(lang, key, params);
}
