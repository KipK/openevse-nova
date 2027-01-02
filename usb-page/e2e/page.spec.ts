import { expect, test, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { app, head, version } from '../test/images';
import type { Setup } from './fake-esptool';

const axeSource = readFileSync(createRequire(import.meta.url).resolve('axe-core/axe.min.js'), 'utf8');
const site = 'https://nova.test/openevse-nova/';
const mime: Record<string, string> = { html: 'text/html', js: 'text/javascript', css: 'text/css', txt: 'text/plain', json: 'application/json' };

interface Options { dist?: string; latest?: object; heads?: boolean; setup?: Setup; serial?: boolean }

/** Opens the page as the site would serve it; returns what went wrong: other origins, CSP refusals, errors. */
async function open(page: Page, { dist = 'dist-e2e', latest = { stable: 'v1.0.0', development: 'abc1234' }, heads = true, setup = {}, serial = true }: Options = {}) {
  const wrong: string[] = [];
  page.on('console', (message) => message.type() === 'error' && wrong.push(message.text()));
  page.on('pageerror', (error) => wrong.push(String(error)));
  await page.route('**/*', async (route) => {
    const url = route.request().url();
    if (!url.startsWith(site)) {
      wrong.push(url);
      return route.abort();
    }
    let path = url.slice(site.length);
    let body: Buffer | string | undefined;
    if (path === 'latest.json') body = JSON.stringify(latest);
    else if (path.startsWith('firmware/')) {
      const bytes = version(heads)[path.split('/')[2]!];
      body = bytes && Buffer.from(bytes);
    } else if (path.startsWith('install/')) {
      path = path.slice('install/'.length) || 'index.html';
      body = readFileSync(new URL(`../${dist}/${path}`, import.meta.url));
    }
    return body === undefined ? route.fulfill({ status: 404 }) : route.fulfill({ body, contentType: mime[path.split('.').pop()!] ?? 'application/octet-stream' });
  });
  await page.addInitScript(({ setup, serial }) => {
    (window as unknown as { __fake: unknown }).__fake = setup;
    const value = { requestPort: async () => ({ open: async () => { throw new Error('port busy'); }, getInfo: () => ({}) }) };
    if (serial) Object.defineProperty(Navigator.prototype, 'serial', { configurable: true, get: () => value });
    else delete (Navigator.prototype as { serial?: unknown }).serial;
  }, { setup, serial });
  await page.goto(`${site}install/`);
  return wrong;
}

const nova = (): Setup => ({ regions: [[0, [...head(4)]], [0x10000, [...app('0.0.0+v0.9.0')]]] });

async function sound(page: Page) {
  await page.evaluate(axeSource);
  const violations = await page.evaluate(async () =>
    (await (window as unknown as { axe: { run(): Promise<{ violations: { id: string; nodes: { target: string[] }[] }[] }> } }).axe.run())
      .violations.map((v) => `${v.id} ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`));
  expect(violations).toEqual([]);
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
}

async function connect(page: Page, words = { tick: /out of the charger/, action: 'Choose the port and connect' }) {
  await page.getByRole('checkbox', { name: words.tick }).check();
  await page.getByRole('button', { name: words.action }).click();
}

for (const lang of [
  { locale: 'en-GB', title: 'Install Nova by USB', tick: /out of the charger/, action: 'Choose the port and connect', update: 'Update, keep my settings', full: 'New installation', yes: 'Erase and install', done: 'Done' },
  { locale: 'fr-FR', title: 'Installer Nova par USB', tick: /sortie de la borne/, action: 'Choisir le port et se connecter', update: 'Mettre à jour en gardant mes réglages', full: 'Nouvelle installation', yes: 'Effacer et installer', done: 'Terminé' },
]) {
  for (const colorScheme of ['light', 'dark'] as const) {
    for (const width of [360, 1280]) {
      test.describe(`${lang.locale} ${colorScheme} ${width}px`, () => {
        test.use({ locale: lang.locale, colorScheme, viewport: { width, height: 800 } });
        test('installs from zero', async ({ page }) => {
          const wrong = await open(page);
          await expect(page.getByRole('heading', { level: 1 })).toHaveText(lang.title);
          const action = page.getByRole('button', { name: lang.action });
          await expect(action).toBeDisabled(); // safety first
          await sound(page);
          await connect(page, lang);
          const update = page.getByRole('button', { name: lang.update });
          await expect(update).toBeDisabled(); // an empty board
          await sound(page);
          await page.getByRole('button', { name: lang.full }).click();
          await sound(page);
          await page.getByRole('button', { name: lang.yes }).click();
          await expect(page.getByRole('heading', { name: lang.done })).toBeVisible();
          await page.locator('summary').click();
          await sound(page);
          expect(wrong).toEqual([]);
        });
      });
    }
  }
}

test('updates a Nova board, with the channels that exist', async ({ page }) => {
  const wrong = await open(page, { setup: nova() });
  await expect(page.getByRole('combobox', { name: 'Version' }).locator('option')).toHaveText(['Stable – v1.0.0', 'Development (for testers) – abc1234']);
  await connect(page);
  await expect(page.getByText('Nova 0.0.0+v0.9.0')).toBeVisible();
  await page.getByRole('button', { name: 'Update, keep my settings' }).click();
  await expect(page.getByText('Your Nova settings were kept.')).toBeVisible();
  expect(wrong).toEqual([]);
});

test('keeps the board after a download that failed, and after a cancelled confirmation', async ({ page }) => {
  await open(page, { setup: nova() });
  await connect(page);
  await page.getByRole('button', { name: 'New installation' }).click();
  await page.getByRole('button', { name: 'Cancel' }).click();
  await page.route('**/nova-esp32.bin', (route) => route.fulfill({ body: 'damaged' }), { times: 1 });
  await page.getByRole('button', { name: 'Update, keep my settings' }).click();
  await expect(page.getByRole('alert')).toContainText('Nothing was written');
  await expect(page.getByRole('alert')).not.toContainText('GPIO0');
  await page.getByRole('button', { name: 'Back to the choices' }).click();
  await page.getByRole('button', { name: 'Update, keep my settings' }).click();
  await expect(page.getByText('Your Nova settings were kept.')).toBeVisible();
  await expect(page.getByText('If it does not start, do a new installation.')).toBeVisible();
});

test('says which warning fits what the board holds', async ({ page }) => {
  await open(page, { setup: { regions: [[0, [...head(4)]], [0x10000, [...app('1', 'arduino-lib-builder')]]] } });
  await connect(page);
  await expect(page.getByText(/settings of the present firmware are not carried over/)).toBeVisible();
  await page.getByRole('button', { name: 'Update, keep my settings' }).click();
  await expect(page.getByRole('heading', { name: 'Done' })).toBeVisible();
  await expect(page.getByText('Your Nova settings were kept.')).toHaveCount(0);
});

test('warns before an older version', async ({ page }) => {
  await open(page, { setup: { regions: [[0, [...head(4)]], [0x10000, [...app('0.0.0+v1.1.0')]]] } });
  await connect(page);
  await expect(page.getByText(/may be an older version/)).toBeVisible();
});

test('says what state the board is in after a cut, and starts again', async ({ page }) => {
  await open(page, { setup: { ...nova(), failAt: 'write@10000' } });
  await connect(page);
  await page.getByRole('button', { name: 'Update, keep my settings' }).click();
  await expect(page.getByRole('alert')).toContainText('Your settings are untouched');
  await expect(page.getByRole('alert')).toContainText('First put the board in installation mode again.');
  await sound(page);
  await page.getByRole('button', { name: 'Start again' }).click();
  await expect(page.getByRole('button', { name: 'Choose the port and connect' })).toBeEnabled();
});

test('offers an old version without heads only as an update', async ({ page }) => {
  await open(page, { setup: nova(), heads: false });
  await connect(page);
  await expect(page.getByRole('button', { name: 'Update, keep my settings' })).toBeEnabled();
  await expect(page.getByRole('button', { name: 'New installation' })).toBeDisabled();
});

test('refuses another flash size', async ({ page }) => {
  await open(page, { setup: { flashMB: 8 } });
  await connect(page);
  await expect(page.getByRole('alert')).toContainText('4 MB or 16 MB');
});

test('changes language from the list and keeps nothing in the browser', async ({ page }) => {
  await open(page);
  await page.getByRole('combobox', { name: 'Language' }).selectOption('fr');
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Installer Nova par USB');
  await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
  await expect(page.getByRole('link', { name: 'Installer plutôt par commandes (guide)' })).toHaveAttribute('href', /\/fr\/install-usb\.md$/);
  expect(await page.evaluate(() => [localStorage.length, sessionStorage.length, document.cookie])).toEqual([0, 0, '']);
});

test('without Web Serial, names the browsers and the guide', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 700 });
  const wrong = await open(page, { dist: 'dist', serial: false });
  await expect(page.getByRole('alert')).toContainText('Chrome, Edge or Opera');
  await expect(page.getByRole('button')).toHaveCount(0);
  await sound(page);
  expect(wrong).toEqual([]);
});

test('the built page runs esptool-js under its policy, from its own origin alone', async ({ page }) => {
  const wrong = await open(page, { dist: 'dist' });
  await connect(page);
  await expect(page.getByRole('alert')).toContainText('No answer from the board');
  await page.locator('summary').click();
  await expect(page.locator('pre')).toContainText('port busy');
  expect(wrong).toEqual([]);
});
