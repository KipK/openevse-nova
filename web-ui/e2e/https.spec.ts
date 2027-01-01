import { readFileSync } from 'node:fs';
import { expect, test, type BrowserContext, type Page, type WebSocketRoute } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const site = 'https://nova.example.org';
const token = '0123456789abcdef0123456789abcdef';
const pin = 'a~!3-secret';
const system = {
  hostname: 'nova', extra_host_names: ['nova.example.org'], nominal_voltage_mv: 230000, sntp_server: 'pool.ntp.org', wifi_ssid: 'Home', wifi_psk_set: true,
};

// Nova behind an https proxy with a login page: without the login cookie, every request is refused.
async function openBehindLogin(context: BrowserContext, page: Page, baseURL: string, path = '', login = true) {
  // Playwright's WebKit does not show the cookies of a routed request; to a real server it sends them.
  test.skip(login && context.browser()!.browserType().name() === 'webkit', 'routed requests have no cookies');
  const loggedIn = async () => !login || (await context.cookies()).length > 0;
  let stream: WebSocketRoute | undefined;
  const reached: { method: string; path: string }[] = [];
  const refused: string[] = [];
  const elsewhere: string[] = [];
  const sockets: string[] = [];
  page.on('request', request => {
    if (!request.url().startsWith(site + '/') && !request.url().startsWith('data:')) elsewhere.push(request.url());
  });
  await context.addCookies([{ name: 'login', value: 'yes', url: site, httpOnly: true, secure: true, sameSite: 'Lax' }]);
  await context.route(site + '/**', async route => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (login && !(await request.allHeaders()).cookie?.includes('login=yes')) {
      refused.push(path);
      return route.fulfill({ status: 401, contentType: 'text/html', body: '<title>Proxy login</title>' });
    }
    reached.push({ method: request.method(), path });
    if (path === '/api/v1/state') return route.fulfill({ json: states.charging });
    if (path === '/api/v1/auth/login') return route.fulfill({ json: { token, idle_timeout_s: 600, expires_in_s: 3600 } });
    if (path === '/api/v1/installer/system') return route.fulfill({ json: system });
    if (path === '/api/v1/installer/host-names') return route.fulfill({ json: { extra_host_names: system.extra_host_names } });
    // The pack of a language comes from the preview server, as the assets do.
    if (path.startsWith('/api/') && !path.startsWith('/api/v1/languages/')) return route.fulfill({ json: {} });
    return route.fulfill({ response: await context.request.get(baseURL + path) });
  });
  await page.routeWebSocket(/.*/, async ws => {
    sockets.push(ws.url());
    if (!await loggedIn()) return ws.close();
    stream = ws;
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
    ws.send(JSON.stringify({ type: 'info', info }));
  });
  await page.goto(site + '/' + path);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  return {
    reached, refused, elsewhere, sockets,
    posts: () => [...reached.map(request => request.path), ...refused].filter(one => one.startsWith('/api/v1/commands/')),
    // The proxy's login runs out. It cuts the stream only if asked to.
    async expire(cut: boolean) {
      await context.clearCookies();
      if (cut) await stream!.close();
    },
  };
}

test('over http the page has no manifest (INV1)', async ({ page }) => {
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('/api/v1/events', ws => ws.send(JSON.stringify({ type: 'state', state: states.charging })));
  await page.goto('/');
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator('link[rel="manifest"]')).toHaveCount(0);
});

test('over https the manifest passes a login proxy, and the browser reads it without error', async ({ context, page, baseURL, browserName }) => {
  const proxy = await openBehindLogin(context, page, baseURL!);
  const link = page.locator('link[rel="manifest"]');
  await expect(link).toHaveCount(1);
  await expect(link).toHaveAttribute('crossorigin', 'use-credentials');

  test.skip(browserName !== 'chromium', 'only Chromium shows how it reads a manifest');
  const cdp = await context.newCDPSession(page);
  const manifest = await cdp.send('Page.getAppManifest');
  expect(manifest.url).toBe(site + '/manifest.webmanifest');
  expect(manifest.errors).toEqual([]);
  expect(JSON.parse(manifest.data!)).toMatchObject({ start_url: '/', scope: '/', display: 'standalone' });
  expect(proxy.refused).toEqual([]);
});

