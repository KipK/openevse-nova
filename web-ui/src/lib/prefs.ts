// The only module that touches browser storage (lint, I4): language and theme, neither a secret.
export type Lang = 'en' | 'fr';
export type ThemeChoice = 'auto' | 'light' | 'dark';

const LANG_KEY = 'nova.lang';
const THEME_KEY = 'nova.theme';

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null; // storage blocked: the choice just does not persist
  }
}

function write(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // storage blocked or full: keep the choice for this page only
  }
}

/** Stored choice, else the browser language when French, else English (D11). */
export function initialLang(): Lang {
  const stored = read('nova.lang');
  if (stored === 'en' || stored === 'fr') return stored;
  return (navigator.language ?? '').toLowerCase().startsWith('fr') ? 'fr' : 'en';
}

export function storeLang(lang: Lang): void {
  write(LANG_KEY, lang);
}

export function initialTheme(): ThemeChoice {
  const stored = read('nova.theme');
  return stored === 'light' || stored === 'dark' ? stored : 'auto';
}

export function storeTheme(choice: ThemeChoice): void {
  write(THEME_KEY, choice);
}
