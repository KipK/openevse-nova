// The settings as a file and back, in the built page: a real download, and a real file chosen (change m5-config-backup-restore).
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { parse } from 'yaml';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const openapi = readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8');
const { states, info } = extractFixtures(openapi);
const paths = parse(openapi).paths;
const blank = (names: string[]) => Object.fromEntries(names.map(name => [`${name}_topic`, '']));

/** The fake unit keeps what is written. `writes` has the resources written, in order. */
async function serve(page: Page, open = ['schedule']) {
  const state = { ...states.charging, mode: 'off', warnings: [], limits: { ...states.charging.limits, permanent_ma: 16000 } };
  const stored: Record<string, Record<string, unknown>> = {
    limits: { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false },
    voltage: { nominal_voltage_mv: 230000 },
    shedding: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 },
    measurements: {
      ...blank(['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit']),
      grid_power_topic: 'meter/power', use_retained: false, http_inputs: [], mqtt_state: 'connected', readings: {},
    },
    vehicle: {
      ...blank(['soc', 'range', 'charge_time_left', 'charge_limit']), range_unit: 'km', http_inputs: [], mqtt_state: 'connected', refused: [], readings: {},
    },
    solar: { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 60 },
    schedule: {
      enabled: true, slots: [{ days: 31, start_minute: 1320, end_minute: 360 }], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: null,
    },
    wake: { wake_vehicle: false, short_charge: false, manual_start: false },
    led: { brightness_pct: 40, rest_brightness_pct: 5, rest_delay_s: 90 },
    'display-text': { display_text: 'fr', off_at_rest: true },
  };
  const writes: string[] = [];
  await page.route('/api/v1/state', route => route.fulfill({ json: state }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state }));
    ws.send(JSON.stringify({ type: 'info', info: { ...info, open_pages: open } }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  const [badges] = Object.values(paths['/api/v1/installer/rfid'].get.responses['200'].content['application/json'].examples) as { value: object }[];
  await page.route('/api/v1/installer/rfid', route => route.fulfill(
    { json: { ...badges.value, scan: { waiting: false, left_s: null, result: null } } }));
  for (const name in stored) {
    await page.route('/api/v1/' + (name === 'schedule' ? '' : 'installer/') + name, route => {
      const request = route.request();
      if (request.method() === 'PUT') {
        writes.push(name);
        stored[name] = { ...stored[name], ...request.postDataJSON() };
      }
      return route.fulfill({ json: stored[name] });
    });
  }
  return { writes, stored };
}

for (const french of [false, true]) {
  const texts = french
    ? { pin: 'Mot de passe installateur', unlock: 'Déverrouiller', download: 'Télécharger les réglages', restore: 'Restaurer', off: 'Le délestage sera désactivé.', done: 'Réglages restaurés.' }
    : { pin: 'Installer password', unlock: 'Unlock', download: 'Download the settings', restore: 'Restore', off: 'Load shedding will be turned off.', done: 'Settings restored.' };
  // The policy of the firmware is kept for the download, and lifted for axe only.
  for (const bypassCSP of [false, true]) {
    test(`settings file, ${french ? 'fr' : 'en'}${bypassCSP ? ', accessibility' : ''}`, async ({ browser, baseURL }) => {
      const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, locale: french ? 'fr-FR' : 'en-GB', bypassCSP });
      try {
        const unit = await serve(page);
        await page.goto('/#firmware');
        await page.getByLabel(texts.pin, { exact: true }).fill('novatest42');
        await page.getByRole('button', { name: texts.unlock, exact: true }).click();

        const waiting = page.waitForEvent('download');
        await page.getByRole('button', { name: texts.download }).click();
        const download = await waiting;
        expect(download.suggestedFilename()).toMatch(/-\d{4}-\d\d-\d\d\.json$/);
        const file = JSON.parse(readFileSync(await download.path(), 'utf8'));
        expect(file.shedding).toEqual(unit.stored.shedding);

        file.shedding.enabled = false;
        file.measurements.grid_power_topic = `meter/${'a-long-topic-name-'.repeat(5)}`;
        file.led.brightness_pct = 80;
        await page.locator('#backup-file').setInputFiles({ name: 'nova.json', mimeType: 'application/json', buffer: Buffer.from(JSON.stringify(file)) });
        await expect(page.getByText('brightness_pct: 40 → 80')).toBeVisible();
        await expect(page.getByText(texts.off)).toBeVisible();
        expect(unit.writes).toEqual([]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
        if (bypassCSP) {
          const violations = await page.evaluate(async source => {
            new Function(source)();
            return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
          }, axe.source);
          expect(violations).toEqual([]);
          await page.locator('section', { has: page.locator('#backup-file') })
            .screenshot({ path: `test-results/screens/backup-${french ? 'fr' : 'en'}.png` });
        }

        await page.getByRole('button', { name: texts.restore, exact: true }).click();
        await expect(page.getByText(texts.done)).toBeVisible();
        expect(unit.writes).toEqual(['measurements', 'led', 'shedding']);
        expect(unit.stored.shedding.enabled).toBe(false);
      } finally {
        await page.close();
      }
    });
  }
}

test('an open Firmware page asks for the password of the settings file on request only', async ({ page }) => {
  await serve(page, ['schedule', 'firmware']);
  await page.goto('/#firmware');
  await expect(page.getByRole('heading', { name: 'Settings file' })).toBeVisible();
  await expect(page.locator('input[type=password]')).toHaveCount(0);
  await page.getByRole('button', { name: 'Unlock', exact: true }).click();
  await page.getByLabel('Installer password', { exact: true }).fill('novatest42');
  await page.getByRole('button', { name: 'Unlock', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Download the settings' })).toBeVisible();
});