test('over https a command passes a login proxy, and the page talks only to its own host over TLS (INV2)', async ({ context, page, baseURL }) => {
  const proxy = await openBehindLogin(context, page, baseURL!);
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect.poll(() => proxy.reached.filter(({ method }) => method === 'POST').map(({ path }) => path)).toEqual(['/api/v1/commands/pause']);
  expect(proxy.refused).toEqual([]);
  expect(proxy.elsewhere).toEqual([]);
  expect(new Set(proxy.sockets)).toEqual(new Set(['wss://nova.example.org/api/v1/events']));
});

test('the installer token stays in its tab, out of cookies and addresses, and the password nowhere (INV3)', async ({ context, page, baseURL, browserName }) => {
  const proxy = await openBehindLogin(context, page, baseURL!, '', browserName !== 'webkit');
  const addresses: string[] = [];
  page.on('request', request => addresses.push(request.url()));
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.getByRole('link', { name: 'Network' }).click();
  const input = page.getByLabel('Installer password', { exact: true });
  await input.fill(pin);
  await input.press('Enter');
  await expect(page.getByRole('button', { name: 'Lock', exact: true })).toBeVisible();
  await page.getByLabel('Time server').fill('time.example.org');
  const saved = page.waitForRequest(request => request.method() === 'PUT' && request.url() === site + '/api/v1/installer/system');
  await page.getByLabel('Time server').press('Enter');
  expect((await saved).headers().authorization).toBe('Bearer ' + token);
  const kept = JSON.stringify([
    await context.cookies(),
    await page.evaluate(() => [document.cookie, location.href, { ...localStorage }, { ...sessionStorage }]),
    addresses,
  ]);
  expect(kept).toContain('/api/v1/auth/login');
  expect(kept.replace(JSON.stringify({ 'nova.session': token }), '')).not.toContain(token);
  expect(kept).not.toContain(pin);

  // A reload of the tab does not ask for the password. Another tab does, and so does this one after Lock.
  const logins = () => proxy.reached.filter(({ path }) => path === '/api/v1/auth/login').length;
  await page.reload();
  await expect(page.getByRole('button', { name: 'Lock', exact: true })).toBeVisible();
  await expect(page.getByLabel('Time server')).toHaveValue('pool.ntp.org');
  expect(logins()).toBe(1);
  const other = await context.newPage();
  await other.goto(site + '/#access');
  await expect(other.getByRole('button', { name: 'Unlock' })).toBeVisible();
  await page.getByRole('button', { name: 'Lock', exact: true }).click();
  await page.reload();
  await expect(page.getByRole('button', { name: 'Unlock' })).toBeVisible();
});

test('the 512 px icon is opaque, is the tab icon, and keeps its letter in the safe circle (INV4)', async ({ page }) => {
  await page.route('/api/v1/**', route => route.abort());
  await page.goto('/');
  const result = await page.evaluate(async () => {
    const pixels = async (src: string) => {
      const image = new Image();
      image.src = src;
      await image.decode();
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 512;
      const context = canvas.getContext('2d')!;
      context.drawImage(image, 0, 0, 512, 512);
      return { size: [image.naturalWidth, image.naturalHeight], data: context.getImageData(0, 0, 512, 512).data };
    };
    const href = document.querySelector('link[rel="icon"]')!.getAttribute('href')!;
    const tab = (await pixels(href.replace('viewBox', "width='512' height='512' viewBox"))).data;
    const { size, data } = await pixels('/icon-512.png');
    let transparent = 0;
    let letter = 0;
    let letterOutside = 0;
    let different = 0;
    let compared = 0;
    for (let i = 0; i < data.length; i += 4) {
      const [x, y] = [(i / 4) % 512, Math.floor(i / 2048)];
      const inside = Math.hypot(x - 255.5, y - 255.5) < 0.4 * 512;
      if (data[i + 3] !== 255) transparent++;
      if (data[i]! < 150) {
        letter++;
        if (!inside) letterOutside++;
      }
      // Outside the circle the tab icon has round corners.
      if (!inside) continue;
      compared++;
      if ([0, 1, 2].some(channel => Math.abs(data[i + channel]! - tab[i + channel]!) > 48)) different++;
    }
    return { size, transparent, letter, letterOutside, share: different / compared };
  });
  expect(result.size).toEqual([512, 512]);
  expect(result.transparent).toBe(0);
  expect(result.letter).toBeGreaterThan(10_000);
  expect(result.letterOutside).toBe(0);
  expect(result.share).toBeLessThan(0.01);
});

