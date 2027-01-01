import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const origin = 'http://192.168.4.1';
const assets = new URL('../../firmware/esp32/ui/', import.meta.url);
const apInfo = { ...info, network: { station: null, access_point: { ssid: info.hostname, clients: 1 }, join: null } };
const home = 'http://192.168.1.50';
const station = { ssid: 'Maison', ipv4: '192.168.1.50', rssi_dbm: -50 };
const joinedInfo = { ...apInfo, network: { ...apInfo.network, station, join: { join: 1, state: 'joined' } } };
const token = '0123456789abcdef0123456789abcdef';
const password = 'nova-setup42';

/** `keeps`: the languages in `info`, when the test is about the offer. `atHome`: on the home network, setup network off. */
type Options = { path?: string; keeps?: string[]; atHome?: boolean };

async function prepare(page: Page, initial: 'unclaimed' | 'charging' | 'claimed_uncommissioned' | 'claimed_uncommissioned_link_down',
  refused = false, joined = false, options: Options = {}) {
  const requests: string[] = [];
  page.on('request', request => requests.push(request.url()));
  const writes: string[] = [];
  let snapshot = states[initial];
  let publish = () => {};
  let publishInfo = () => {};
  let netInfo = joined ? joinedInfo : apInfo;
  if (options.atHome) netInfo = { ...joinedInfo, network: { ...joinedInfo.network, access_point: null, join: null } };
  const told = () => options.keeps ? { ...netInfo, languages: options.keeps.map(code => ({ code, version: info.build })) } : netInfo;
  let ssid = joined || options.atHome ? 'Maison' : '';
  const follow: string[] = [];
  const answer = { home: false };
  const unexpected: string[] = [];
  await page.routeWebSocket('**/*', ws => {
    requests.push(ws.url());
    if (ws.url() !== 'ws://192.168.4.1/api/v1/events') {
      unexpected.push(ws.url());
      ws.close();
      return;
    }
    publish = () => ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    publishInfo = () => ws.send(JSON.stringify({ type: 'info', info: told() }));
    publish();
    publishInfo();
  });
  await page.route('**/*', async route => {
    const request = route.request();
    const url = new URL(request.url());
    const action = `${request.method()} ${url.pathname}`;
    if (url.origin === home) {
      // The address the page follows Nova to: it answers only once the test says the phone is back on that network.
      follow.push(action);
      if (!answer.home) return route.abort('connectionrefused');
      return route.fulfill({ body: '<title>Nova home</title>', contentType: 'text/html' });
    }
    if (url.origin !== origin) {
      unexpected.push(request.url());
      await route.abort();
      return;
    }
    const authorized = request.headers().authorization === `Bearer ${token}`;
    switch (action) {
      case 'GET /':
        return route.fulfill({
          path: new URL('index.html', assets).pathname, contentType: 'text/html',
          headers: { 'Content-Security-Policy': "script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'" },
        });
      case 'GET /app.js':
        return route.fulfill({ path: new URL('app.js', assets).pathname, contentType: 'text/javascript' });
      case 'GET /api/v1/state':
        return route.fulfill({ json: snapshot });
      case 'GET /api/v1/languages/fr':
        if (options.keeps && !options.keeps.includes('fr')) return route.fulfill({ status: 404, json: { error: { code: 'not_found' } } });
        return route.fulfill({ path: new URL('../src/locales/fr.json', import.meta.url).pathname, contentType: 'application/json' });
      case 'GET /api/v1/info':
        return route.fulfill({ json: told() });
      case 'POST /api/v1/auth/pin':
        expect(request.postDataJSON()).toEqual({ new_pin: password });
        writes.push(action);
        snapshot = { ...states.claimed_uncommissioned, vehicle_connected: false };
        await route.fulfill(refused ? { status: 409, json: { error: { code: 'pin_already_set' } } } : { json: {} });
        publish();
        return;
      case 'POST /api/v1/auth/login':
        expect(request.postDataJSON()).toEqual({ pin: password });
        return route.fulfill(refused ? { status: 401, json: { error: { code: 'wrong_pin' } } } : { json: { token } });
      case 'GET /api/v1/installer/limits':
        expect(authorized).toBe(true);
        return route.fulfill({ json: { max_current_ma: null, phases: 1, phases_defaulted: false, saved: true, apply_pending: false } });
      case 'PUT /api/v1/installer/limits':
        expect(authorized).toBe(true);
        expect(request.postDataJSON()).toEqual({ max_current_ma: 16000, phases: 1 });
        writes.push(action);
        snapshot = states.charging;
        await route.fulfill({ json: { max_current_ma: 16000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false } });
        publish();
        return;
      case 'GET /api/v1/installer/controller':
        expect(authorized).toBe(true);
        return route.fulfill({ json: { hardware_max_current_ma: { value: 32000, changeable: false } } });
      case 'GET /api/v1/installer/system':
        expect(authorized).toBe(true);
        return route.fulfill({ json: {
          hostname: info.hostname, nominal_voltage_mv: 230000, extra_host_names: [], wifi_ssid: ssid,
          sntp_server: 'pool.ntp.org', wifi_psk_set: false,
        } });
      case 'POST /api/v1/installer/wifi-scan':
        expect(authorized).toBe(true);
        return route.fulfill({ json: { networks: [{ ssid: 'Maison', rssi_dbm: -48, open: false }] } });
      case 'POST /api/v1/installer/wifi-join':
        expect(authorized).toBe(true);
        expect(request.postDataJSON()).toEqual({ wifi_ssid: 'Maison', wifi_psk: 'network-password' });
        ssid = 'Maison';
        writes.push(action);
        netInfo = joinedInfo;
        await route.fulfill({ status: 202, json: { join: 1 } });
        publishInfo();
        return;
      case 'POST /api/v1/installer/restart':
        expect(authorized).toBe(true);
        writes.push(action);
        return route.fulfill({ status: 202, json: {} });
      default:
        unexpected.push(action);
        await route.abort();
    }
  });
  await page.goto(origin + (options.path ?? '/'));
  return { requests, writes, unexpected, follow, answer };
}

