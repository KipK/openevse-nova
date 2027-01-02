// The settings pages by subject, in the built page under the firmware's own policy.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { parse } from 'yaml';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const openapi = readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8');
const { states, info } = extractFixtures(openapi);
const paths = parse(openapi).paths;
const limit = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
const vehicle = {
  soc_topic: '', range_topic: '', range_unit: 'km', charge_time_left_topic: '', charge_limit_topic: '', http_inputs: [], mqtt_state: 'connected', refused: [],
  readings: { soc: null, range: null, charge_time_left: null, charge_limit: null },
};

/** The fake unit: `open` changes the choice of the open pages, as from another device. */
async function serve(page: Page, pages: string[] = ['schedule']) {
  let stored = limit;
  let openPages = pages;
  let revision = 0;
  let socket: { send(message: string): void } | undefined;
  const snapshot = () => ({ ...states.charging, installer: { ...states.charging.installer, limits_rev: revision } });
  const publish = () => {
    socket?.send(JSON.stringify({ type: 'state', state: snapshot() }));
    socket?.send(JSON.stringify({ type: 'info', info: { ...info, open_pages: openPages } }));
  };
  const requests: string[] = [];
  page.on('request', request => {
    const { pathname } = new URL(request.url());
    if (pathname.startsWith('/api/v1/installer/')) requests.push(`${request.method()} ${pathname.slice(18)}`);
  });
  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot() }));
  await page.routeWebSocket('/api/v1/events', ws => {
    socket = ws;
    publish();
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/limits', route => {
    if (route.request().method() === 'PUT') stored = { ...limit, max_current_ma: 16000, saved: false };
    return route.fulfill({ json: stored });
  });
  const [access] = Object.values(paths['/api/v1/installer/rfid'].get.responses['200'].content['application/json'].examples) as
    { value: object }[];
  await page.route('/api/v1/installer/rfid', route => route.fulfill(
    { json: { ...access.value, scan: { waiting: false, left_s: null, result: null } } }));
  await page.route('/api/v1/installer/voltage', route => route.fulfill({ json: { nominal_voltage_mv: 230000 } }));
  await page.route('/api/v1/installer/host-names', route => route.fulfill({ json: { extra_host_names: [] } }));
  await page.route('/api/v1/installer/solar', route => route.fulfill({
    json: { enabled: true, reference: 'grid', accepted_grid_power_w: 0, hold_s: 300, battery: 'none', refresh_delay_s: 60 },
  }));
  const meters = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'];
  await page.route('/api/v1/installer/measurements', route => route.fulfill({ json: {
    ...Object.fromEntries(meters.map(name => [`${name}_topic`, ''])), grid_power_topic: 'meter/power', use_retained: false, http_inputs: [],
    mqtt_state: 'connected', readings: Object.fromEntries(meters.map(name => [name, null])),
  } }));
  await page.route('/api/v1/installer/system', route => route.fulfill({
    json: { hostname: 'nova-garage', wifi_ssid: 'Maison', wifi_psk_set: true, sntp_server: 'pool.ntp.org' },
  }));
  await page.route('/api/v1/installer/led', route => route.fulfill({
    json: { brightness_pct: 40, rest_brightness_pct: 5, rest_delay_s: 90 },
  }));
  await page.route('/api/v1/installer/display-text', route => route.fulfill({ json: { display_text: 'fr', off_at_rest: true } }));
  await page.route('/api/v1/installer/vehicle', route => route.fulfill({ json: vehicle }));
  await page.route('/api/v1/installer/wake', route => route.fulfill({ json: { wake_vehicle: false, short_charge: false, manual_start: false } }));
  for (const name of ['controller', 'controller/calibration', 'controller/display']) {
    const path = '/api/v1/installer/' + name;
    const [answer] = Object.values(paths[path].get.responses['200'].content['application/json'].examples) as { value: object }[];
    await page.route(path, route => route.fulfill({ json: answer.value }));
  }
  return {
    requests,
    open(next: string[]) {
      openPages = next;
      publish();
    },
    changeLimit() {
      stored = { ...limit, max_current_ma: 24000 };
      revision++;
      publish();
    },
  };
}