const phones = {
  android: 'Mozilla/5.0 (Linux; Android 10; K) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Mobile Safari/537.36',
  iphone: 'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1',
  ipad: 'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15',
};

/** What Chrome sends when it is ready to install. Answers whether the page kept it from the browser. */
const offerInstall = (page: Page) => page.evaluate(() => {
  const event = Object.assign(new Event('beforeinstallprompt', { cancelable: true }), {
    prompt: async () => { document.body.dataset.prompted = String(Number(document.body.dataset.prompted ?? 0) + 1); },
  });
  window.dispatchEvent(event);
  return event.defaultPrevented;
});

async function nothingOverHttp(page: Page) {
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('/api/v1/events', ws => ws.send(JSON.stringify({ type: 'state', state: states.charging })));
  await page.goto('/#settings');
  await expect(page.getByRole('combobox').first()).toBeVisible();
  expect(await offerInstall(page)).toBe(false);
  await expect(installButton(page)).toHaveCount(0);
  await expect(page.locator('main')).not.toContainText(/install on|home screen/i);
}

const installButton = (page: Page) => page.getByRole('button', { name: /^(Install on my phone|Installer sur mon téléphone)$/ });
const reloadButton = (page: Page) => page.getByRole('button', { name: /^(Reload the page|Recharger la page)$/ });
const settings = (page: Page) => page.getByRole('link', { name: 'Settings' }).click();

async function audit(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  expect(await page.evaluate(async () =>
    (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id))).toEqual([]);
}

test.describe('on Android', () => {
  test.use({ userAgent: phones.android });

  test('Android offers the installation: the offer made before Settings opens is used once', async ({ context, page, baseURL }) => {
    await openBehindLogin(context, page, baseURL!, '', false);
    expect(await offerInstall(page)).toBe(true);
    await settings(page);
    await installButton(page).click();
    await expect(page.locator('body')).toHaveAttribute('data-prompted', '1');
    await expect(installButton(page)).toHaveCount(0);
    await expect(page.getByLabel('Theme')).toBeFocused();
  });

  test('Android offers the installation while Settings is open', async ({ context, page, baseURL }) => {
    await openBehindLogin(context, page, baseURL!, '#settings', false);
    await expect(installButton(page)).toHaveCount(0);
    await offerInstall(page);
    await expect(installButton(page)).toBeVisible();
  });

  test('Already installed: no button in the installed application, or without an offer', async ({ context, page, baseURL }) => {
    await page.addInitScript(() => {
      const real = window.matchMedia.bind(window);
      window.matchMedia = query => real(query === '(display-mode: standalone)' ? 'all' : query);
    });
    await openBehindLogin(context, page, baseURL!, '#settings', false);
    await offerInstall(page);
    await expect(page.getByRole('combobox').first()).toBeVisible();
    await expect(installButton(page)).toHaveCount(0);
  });

  test('Settings over http: no button and no word about installing', ({ page }) => nothingOverHttp(page));
});

test.describe('on an iPhone', () => {
  test.use({ userAgent: phones.iphone });

  test('Settings over http on an iPhone: no button and no word about installing', ({ page }) => nothingOverHttp(page));

  test('iPhone over https: the button says what to do, and closing returns the focus', async ({ context, page, baseURL }) => {
    await openBehindLogin(context, page, baseURL!, '#settings', false);
    await installButton(page).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('In the Share menu, tap "Add to Home Screen".');
    await dialog.getByRole('button', { name: 'Close', exact: true }).click();
    await expect(installButton(page)).toBeFocused();
  });
});

test.describe('on an iPad that calls itself a Mac', () => {
  test.use({ userAgent: phones.ipad });

  test('iPhone over https: the iPad has the button too', async ({ context, page, baseURL }) => {
    await page.addInitScript(() => Object.defineProperty(navigator, 'maxTouchPoints', { get: () => 5 }));
    await openBehindLogin(context, page, baseURL!, '#settings', false);
    await expect(installButton(page)).toBeVisible();
  });
});

test('Computer over https: no button, and the browser keeps its own install command', async ({ context, page, baseURL }) => {
  await openBehindLogin(context, page, baseURL!, '#settings', false);
  expect(await offerInstall(page)).toBe(false);
  await expect(page.getByRole('combobox').first()).toBeVisible();
  await expect(installButton(page)).toHaveCount(0);
});