test('scenario_setup_without_internet', async ({ page }) => {
  const { requests, writes, unexpected } = await prepare(page, 'unclaimed');
  await expect(page.getByRole('heading', { name: 'Set up Nova' })).toBeVisible();
  await page.getByRole('button', { name: 'Start setup' }).click();
  await page.getByLabel('New password', { exact: true }).fill(password);
  await page.getByLabel('Confirm new password', { exact: true }).fill(password);
  await page.getByRole('button', { name: 'Create installer password' }).click();
  await page.getByRole('button', { name: 'Skip this step' }).click();
  await page.getByRole('slider', { name: 'Maximum current of the circuit' }).fill('10');
  await page.getByRole('checkbox').check();
  await page.getByRole('button', { name: 'Save', exact: true }).click();
  await page.getByRole('button', { name: 'Scan', exact: true }).click();
  await page.getByRole('button', { name: /Maison/ }).click();
  await page.getByLabel('Wi-Fi password', { exact: true }).fill('network-password');
  await page.getByRole('button', { name: 'Connect', exact: true }).click();
  await expect(page.getByText(`http://${info.hostname}.local`, { exact: true })).toBeVisible();
  await expect(page.getByText(`${home}/`, { exact: true })).toBeVisible();
  expect(writes).toEqual(['POST /api/v1/auth/pin', 'PUT /api/v1/installer/limits', 'POST /api/v1/installer/wifi-join']);
  await page.getByRole('button', { name: 'Finish: switch off the setup network and open Nova on my network' }).click();
  await expect(page.getByText('Restarting…')).toBeVisible();
  expect(writes.at(-1)).toBe('POST /api/v1/installer/restart');
  expect(requests).toContain(`${origin}/app.js`);
  expect(requests).toContain('ws://192.168.4.1/api/v1/events');
  expect([...new Set(requests.map(url => new URL(url).host).filter(host => host !== '192.168.1.50'))]).toEqual(['192.168.4.1']);
  expect(unexpected).toEqual([]);
});

