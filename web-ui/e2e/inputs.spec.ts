// Readings sent over HTTP: the source of a value and the token of the sender, in the built page under its own policy.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const issued = '9f'.repeat(32);
const meters = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'];
const readings = (names: string[]) => Object.fromEntries(names.map(name => [name, null]));

async function serve(page: Page) {
  let configured = false;
  let measurements: Record<string, unknown> = {
    ...Object.fromEntries(meters.map(name => [`${name}_topic`, ''])), grid_power_topic: 'maison/puissance', use_retained: false,
    http_inputs: [], mqtt_state: 'connected', readings: readings(meters),
  };
  const sent: { method: string; path: string; body: unknown }[] = [];
  const urls: string[] = [];
  const logs: string[] = [];
  page.on('request', request => urls.push(request.url()));
  page.on('console', message => logs.push(message.text()));
  const snapshot = states.charging;
  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    ws.send(JSON.stringify({ type: 'info', info: { ...info, phases: 1, open_pages: ['schedule'] } }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/auth/logout', route => route.fulfill({ status: 204 }));
  await page.route('/api/v1/installer/measurements', route => {
    if (route.request().method() === 'PUT') {
      const body = route.request().postDataJSON();
      sent.push({ method: 'PUT', path: 'measurements', body });
      measurements = { ...measurements, ...body };
    }
    return route.fulfill({ json: measurements });
  });
  await page.route('/api/v1/installer/input-token', route => {
    const method = route.request().method();
    sent.push({ method, path: 'input-token', body: route.request().postDataJSON() });
    if (method === 'GET') return route.fulfill({ json: { configured } });
    configured = route.request().postDataJSON().action === 'issue';
    return route.fulfill({ json: configured ? { token: issued } : {} });
  });
  await page.route('/api/v1/installer/rfid', route => route.fulfill({ json: {
    required: false, remote_start: false, reader_ok: true, record_ok: true, badges: [], scan: { waiting: false, left_s: null, result: null },
  } }));
  await page.route('/api/v1/installer/mqtt', route => route.fulfill({ json: {
    enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false,
    accept_commands: false, password_set: false,
    status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
  } }));
  await page.route('/api/v1/installer/solar', route => route.fulfill(
    { json: { enabled: false, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 60 } }));
  await page.route('/api/v1/installer/shedding', route => route.fulfill(
    { json: { enabled: false, power_limit_w: null, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 } }));
  await page.route('/api/v1/installer/vehicle', route => route.fulfill({ json: {
    soc_topic: '', range_topic: '', range_unit: 'km', charge_time_left_topic: '', charge_limit_topic: '', http_inputs: ['soc', 'range'],
    mqtt_state: 'disabled', refused: [], readings: { soc: null, range: null, charge_time_left: null, charge_limit: null },
  } }));
  await page.route('/api/v1/installer/wake', route => route.fulfill({ json: { wake_vehicle: false, short_charge: false, manual_start: false } }));
  return { sent, urls, logs };
}

async function unlock(page: Page, french: boolean) {
  await page.getByLabel(french ? 'Mot de passe installateur' : 'Installer password', { exact: true }).first().fill('novatest42');
  await page.getByRole('button', { name: french ? 'Déverrouiller' : 'Unlock', exact: true }).click();
}

/** Everything the page could have kept or written. */
const kept = (page: Page) => page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }, location.href, document.cookie]));

test('the source of the grid power is chosen, kept and saved', async ({ page, baseURL }) => {
  const unit = await serve(page);
  await page.goto('/#measurements');
  await unlock(page, false);
  const source = page.locator('#measurement-grid_power-source');
  const topic = page.locator('#measurement-grid_power-topic');
  await expect(source).toHaveValue('mqtt');
  await source.selectOption('http');
  await expect(topic).toHaveCount(0);
  await expect(page.getByText(`POST ${baseURL}/api/v1/inputs/measurements`)).toBeVisible();
  await expect(page.getByText('Field grid_power_w, in W.')).toBeVisible();
  await source.selectOption('mqtt');
  await expect(topic).toHaveValue('maison/puissance');
  await source.selectOption('http');
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await expect.poll(() => unit.sent.filter(r => r.method === 'PUT').length).toBe(1);
  expect(unit.sent.find(r => r.method === 'PUT')!.body).toMatchObject({ http_inputs: ['grid_power'], grid_power_topic: '' });
  await expect(source).toHaveValue('http');
});

