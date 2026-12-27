import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const hostile = '<img src=x onerror=window.x=1>';
const networks = [
  { ssid: 'Maison', rssi_dbm: -52, open: false },
  { ssid: 'Café invité', rssi_dbm: -73, open: true },
];

async function prepare(page: Page, locale: 'fr' | 'en', outcome: 'list' | 'busy' | 'scan_failed' | 'hostile') {
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
    ws.send(JSON.stringify({ type: 'info', info }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/system', route => route.fulfill({ json: {
    nominal_voltage_mv: 230000, hostname: 'nova-garage', extra_host_names: [], wifi_ssid: 'Maison',
    wifi_psk_set: true, sntp_server: 'pool.ntp.org',
  } }));
  await page.route('/api/v1/installer/host-names', route => route.fulfill({ json: { extra_host_names: [] } }));
  await page.route('/api/v1/installer/wifi-scan', route => {
    if (outcome === 'busy' || outcome === 'scan_failed') {
      return route.fulfill({ status: 503, json: { error: { code: outcome } } });
    }
    const result = outcome === 'hostile' ? [{ ssid: hostile, rssi_dbm: -63, open: true }] : networks;
    return route.fulfill({ json: { networks: result } });
  });
  const response = await page.goto('/#wifi');
  await page.locator('input[type=password]').fill('novatest42');
  const french = locale === 'fr';
  await page.getByRole('button', { name: french ? 'Déverrouiller' : 'Unlock', exact: true }).click();
  await page.getByRole('button', { name: french ? 'Rechercher des réseaux' : 'Scan', exact: true }).click();
  return response;
}

test('scenario_hostile_ssid is text under the firmware CSP', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' });
  const response = await prepare(page, 'en', 'hostile');
  expect(response?.headers()['content-security-policy']).toContain("script-src 'self'");
  await expect(page.getByText(hostile, { exact: true })).toBeVisible();
  await expect(page.locator('img[onerror]')).toHaveCount(0);
  expect(await page.evaluate(() => Reflect.get(globalThis, 'x'))).toBeUndefined();
});

for (const [width, height] of [[390, 844], [1280, 720]] as const) {
  for (const colorScheme of ['light', 'dark'] as const) {
    for (const outcome of ['list', 'busy', 'scan_failed'] as const) {
      test(`French Wi-Fi ${outcome}, ${width}×${height}, ${colorScheme}`, async ({ browser, baseURL }) => {
        const page = await browser.newPage({ baseURL, viewport: { width, height }, colorScheme, locale: 'fr-FR' });
        try {
          await prepare(page, 'fr', outcome);
          await expect(outcome === 'list' ?
            page.getByRole('button', { name: /Café invité/ }) :
            page.getByRole('button', { name: 'Relancer la recherche' })).toBeVisible();
          await expect(page.locator('#wifi-ssid')).toHaveValue('Maison');
          await page.screenshot({ path: `test-results/screens/wifi-${outcome}-fr-${width}x${height}-${colorScheme}.png` });
        } finally {
          await page.close();
        }
      });
    }
  }
}