async function unlock(page: Page, french: boolean) {
  await page.getByLabel(french ? 'Mot de passe installateur' : 'Installer password', { exact: true }).fill('novatest42');
  await page.getByRole('button', { name: french ? 'Déverrouiller' : 'Unlock', exact: true }).click();
}

/** No sideways scroll, no accessibility fault, and a picture. */
async function check(page: Page, name: string, width: number) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(width);
  const violations = await page.evaluate(async source => {
    // The page's CSP refuses an added script: evaluate axe in the test's own world.
    if (!(window as never as { axe?: unknown }).axe) new Function(source)();
    return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
  }, axe.source);
  expect(violations).toEqual([]);
  await page.screenshot({ path: `test-results/screens/${name}.png`, fullPage: true });
}

for (const [width, height] of [[360, 640], [1280, 720]] as const) {
  for (const locale of ['en-GB', 'fr-FR'] as const) {
    for (const colorScheme of ['light', 'dark'] as const) {
      const french = locale === 'fr-FR';
      const texts = JSON.parse(readFileSync(new URL(`../src/locales/${french ? 'fr' : 'en'}.json`, import.meta.url), 'utf8'));
      const name = `${locale.slice(0, 2)}-${width}x${height}-${colorScheme}`;
      test(`settings by subject, ${name}`, async ({ browser, baseURL }) => {
        const page = await browser.newPage({ baseURL, viewport: { width, height }, colorScheme, locale, bypassCSP: true });
        try {
          await serve(page);
          await page.goto('/#settings');
          await expect(page.getByRole('heading', { level: 2 })).toHaveText(french
            ? ['Préférences', 'Charge', 'Connexions', 'Borne']
            : ['Preferences', 'Charge', 'Connections', 'Charger']);
          await expect(page.getByRole('link', { name: 'Home Assistant' })).toHaveCount(0);
          await expect(page.getByRole('img', { name: french ? 'Mot de passe demandé' : 'Password required' })).toHaveCount(12);
          await check(page, `settings-${name}`, width);

          await page.goto('/#access');
          await unlock(page, french);
          const switches = page.getByRole('group', { name: french ? 'Demander le mot de passe' : 'Ask for the password' })
            .getByRole('checkbox');
          await expect(switches).toHaveCount(10);
          await expect(page.getByRole('heading', { name: 'Badges' })).toBeVisible();
          await switches.nth(9).uncheck();
          await expect(page.getByText(texts['access.firmware'])).toBeVisible();
          await check(page, `access-${name}`, width);
          await page.goto('/#electrical');
          await expect(page.getByRole('slider', { name: french ? 'Courant maximal du circuit' : 'Maximum current of the circuit' })).toHaveValue('26');
          await check(page, `electrical-${name}`, width);
          await page.goto('/#safety');
          await expect(page.getByRole('checkbox')).toHaveCount(8);
          await check(page, `safety-${name}`, width);
          await page.goto('/#energy');
          await expect(page.locator('#ctl-scale')).toHaveValue('220');
          await check(page, `energy-${name}`, width);
          await page.goto('/#display');
          await expect(page.getByRole('slider', { name: french ? 'Délai avant le repos' : 'Time before rest', exact: true }))
            .toHaveAttribute('aria-valuetext', '2 min');
          await expect(page.locator('#display-text')).toHaveValue('fr');
          await check(page, `light-${name}`, width);
          await page.goto('/#network');
          await expect(page.locator('#wifi-ssid')).toHaveValue('Maison');
          await check(page, `network-${name}`, width);
          await page.goto('/#firmware');
          await expect(page.locator('#update-file')).toBeVisible();
          await check(page, `firmware-${name}`, width);
        } finally {
          await page.close();
        }
      });
    }
  }
}

test('a page is opened, used without a password, then closed again', async ({ page }) => {
  const unit = await serve(page, ['schedule', 'vehicle']);
  await page.goto('/#vehicle');
  const topic = page.locator('#vehicle-soc-topic');
  await page.locator('#vehicle-soc-source').selectOption('mqtt');
  await topic.fill('car/soc');
  await expect(page.getByLabel('Installer password', { exact: true })).toHaveCount(0);
  unit.open(['schedule']);
  await expect(page.getByText('This page now asks for the password. Nothing was saved.')).toBeVisible();
  await expect(topic).toBeHidden();
  await unlock(page, false);
  await expect(topic).toHaveValue('car/soc');
});

