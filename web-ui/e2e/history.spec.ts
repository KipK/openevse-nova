import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const at = (month: number, day: number, hour: number) => Date.UTC(2027, month - 1, day, hour, 30) / 1000;
// The widest line has no date, a large energy and a long time.
const sessions = { started_at_s: [at(9, 28, 23), null, at(5, 3, 23)], charge_time_s: [7510, 90000, 2400], energy_wh: [12345, 12400, 3100] };

for (const [lang, locale, texts] of [
  ['fr', 'fr-FR', ['Date inconnue', '12,4 kWh', '25:00:00', '04/05/2027 01:30']],
  ['en', 'en-US', ['Unknown date', '12.4 kWh', '25:00:00', '5/4/27, 1:30 AM']],
] as const) {
  for (const colorScheme of ['light', 'dark'] as const) {
    test(`history at 320 px, ${lang}, ${colorScheme}`, async ({ browser, baseURL }) => {
      const page = await browser.newPage({ baseURL, viewport: { width: 320, height: 640 }, colorScheme, locale,
        timezoneId: 'Europe/Paris', bypassCSP: true });
      try {
        await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
        await page.route('/api/v1/history', route => route.fulfill({ json: sessions }));
        await page.routeWebSocket('/api/v1/events', ws => {
          ws.send(JSON.stringify({ type: 'state', state: states.charging }));
          ws.send(JSON.stringify({ type: 'info', info }));
        });
        await page.goto('/#history');
        for (const text of texts) await expect(page.getByText(text, { exact: true })).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
        await page.screenshot({ path: `test-results/screens/history-${lang}-320-${colorScheme}.png`, fullPage: true });
        // Each session is one line.
        const heights = await page.getByRole('listitem').evaluateAll(rows => rows.map(row => row.getBoundingClientRect().height));
        expect(Math.max(...heights)).toBeLessThan(44);
        const violations = await page.evaluate(async source => {
          // The page's CSP refuses an added script: evaluate axe in the test's own world.
          new Function(source)();
          return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
        }, axe.source);
        expect(violations).toEqual([]);
      } finally {
        await page.close();
      }
    });
  }
}
