// Resolves the theme choice to data-theme on <html>; tokens.css holds one light and one dark set.
import { initialTheme, storeTheme, type ThemeChoice } from './prefs';

const query = '(prefers-color-scheme: dark)';
let choice: ThemeChoice = 'auto';

function apply(): void {
  const dark = choice === 'dark' || (choice === 'auto' && matchMedia(query).matches);
  document.documentElement.dataset.theme = dark ? 'dark' : 'light';
}

export function getTheme(): ThemeChoice {
  return choice;
}

export function setTheme(next: ThemeChoice): void {
  choice = next;
  storeTheme(next);
  apply();
}

export function startTheme(): void {
  choice = initialTheme();
  apply();
  matchMedia(query).addEventListener('change', apply);
}