test('Login expired: the lost connection offers to reload, and only the user reloads', async ({ context, page, baseURL }) => {
  const proxy = await openBehindLogin(context, page, baseURL!);
  await expect(reloadButton(page)).toHaveCount(0);
  await page.evaluate(() => { document.body.dataset.same = 'yes'; });
  await proxy.expire(true);
  await expect(reloadButton(page)).toBeVisible();
  // Long enough for several refused attempts.
  await expect.poll(() => proxy.sockets.length).toBeGreaterThan(2);
  await expect(page.locator('body')).toHaveAttribute('data-same', 'yes');
  await reloadButton(page).click();
  await expect(page).toHaveTitle('Proxy login');
});

test('Login expired while the stream stays open: the failed command offers to reload and is not sent again', async ({ context, page, baseURL }) => {
  const proxy = await openBehindLogin(context, page, baseURL!);
  await proxy.expire(false);
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(page.getByText('Outcome unknown. Check the charger state.')).toBeVisible();
  await expect(page.locator('main')).not.toContainText('session has ended');
  await expect(reloadButton(page)).toHaveCount(1);
  expect(proxy.posts()).toEqual(['/api/v1/commands/pause']);
  await reloadButton(page).click();
  await expect(page).toHaveTitle('Proxy login');
  expect(proxy.posts()).toEqual(['/api/v1/commands/pause']);
});

test('Login expired at the installer password: the failure offers to reload', async ({ context, page, baseURL }) => {
  const proxy = await openBehindLogin(context, page, baseURL!, '#access');
  await proxy.expire(false);
  await page.getByLabel('Installer password', { exact: true }).fill(pin);
  await page.getByRole('button', { name: 'Unlock', exact: true }).click();
  await expect(page.getByText('Request failed. Please try again later.')).toBeVisible();
  await expect(reloadButton(page)).toHaveCount(1);
});

test('a temporary limit that got no answer offers to reload in its window', async ({ context, page, baseURL }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  const proxy = await openBehindLogin(context, page, baseURL!);
  await page.getByRole('button', { name: 'Charging limit', exact: true }).click();
  await proxy.expire(false);
  await page.getByRole('button', { name: 'Apply limit', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('button', { name: 'Reload the page', exact: true })).toBeVisible();
});

test('Connection lost over http: no reload button', async ({ page }) => {
  let socket: WebSocketRoute | undefined;
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('/api/v1/events', ws => {
    if (socket) return ws.close();
    socket = ws;
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
  });
  await page.route('/api/v1/commands/**', route => route.abort());
  await page.goto('/');
  await page.getByRole('button', { name: 'Pause', exact: true }).click();
  await expect(page.getByText('Outcome unknown. Check the charger state.')).toBeVisible();
  await expect(reloadButton(page)).toHaveCount(0);
  await socket!.close();
  await expect(page.getByText('No connection to the charger. Reconnecting…')).toBeVisible();
  await expect(reloadButton(page)).toHaveCount(0);
});

for (const colorScheme of ['light', 'dark'] as const) {
  test.describe(`small phone, French, ${colorScheme}`, () => {
    test.use({ viewport: { width: 360, height: 640 }, locale: 'fr-FR', userAgent: phones.android, colorScheme });

    test('the install and reload buttons are 44 px targets and pass the accessibility check', async ({ context, page, baseURL }) => {
      await page.addInitScript({ content: axe.source });
      const proxy = await openBehindLogin(context, page, baseURL!, '#settings');
      await offerInstall(page);
      await expect(installButton(page)).toBeVisible();
      expect((await installButton(page).boundingBox())!.height).toBeGreaterThanOrEqual(44);
      await audit(page);
      await page.screenshot({ path: `test-results/screens/install-settings-fr-${colorScheme}.png` });
      await page.evaluate(() => { location.hash = 'charge'; });
      await proxy.expire(true);
      await expect(reloadButton(page)).toBeVisible();
      expect((await reloadButton(page).boundingBox())!.height).toBeGreaterThanOrEqual(44);
      await audit(page);
      await page.screenshot({ path: `test-results/screens/install-lost-fr-${colorScheme}.png` });
    });
  });
}
