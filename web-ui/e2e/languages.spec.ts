import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

// The offer of a language and its Settings (m6-language-packs, D6). The preview server has the pack of French.
const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));

/** A charger on the home network that keeps `codes`, and takes what is added or removed. */
async function charger(page: Page, codes: string[]) {
  const kept = new Set(codes);
  const asked: string[] = [];
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  // Nova sends `info` again at each change of what it keeps.
  let send = () => {};
  await page.routeWebSocket('/api/v1/events', ws => {
    send = () => ws.send(JSON.stringify({ type: 'info', info: { ...info, network: { ...info.network, access_point: null },
      languages: [...kept].map(code => ({ code, version: info.build })) } }));
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
    send();
  });
  await page.route('/api/v1/languages/*', route => {
    const method = route.request().method();
    const code = route.request().url().split('/').pop()!;
    asked.push(`${method} ${code}`);
    if (method === 'PUT') kept.add(code);
    if (method === 'DELETE') kept.delete(code);
    if (method !== 'GET') {
      send();
      return route.fulfill({ status: method === 'PUT' ? 200 : 204 });
    }
    return kept.has(code) ? route.continue() : route.fulfill({ status: 404, json: { error: { code: 'not_found' } } });
  });
  return asked;
}

const fits = async (page: Page) => expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);

test.use({ viewport: { width: 320, height: 640 } });

test.describe('a browser in French', () => {
  test.use({ locale: 'fr-FR' });

  test('is offered French, and has it with the keyboard', async ({ page }) => {
    const asked = await charger(page, []);
    await page.goto('/');
    const french = page.getByRole('button', { name: 'Français', exact: true });
    await expect(french).toBeVisible();
    await expect(page.getByRole('button', { name: 'English', exact: true })).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await fits(page);
    await french.focus();
    await page.keyboard.press('Enter');
    await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
    await expect(french).toHaveCount(0);
    await expect(page.getByRole('heading', { level: 1 })).toBeFocused();
    expect(asked).toEqual(['GET fr', 'PUT fr', 'GET fr']);
  });

  test('keeps English once asked to', async ({ page }) => {
    await charger(page, []);
    await page.goto('/');
    await page.getByRole('button', { name: 'English', exact: true }).click();
    await page.reload();
    await expect(page.getByRole('link', { name: 'Settings' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Français', exact: true })).toHaveCount(0);
  });

  test('removes French in Settings', async ({ page }) => {
    const asked = await charger(page, ['fr']);
    await page.goto('/#settings');
    const remove = page.getByRole('button', { name: 'Retirer Français', exact: true });
    await expect(remove).toBeVisible();
    expect((await remove.boundingBox())!.height).toBeGreaterThanOrEqual(44);
    await fits(page);
    await remove.click();
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    await expect(page.getByRole('combobox', { name: 'Language' })).toBeFocused();
    await expect(page.getByRole('button', { name: /^(Remove|Français)/ })).toHaveCount(0);
    expect(asked).toEqual(['GET fr', 'DELETE fr']);
  });
});

test('Settings names the languages, each in its own', async ({ page }) => {
  await charger(page, []);
  await page.goto('/#settings');
  await expect(page.getByRole('combobox', { name: 'Language' }).locator('option')).toHaveText(
    ['English', 'Français', 'Español', 'Deutsch', 'Čeština', 'Nederlands', 'Italiano', 'Português', '中文', '日本語', '한국어', 'Magyar']);
  await fits(page);
});

// The preview server has French only: the other packs are the files.
for (const code of ['en', 'fr', 'es', 'de', 'cs', 'nl', 'it', 'pt', 'zh', 'ja', 'ko', 'hu']) {
  test(`no page scrolls sideways at 320 px, ${code}`, async ({ page }) => {
    await page.addInitScript(lang => localStorage.setItem('nova.lang', lang), code);
    await charger(page, [code]);
    if (code !== 'en') {
      const pack = readFileSync(new URL(`../src/locales/${code}.json`, import.meta.url), 'utf8');
      await page.route(`/api/v1/languages/${code}`, route => route.fulfill({ body: pack, contentType: 'application/json' }));
    }
    await page.goto('/#settings');
    await expect(page.locator('html')).toHaveAttribute('lang', code === 'pt' ? 'pt-PT' : code);
    const links = await page.locator('main a[href^="#"]').evaluateAll(all => all.map(link => link.getAttribute('href')!));
    expect(links.length).toBeGreaterThan(10);
    for (const route of ['#charge', '#history', '#settings', ...links]) {
      await page.goto('/' + route);
      await expect(page.locator('main h1')).toBeVisible();
      await page.waitForLoadState('networkidle');
      expect(await page.evaluate(() => document.documentElement.scrollWidth), route).toBeLessThanOrEqual(320);
    }
  });
}
