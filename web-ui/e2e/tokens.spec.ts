import { expect, test } from '@playwright/test';

// scenario_design_tokens_add_no_asset: two assets, and the tokens apply under the A9 policy.
test('tokens apply with exactly two requests, in both themes', async ({ page }) => {
  const urls: string[] = [];
  const problems: string[] = [];
  page.on('request', (r) => urls.push(new URL(r.url()).pathname));
  page.on('console', (m) => m.type() === 'error' && problems.push(m.text()));
  await page.addInitScript(() =>
    document.addEventListener('securitypolicyviolation', (e) => console.error(`csp: ${e.violatedDirective}`)),
  );

  await page.emulateMedia({ colorScheme: 'light' });
  await page.goto('/');
  await expect(page.locator('h1')).toHaveText('OpenEVSE Nova');
  expect(await page.locator('main').evaluate((e) => getComputedStyle(e).backgroundColor)).toBe('rgb(255, 254, 250)');
  expect(await page.evaluate(() => document.documentElement.dataset.theme)).toBe('light');

  await page.emulateMedia({ colorScheme: 'dark' });
  await expect.poll(() => page.locator('main').evaluate((e) => getComputedStyle(e).backgroundColor)).toBe('rgb(25, 35, 38)');

  expect(urls.sort()).toEqual(['/', '/app.js']);
  expect(problems).toEqual([]);
});