test('the token: created, copied, dismissed, and gone after leaving the page or locking', async ({ page, context }) => {
  await context.grantPermissions(['clipboard-read', 'clipboard-write']);
  const unit = await serve(page);
  await page.goto('/#access');
  await unlock(page, false);
  const card = page.locator('section', { has: page.getByRole('heading', { name: 'HTTP token' }) });
  const pin = card.getByLabel('Installer password', { exact: true });
  const create = async (name: string) => {
    await card.getByRole('button', { name, exact: true }).click();
    await pin.fill('novatest42');
    await card.getByRole('button', { name, exact: true }).click();
    await expect(card.getByText(issued)).toBeVisible();
  };

  await create('Create a token');
  await card.getByRole('button', { name: 'Copy' }).click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(issued);
  await card.getByRole('button', { name: 'Done' }).click();
  await expect(page.getByText(issued)).toHaveCount(0);
  await expect(card.getByText('A token is set up.')).toBeVisible();

  await create('Replace the token');
  await page.evaluate(() => { location.hash = '#measurements'; });
  await expect(page.getByRole('heading', { level: 1 })).toHaveText('Measurements');
  await page.goBack();
  await expect(card.getByText('A token is set up.')).toBeVisible();
  await expect(page.getByText(issued)).toHaveCount(0);

  await create('Replace the token');
  await page.getByRole('button', { name: 'Lock', exact: true }).click();
  await expect(page.getByText(issued)).toHaveCount(0);
  await expect(page.getByRole('button', { name: 'Unlock', exact: true })).toBeVisible();

  await unlock(page, false);
  await card.getByRole('button', { name: 'Revoke the token', exact: true }).click();
  await pin.fill('novatest42');
  await card.getByRole('button', { name: 'Revoke the token', exact: true }).click();
  await expect(card.getByText('No token: HTTP values are refused.')).toBeVisible();

  expect(unit.sent.filter(r => r.method === 'POST').map(r => (r.body as { action: string }).action))
    .toEqual(['issue', 'issue', 'issue', 'revoke']);
  expect([await kept(page), ...unit.urls, ...unit.logs].join('\n')).not.toContain(issued);
});

test('French pages over HTTP fit 360×640', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, viewport: { width: 360, height: 640 }, locale: 'fr-FR', bypassCSP: true });
  const check = async (name: string) => {
    expect(await page.evaluate(() => document.documentElement.scrollWidth), name).toBeLessThanOrEqual(360);
    const violations = await page.evaluate(async source => {
      if (!(window as never as { axe?: unknown }).axe) new Function(source)();
      return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
    }, axe.source);
    expect(violations, name).toEqual([]);
    await page.screenshot({ path: `test-results/screens/http-${name}-fr-360.png`, fullPage: true });
  };
  try {
    await serve(page);
    await page.goto('/#measurements');
    await unlock(page, true);
    await page.locator('#measurement-grid_power-source').selectOption('http');
    await check('measurements');
    await page.goto('/#vehicle');
    await expect(page.locator('#vehicle-soc-source')).toHaveValue('http');
    await check('vehicle');
    await page.goto('/#access');
    const card = page.locator('section', { has: page.getByRole('heading', { name: 'Jeton HTTP' }) });
    await expect(card.getByText('Aucun jeton : les valeurs HTTP sont refusées.')).toBeVisible();
    await card.getByRole('button', { name: 'Créer un jeton' }).click();
    await check('access-confirm');
    await card.getByLabel('Mot de passe installateur', { exact: true }).fill('novatest42');
    await card.getByRole('button', { name: 'Créer un jeton' }).click();
    await expect(card.getByText(issued)).toBeVisible();
    await check('access-token');
  } finally {
    await page.close();
  }
});
