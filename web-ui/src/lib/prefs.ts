// The only module that touches browser storage (lint, I4): language and theme, and the installer token, which is a secret
// and stays in the storage of this tab. Never the PIN or a password.
// Every call names its key as a literal so the lint can check it.
export type Lang = 'en' | 'fr';
export type ThemeChoice = 'auto' | 'light' | 'dark';

/** The session token as Nova issues it. */
export const tokenFormat = /^[0-9a-f]{32}$/;

/** A blocked or full storage just means the choice does not persist. */
function safe<T>(action: () => T, fallback: T): T {
  try {
    return action();
  } catch {
    return fallback;
  }
}

/** Stored choice, else the browser language when French, else English (D11). */
export function initialLang(): Lang {
  const stored = safe(() => localStorage.getItem('nova.lang'), null);
  if (stored === 'en' || stored === 'fr') return stored;
  return (navigator.language ?? '').toLowerCase().startsWith('fr') ? 'fr' : 'en';
}

export function storeLang(lang: Lang): void {
  safe(() => localStorage.setItem('nova.lang', lang), undefined);
}

export function initialTheme(): ThemeChoice {
  const stored = safe(() => localStorage.getItem('nova.theme'), null);
  return stored === 'light' || stored === 'dark' ? stored : 'auto';
}

export function storeTheme(choice: ThemeChoice): void {
  safe(() => localStorage.setItem('nova.theme', choice), undefined);
}

/** The installer token kept by this tab, so that a reload does not ask for the PIN. Nova ends the session, not the page. */
export function storedToken(): string | null {
  const token = safe(() => sessionStorage.getItem('nova.session'), null);
  return token !== null && tokenFormat.test(token) ? token : null;
}

export function storeToken(token: string | null): void {
  safe(() => token === null ? sessionStorage.removeItem('nova.session') : sessionStorage.setItem('nova.session', token), undefined);
}
