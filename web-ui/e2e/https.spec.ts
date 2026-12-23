import { readFileSync } from 'node:fs';
import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const site = 'https://nova.example.org';
const token = '0123456789abcdef0123456789abcdef';
const pin = 'a~!3-secret';

// Nova behind an https proxy with a login page: without the login cookie, every request is refused.
async function openBehindLogin(context: BrowserContext, page: Page, baseURL: string) {
  // Playwright's WebKit does not show the cookies of a routed request; to a real server it sends them.
  test.skip(context.browser()!.browserType().name() === 'webkit', 'routed requests have no cookies');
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
    if (!(await request.allHeaders()).cookie?.includes('login=yes')) {
      refused.push(path);
      return route.fulfill({ status: 401, body: 'login' });
    }
    reached.push({ method: request.method(), path });
    if (path === '/api/v1/state') return route.fulfill({ json: states.charging });
    if (path === '/api/v1/auth/login') return route.fulfill({ json: { token, idle_timeout_s: 600, expires_in_s: 3600 } });
    if (path.startsWith('/api/')) return route.fulfill({ json: {} });
    return route.fulfill({ response: await context.request.get(baseURL + path) });
  });
  await page.routeWebSocket(/.*/, ws => {
    sockets.push(ws.url());
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
  });
  await page.goto(site);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  return { reached, refused, elsewhere, sockets };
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

test('the installer token and password stay out of cookies, storage and addresses (INV3)', async ({ context, page, baseURL }) => {
  await openBehindLogin(context, page, baseURL!);
  const addresses: string[] = [];
  page.on('request', request => addresses.push(request.url()));
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.getByRole('link', { name: 'Installer' }).click();
  const input = page.getByLabel('Installer password', { exact: true });
  await input.fill(pin);
  await input.press('Enter');
  await expect(page.getByRole('button', { name: 'Lock', exact: true })).toBeVisible();
  const kept = JSON.stringify([
    await context.cookies(),
    await page.evaluate(() => [document.cookie, location.href, { ...localStorage }, { ...sessionStorage }]),
    addresses,
  ]);
  expect(kept).toContain('/api/v1/auth/login');
  expect(kept).not.toContain(token);
  expect(kept).not.toContain(pin);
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
