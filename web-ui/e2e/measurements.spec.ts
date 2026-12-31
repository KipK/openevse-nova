import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));

// The longest page: every warning at once, long topics, a value in each row.
const topic = 'maison/energie/compteur/linky/puissance_instantanee';
const names = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'];
const topics = Object.fromEntries(names.map((name, i) => [`${name}_topic`, i < 2 ? `${topic}${i}` : '']));
const measurements = {
  ...topics, use_retained: false, http_inputs: [], mqtt_state: 'backoff',
  readings: {
    ...Object.fromEntries(names.map(name => [name, null])),
    grid_power: { value_milli: -12400000, age_ms: 3000000, retained: true },
    grid_voltage: { error: 'not_a_number', age_ms: 65000, retained: false },
  },
};
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false, accept_commands: false, password_set: false,
  status: { state: 'backoff', last_error: 'refused_auth', last_error_age_ms: 1000, connected_for_ms: null, dropped: { retained: 12, unknown_topic: 0, oversized: 0 } },
};

async function open(page: Page, hash: string, lost: boolean) {
  const snapshot = { ...states.sheddingFallback, warnings: lost ? ['mqtt_config_unreadable'] : [] };
  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    ws.send(JSON.stringify({ type: 'info', info: { ...info, phases: 3 } }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/measurements', route => route.fulfill({ json: measurements }));
  await page.route('/api/v1/installer/mqtt', route => route.fulfill({ json: mqtt }));
  await page.route('/api/v1/installer/solar', route => route.fulfill(
    { json: { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 60 } }));
  await page.route('/api/v1/installer/limits', route => route.fulfill(
    { json: { max_current_ma: 32000, phases: 3, phases_defaulted: false, saved: true, apply_pending: false } }));
  await page.route('/api/v1/installer/shedding', route => route.fulfill(
    { json: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 } }));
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
  test(`French measurements and MQTT, 360×640, ${colorScheme}`, async ({ browser, baseURL }) => {
    const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, colorScheme, locale: 'fr-FR', bypassCSP: true });
    try {
      await open(page, '#measurements', false);
      // Keyboard: the fold is reached from the last shown topic and opens with Enter, its rows follow.
      const summary = page.locator('summary', { hasText: 'Autres mesures' });
      await summary.focus();
      await expect(summary).toBeFocused();
      await page.keyboard.press('Shift+Tab');
      await expect(page.locator('#measurement-grid_voltage-topic')).toBeFocused();
      await page.keyboard.press('Tab');
      await expect(summary).toBeFocused();
      await page.keyboard.press('Enter');
      await expect(page.locator('#measurement-grid_power_limit-source')).toBeVisible();
      // Each row starts with its "?", which WebKit, as Safari by default, tabs to like any button here.
      await page.keyboard.press('Tab');
      await page.keyboard.press('Tab');
      await expect(page.locator('#measurement-grid_current_l1-source')).toBeFocused();
      await check(page, `measurements-fr-360-${colorScheme}`);

      await page.goto('/#mqtt');
      await expect(page.getByLabel('Port du broker')).toBeVisible();
      await check(page, `mqtt-fr-360-${colorScheme}`);
    } finally {
      await page.close();
    }
  });
}

test('French measurements after a damaged record, 360×640: every row unfolded', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, locale: 'fr-FR', bypassCSP: true });
  try {
    await open(page, '#measurements', true);
    await expect(page.locator('details')).toHaveCount(0);
    await expect(page.locator('select[id$=-source]')).toHaveCount(9);
    await expect(page.locator('input[id$=-topic]')).toHaveCount(2);
    await check(page, 'measurements-lost-fr-360');
  } finally {
    await page.close();
  }
});