for (const [width, height] of [[390, 844], [1280, 720]] as const) {
  for (const colorScheme of ['light', 'dark'] as const) {
    test(`French setup screenshots, ${width}×${height}, ${colorScheme}`, async ({ browser }) => {
      const newPage = () => browser.newPage({ viewport: { width, height }, colorScheme, locale: 'fr-FR' });
      const page = await newPage();
      const button = (name: string) => page.getByRole('button', { name, exact: true });
      const heading = (name: string) => page.getByRole('heading', { name, exact: true, level: 1 });
      const capture = (target: Page, step: string) => target.screenshot({
        path: `test-results/screens/setup-${step}-fr-${width}x${height}-${colorScheme}.png`,
      });
      try {
        await prepare(page, 'unclaimed');
        await expect(button('Commencer la configuration')).toBeEnabled();
        await capture(page, 'welcome');
        await button('Commencer la configuration').click();
        await expect(heading('Mot de passe installateur')).toBeVisible();
        await capture(page, 'create-password');
        await page.locator('#pin-new').fill(password);
        await page.locator('#pin-repeat').fill(password);
        await button('Créer le mot de passe installateur').click();
        await expect(heading('Mot de passe du point d’accès')).toBeVisible();
        await capture(page, 'ap-password');
        await button('Passer cette étape').click();
        await page.getByRole('slider', { name: 'Courant maximal du circuit' }).fill('10');
        await capture(page, 'limits');
        await page.getByRole('checkbox').check();
        await button('Enregistrer').click();
        await expect(heading('Connecter Nova au Wi-Fi')).toBeVisible();
        await button('Rechercher des réseaux').click();
        await expect(page.getByRole('button', { name: /Maison/ })).toBeVisible();
        await capture(page, 'wifi');
        await page.getByRole('button', { name: /Maison/ }).click();
        await page.getByLabel('Mot de passe Wi-Fi', { exact: true }).fill('network-password');
        await button('Connecter').click();
        await expect(page.getByText(`http://${info.hostname}.local`, { exact: true })).toBeVisible();
        await capture(page, 'before-restart');
      } finally {
        await page.close();
      }
      const resumed = await newPage();
      try {
        await prepare(resumed, 'charging');
        await resumed.getByRole('button', { name: 'Reprendre la configuration' }).click();
        await expect(resumed.getByRole('heading', { name: 'Reprendre la configuration' })).toBeVisible();
        await capture(resumed, 'resume');
      } finally {
        await resumed.close();
      }
      const refused = await newPage();
      try {
        await prepare(refused, 'unclaimed', true);
        await refused.getByRole('button', { name: 'Commencer la configuration' }).click();
        await refused.locator('#pin-new').fill(password);
        await refused.locator('#pin-repeat').fill(password);
        await refused.getByRole('button', { name: 'Créer le mot de passe installateur' }).click();
        await expect(refused.getByRole('alert')).toContainText('après avoir effacé sa mémoire');
        await capture(refused, 'takeover');
      } finally {
        await refused.close();
      }
      for (const [state, step, warning] of [
        ['claimed_uncommissioned', 'vehicle-plugged', 'Un véhicule est branché.'],
        ['claimed_uncommissioned_link_down', 'link-down', 'La présence d’un véhicule est inconnue.'],
      ] as const) {
        const commissioning = await newPage();
        try {
          await prepare(commissioning, state);
          await commissioning.getByLabel('Mot de passe installateur', { exact: true }).fill(password);
          await commissioning.getByRole('button', { name: 'Déverrouiller' }).click();
          await expect(commissioning.getByText(warning, { exact: false })).toBeVisible();
          await commissioning.getByRole('slider', { name: 'Courant maximal du circuit' }).fill('10');
          await capture(commissioning, step);
        } finally {
          await commissioning.close();
        }
      }
    });
  }
}