// A modal window of a hidden page would not be drawn, and the login behind it would take no click.
for (const [hash, window, open] of [
  ['firmware', 'update confirmation', async (page: Page) => {
    const image = Buffer.alloc(300);
    image.writeUInt32LE(0xabcd5432, 32);
    image.write('2.0', 48);
    image.write('nova-esp32', 80);
    await page.locator('#update-file').setInputFiles({ name: 'image.bin', mimeType: 'application/octet-stream', buffer: image });
    await page.getByRole('button', { name: 'Review installation' }).click();
  }],
  ['solar', 'help window', async (page: Page) => { await page.locator('button.help').first().click(); }],
] as const) {
  test(`a page that closes takes its ${window} with it, and the login works`, async ({ page }) => {
    const unit = await serve(page, ['schedule', hash]);
    await page.route('https://raw.githubusercontent.com/**', route => route.fulfill({
      body: '# Help\n\nText.\n', contentType: 'text/plain', headers: { 'access-control-allow-origin': '*' },
    }));
    await page.goto('/#' + hash);
    await open(page);
    await expect(page.getByRole('dialog')).toBeVisible();
    unit.open(['schedule']);
    await expect(page.locator('dialog[open]')).toHaveCount(0);
    // A click, which an inert page would not take.
    await page.locator('#pin-pin').fill('novatest42');
    await page.getByRole('button', { name: 'Unlock', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Lock', exact: true })).toBeVisible();
  });
}

for (const [old, to, title] of [['wifi', 'network', 'Network'], ['update', 'firmware', 'Firmware'], ['installer', 'settings', 'Settings']] as const) {
  test(`the old address #${old} opens ${title}, and Back does not return to it`, async ({ page }) => {
    await serve(page);
    await page.goto('/#charge');
    await expect(page.locator('h1')).toBeVisible();
    await page.evaluate(hash => { location.hash = hash; }, old);
    await expect(page).toHaveURL(new RegExp(`#${to}$`));
    await expect(page.getByRole('heading', { level: 1 })).toHaveText(title);
    await page.goBack();
    await expect(page).toHaveURL(/#charge$/);
  });
}

test('the installer maximum: saved, then changed on the unit', async ({ page }) => {
  const unit = await serve(page);
  await page.goto('/#electrical');
  await unlock(page, false);
  const current = page.getByRole('slider', { name: 'Maximum current of the circuit' });
  // Position 0 is 6 A.
  await expect(current).toHaveValue('26');
  await current.fill('10');
  await page.getByRole('button', { name: 'Save', exact: true }).first().click();
  await expect(page.getByText('Applied, not saved yet.')).toBeVisible();
  await current.fill('14');
  unit.changeLimit();
  await expect(page.getByText('Changed on the charger: 24 A')).toBeVisible();
  await expect(current).toHaveValue('14');
});

test('the encrypted connection of the MQTT page fits 320 px in French', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, viewport: { width: 320, height: 640 }, locale: 'fr-FR', bypassCSP: true });
  try {
    await serve(page);
    // The longest state: a certificate stored and refused.
    await page.route('/api/v1/installer/mqtt', route => route.fulfill({ json: {
      enabled: true, host: 'homeassistant.maison', port: 8883, tls: true, certificate_set: true, protocol: '5', client_id: '', user: 'nova',
      password_set: true, base_topic: 'nova/garage', home_assistant: true, accept_commands: false,
      status: { state: 'backoff', last_error: 'tls_certificate', last_error_age_ms: 4000, connected_for_ms: null, commands_refused: false,
        dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
    } }));
    await page.goto('/#mqtt');
    await unlock(page, true);
    await expect(page.getByLabel('Fichier du certificat (PEM ou DER)')).toBeVisible();
    await expect(page.getByText(/Vérifiez le certificat et le nom du broker/)).toBeVisible();
    await check(page, 'mqtt-tls-fr-320', 320);
  } finally {
    await page.close();
  }
});
