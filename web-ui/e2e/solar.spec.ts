import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const names = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit',
  'battery_power', 'solar_power'];
const measurements = {
  ...Object.fromEntries(names.map(name => [`${name}_topic`, ''])),
  grid_power_topic: 'maison/energie/compteur/linky/puissance', battery_power_topic: 'maison/batterie/puissance',
  use_retained: false, http_inputs: [], mqtt_state: 'connected',
  readings: {
    ...Object.fromEntries(names.map(name => [name, null])),
    grid_power: { value_milli: -12400000, age_ms: 3000, retained: false },
    battery_power: { value_milli: -800000, age_ms: 3000, retained: false },
  },
};
// The longest page: every line and every notice.
const solar = { enabled: true, reference: 'grid', accepted_grid_power_w: 4200, hold_s: 300, battery: 'car_first', refresh_delay_s: 90 };
const snapshot = {
  ...states.solarHolding,
  solar: { ...states.solarHolding.solar, grid_power_w: -12400, battery_power_w: -800 },
};

async function open(page: Page, hash: string, sun = solar, topics = measurements) {
  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    ws.send(JSON.stringify({ type: 'info', info: { ...info, phases: 3 } }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/measurements', route => route.fulfill({ json: topics }));
  await page.route('/api/v1/installer/limits', route => route.fulfill(
    { json: { max_current_ma: 32000, phases: 3, phases_defaulted: false, saved: true, apply_pending: false } }));
  await page.route('/api/v1/installer/shedding', route => route.fulfill(
    { json: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 90, fallback: 'stop', rise_filter_s: 60 } }));
  await page.route('/api/v1/installer/solar', route => route.fulfill({ json: sun }));
  await page.goto('/' + hash);
  await page.getByLabel('Mot de passe installateur', { exact: true }).fill('novatest42');
  await page.getByRole('button', { name: 'Déverrouiller', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Enregistrer', exact: true })).toBeVisible();
}

async function check(page: Page, name: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  const violations = await page.evaluate(async source => {
    // The page's CSP refuses an added script: evaluate axe in the test's own world.
    if (!(window as never as { axe?: unknown }).axe) new Function(source)();
    return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
  }, axe.source);
  expect(violations).toEqual([]);
  await page.screenshot({ path: `test-results/screens/${name}.png`, fullPage: true });
}

for (const colorScheme of ['light', 'dark'] as const) {
  test(`French solar pages, 360×640, ${colorScheme}`, async ({ browser, baseURL }) => {
    const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, colorScheme, locale: 'fr-FR', bypassCSP: true });
    try {
      await open(page, '#solar');
      await expect(page.getByText('En ce moment : la batterie se charge avec 800 W.')).toBeVisible();
      await check(page, `solar-fr-360-${colorScheme}`);
      await page.goto('/#measurements');
      await expect(page.getByText('La batterie se charge avec 800 W', { exact: false })).toBeVisible();
      await check(page, `solar-measurements-fr-360-${colorScheme}`);
      await page.goto('/#settings');
      await page.screenshot({ path: `test-results/screens/settings-fr-360-${colorScheme}.png`, fullPage: true });
    } finally {
      await page.close();
    }
  });
}

test('French solar pages fit 320 px', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, viewport: { width: 320, height: 640 }, locale: 'fr-FR', bypassCSP: true });
  const fits = async () => expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(320);
  try {
    await open(page, '#solar');
    await expect(page.getByText('En ce moment : la batterie se charge avec 800 W.')).toBeVisible();
    await fits();
    await page.goto('/#measurements');
    await expect(page.getByText('La batterie se charge avec 800 W', { exact: false })).toBeVisible();
    await fits();
  } finally {
    await page.close();
  }
});

test('French solar page while the option is off, 360×640', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, locale: 'fr-FR', bypassCSP: true });
  try {
    await open(page, '#solar', { ...solar, enabled: false });
    await expect(page.locator('form input, form select')).toHaveCount(1);
    await check(page, 'solar-off-fr-360');
  } finally {
    await page.close();
  }
});