test.describe('a browser in French, on a charger without any language', () => {
  test.use({ locale: 'fr-FR' });
  const offer = (page: Page) => page.getByRole('button', { name: 'Français', exact: true });

  test('has the first setup in English, captive window included, then the offer at the home address', async ({ page, context }) => {
    await page.clock.install();
    const { writes, unexpected } = await prepare(page, 'unclaimed', false, false, { path: '/?portal', keeps: [] });
    const next = async (name: string | RegExp) => {
      const button = page.getByRole('button', { name, exact: typeof name === 'string' });
      await expect(button).toBeVisible();
      await expect(offer(page)).toHaveCount(0);
      await button.click();
    };
    await next('Continue here');
    await next('Start setup');
    await page.getByLabel('New password', { exact: true }).fill(password);
    await page.getByLabel('Confirm new password', { exact: true }).fill(password);
    await next('Create installer password');
    await next('Skip this step');
    await page.getByRole('slider', { name: 'Maximum current of the circuit' }).fill('10');
    await page.getByRole('checkbox').check();
    await next('Save');
    await next('Scan');
    await next(/Maison/);
    await page.getByLabel('Wi-Fi password', { exact: true }).fill('network-password');
    await next('Connect');
    await next('Finish: switch off the setup network and open Nova on my network');
    // The phone does not come back to the home network.
    await expect(page.getByText('Restarting…')).toBeVisible();
    await page.clock.runFor(61_000);
    await expect(page.locator('[data-warning]')).toContainText(`${home}/`);
    await expect(page.locator('[data-warning]')).toContainText(`${info.hostname}.local`);
    await expect(offer(page)).toHaveCount(0);
    expect(writes.at(-1)).toBe('POST /api/v1/installer/restart');
    expect(unexpected).toEqual([]);

    const later = await context.newPage();
    await prepare(later, 'charging', false, false, { atHome: true, keeps: [] });
    await expect(offer(later)).toBeVisible();
    await expect(later.getByRole('button', { name: 'English', exact: true })).toBeVisible();
    const title = later.getByRole('heading', { level: 1 });
    expect((await offer(later).boundingBox())!.y).toBeLessThan((await title.boundingBox())!.y);
  });

  test('has the offer above a step continued on the home network, which can be done as it is', async ({ page }) => {
    const { writes } = await prepare(page, 'claimed_uncommissioned', false, false, { atHome: true, keeps: [] });
    await page.getByLabel('Installer password', { exact: true }).fill(password);
    await page.getByRole('button', { name: 'Unlock' }).click();
    const current = page.getByRole('slider', { name: 'Maximum current of the circuit' });
    await expect(offer(page)).toBeVisible();
    expect((await offer(page).boundingBox())!.y).toBeLessThan((await current.boundingBox())!.y);
    await current.fill('10');
    await page.getByRole('checkbox').check();
    await page.getByRole('button', { name: 'Save', exact: true }).click();
    await expect.poll(() => writes).toContain('PUT /api/v1/installer/limits');
  });
});

test('the end page follows Nova only once its new address answers (I12)', async ({ page }) => {
  const { writes, unexpected, follow, answer } = await prepare(page, 'charging', false, true);
  await expect(page.getByRole('heading', { name: 'Nova is on your network' })).toBeVisible();
  await page.getByRole('button', { name: 'Finish: switch off the setup network and open Nova on my network' }).click();
  await page.getByLabel('Installer password', { exact: true }).fill(password);
  await page.getByRole('button', { name: 'Unlock' }).click();
  await expect.poll(() => follow.length, { timeout: 8000 }).toBeGreaterThan(1);
  expect(page.url()).toBe(`${origin}/`);
  expect(writes).toEqual(['POST /api/v1/installer/restart']);
  answer.home = true;
  await page.waitForURL(`${home}/`);
  expect(unexpected).toEqual([]);
});
