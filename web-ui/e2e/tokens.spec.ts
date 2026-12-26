import { readFileSync } from 'node:fs';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';
import { expect, test } from '@playwright/test';

// scenario_design_tokens_add_no_asset: two assets, and the tokens apply under the A9 policy.
test('tokens apply with exactly two static assets, in both themes', async ({ page }) => {
  const urls: string[] = [];
  const problems: string[] = [];
  page.on('request', (r) => urls.push(new URL(r.url()).pathname));
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  await page.addInitScript(() =>
    document.addEventListener('securitypolicyviolation', (e) => console.error(`csp: ${e.violatedDirective}`)),
  );

  const { states } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
  const state = states.charging;
  let upgrades = 0;
  await page.route('/api/v1/state', route => route.fulfill({ json: state }));
  await page.routeWebSocket('/api/v1/events', socket => {
    upgrades++;
    socket.send(JSON.stringify({ type: 'state', state }));
  });

  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto('/');
  await expect(page.locator('h1')).toHaveText('Charging');
  await expect(page.getByRole('heading', { name: 'Charging now' })).toBeVisible();
  expect(await page.locator('.status-card').evaluate((e) => getComputedStyle(e).backgroundColor)).toBe('rgb(201, 243, 106)');
  expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBe('light');

  await page.emulateMedia({ colorScheme: 'dark' });
  await expect.poll(() => page.locator('.status-card').evaluate((e) => getComputedStyle(e).backgroundColor)).toBe('rgb(184, 231, 90)');

  expect(urls.sort()).toEqual(['/', '/api/v1/state', '/app.js']);
  expect(upgrades).toBe(1);
  expect(problems).toEqual([]);
});
