import { readFileSync } from 'node:fs';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { gzipSync } from 'node:zlib';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const boot = '#boot';
const ring = '#boot circle';

async function fakeApi(page: Page) {
  await page.route('/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('/api/v1/events', ws => ws.send(JSON.stringify({ type: 'state', state: states.charging })));
}

// Holds app.js until the returned function is called.
async function holdScript(page: Page) {
  let release!: () => void;
  const held = new Promise<void>(resolve => { release = resolve; });
  await page.route('/app.js', async route => {
    await held;
    await route.continue();
  });
  return release;
}

// Moves the CSS animations of the loading screen to a given time, so no test waits for them.
async function seek(page: Page, ms: number) {
  await page.evaluate(time => {
    for (const animation of document.getAnimations()) {
      animation.pause();
      animation.currentTime = time;
    }
  }, ms);
}

const animationNames = (page: Page) => page.evaluate(
  () => document.getAnimations().map(animation => (animation as CSSAnimation).animationName).sort());

test('the page declares its icon and requests only itself, app.js and the API (INV1, INV3)', async ({ page, baseURL }) => {
  await fakeApi(page);
  const requests: string[] = [];
  page.on('request', request => { if (!request.url().startsWith('data:')) requests.push(new URL(request.url()).pathname); });
  await page.goto(baseURL!);
  await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
  await expect(page.locator(boot)).toHaveCount(0);
  const links = page.locator('link[rel*="icon"]');
  await expect(links).toHaveCount(1);
  expect(await links.getAttribute('href')).toMatch(/^data:image\/svg\+xml,/);
  expect(requests.filter(path => !path.startsWith('/api/v1/')).sort()).toEqual(['/', '/app.js']);
});

test('the iPhone icon is the tab icon, opaque, 180 by 180', async ({ page }) => {
  await fakeApi(page);
  await page.goto('/');
  const result = await page.evaluate(async () => {
    const load = async (src: string) => {
      const image = new Image();
      image.src = src;
      await image.decode();
      return image;
    };
    const pixels = (image: HTMLImageElement) => {
      const canvas = document.createElement('canvas');
      canvas.width = canvas.height = 180;
      const context = canvas.getContext('2d')!;
      context.drawImage(image, 0, 0, 180, 180);
      return context.getImageData(0, 0, 180, 180).data;
    };
    const href = document.querySelector('link[rel="icon"]')!.getAttribute('href')!;
    // Firefox draws an SVG on a canvas only with a size of its own.
    const png = await load('/apple-touch-icon.png');
    const drawn = pixels(await load(href.replace('viewBox', "width='180' height='180' viewBox")));
    const file = pixels(png);
    // The corners are round in the SVG and square in the file: iOS rounds them itself.
    const corner = (v: number) => v < 42 || v >= 138;
    let compared = 0;
    let different = 0;
    let transparent = 0;
    for (let i = 0; i < file.length; i += 4) {
      if (file[i + 3] !== 255) transparent++;
      if (corner((i / 4) % 180) && corner(Math.floor(i / 720))) continue;
      compared++;
      if ([0, 1, 2].some(channel => Math.abs(file[i + channel] - drawn[i + channel]) > 48)) different++;
    }
    return { size: [png.naturalWidth, png.naturalHeight], transparent, share: different / compared };
  });
  expect(result.size).toEqual([180, 180]);
  expect(result.transparent).toBe(0);
  expect(result.share).toBeLessThan(0.01);
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`slow load, ${colorScheme}: the N at once, the ring after 0.5 s, both gone when mounted`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await page.emulateMedia({ colorScheme });
    await fakeApi(page);
    const release = await holdScript(page);
    await page.goto('/', { waitUntil: 'commit' });
    const icon = page.locator('#boot svg');
    await expect(icon).toBeVisible();
    // Only the ring is animated: nothing delays the N.
    expect(await animationNames(page)).toEqual(['boot-show', 'boot-turn']);
    await seek(page, 0);
    await expect(icon).toBeVisible();
    await expect(page.locator(ring)).toBeHidden();
    await seek(page, 499);
    await expect(page.locator(ring)).toBeHidden();
    await seek(page, 800);
    await expect(page.locator(ring)).toBeVisible();

    const centre = async (selector: string) => {
      const box = (await page.locator(selector).boundingBox())!;
      return [box.x + box.width / 2, box.y + box.height / 2];
    };
    for (const [x, y] of [await centre('#boot rect'), await centre(ring)]) {
      expect(Math.abs(x - 180)).toBeLessThan(1);
      expect(Math.abs(y - 320)).toBeLessThan(1);
    }
    expect(await page.evaluate(() => [getComputedStyle(document.documentElement).backgroundColor, getComputedStyle(document.documentElement).color]))
      .toEqual(colorScheme === 'light' ? ['rgb(245, 244, 240)', 'rgb(29, 37, 41)'] : ['rgb(16, 23, 25)', 'rgb(240, 243, 239)']);

    release();
    await expect(page.getByRole('heading', { level: 1 })).toBeVisible();
    await expect(page.locator(boot)).toHaveCount(0);
  });
}

test('a browser in French sees no text before French is there', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, locale: 'fr-FR' });
  try {
    await fakeApi(page);
    let release!: () => void;
    const held = new Promise<void>(resolve => { release = resolve; });
    await page.route('/api/v1/languages/fr', async route => {
      await held;
      await route.continue();
    });
    const asked = page.waitForRequest('**/api/v1/languages/fr');
    await page.goto('/');
    await asked;
    await expect(page.locator(boot)).toBeVisible();
    await expect(page.locator('#app')).toBeEmpty();
    release();
    await expect(page.locator('html')).toHaveAttribute('lang', 'fr');
    await expect(page.getByRole('link', { name: 'Réglages' })).toBeVisible();
    await expect(page.locator(boot)).toHaveCount(0);
  } finally {
    await page.close();
  }
});

// A real server: the browser itself must fail to decompress what it receives.
test('a cut pack leaves the page in English', async ({ page, baseURL }) => {
  const pack = gzipSync(readFileSync(new URL('../src/locales/fr.json', import.meta.url)));
  let sent = 0;
  const unit = createServer(async (request, response) => {
    if (request.url === '/api/v1/languages/fr') {
      sent++;
      response.writeHead(200, { 'content-type': 'application/json', 'content-encoding': 'gzip' });
      return response.end(pack.subarray(0, pack.length / 2));
    }
    const asset = await fetch(baseURL + request.url!);
    response.writeHead(asset.status, { 'content-type': asset.headers.get('content-type') ?? '' });
    response.end(Buffer.from(await asset.arrayBuffer()));
  });
  await new Promise<void>(resolve => unit.listen(0, '127.0.0.1', resolve));
  try {
    await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
    await page.routeWebSocket(/.*/, ws => ws.close());
    await page.goto(`http://127.0.0.1:${(unit.address() as AddressInfo).port}/`);
    await expect(page.getByText('Waiting for charger data')).toBeVisible();
    await expect(page.locator('html')).toHaveAttribute('lang', 'en');
    expect(sent).toBe(1);
  } finally {
    unit.closeAllConnections();
    unit.close();
  }
});

test('an unreachable charger shows the application, not the loading screen (INV1)', async ({ page }) => {
  await page.route('/api/v1/**', route => route.abort());
  await page.routeWebSocket('/api/v1/events', ws => ws.close());
  await page.goto('/');
  await expect(page.getByText('Waiting for charger data')).toBeVisible();
  await expect(page.locator(boot)).toHaveCount(0);
});

test('reduced motion: the ring is shown and does not turn', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  await holdScript(page);
  await page.goto('/', { waitUntil: 'commit' });
  await expect(page.locator('#boot svg')).toBeVisible();
  expect(await animationNames(page)).toEqual(['boot-show']);
  await seek(page, 600);
  await expect(page.locator(ring)).toBeVisible();
});

for (const [name, answer] of [['missing', undefined], ['failing at start', 'throw new Error("boot test")']] as const) {
  test(`script ${name}: the named loader stays and turns without end`, async ({ page }) => {
    await page.route('/app.js', route => answer ? route.fulfill({ contentType: 'text/javascript', body: answer }) : route.abort());
    await page.goto('/');
    const loader = page.getByRole('progressbar', { name: 'OpenEVSE Nova' });
    await expect(loader).toBeVisible();
    await expect(loader).toHaveText('');
    expect(await page.evaluate(() => document.getAnimations()
      .some(animation => animation.effect!.getComputedTiming().endTime === Infinity))).toBe(true);
    await seek(page, 60_000);
    await expect(page.locator(ring)).toBeVisible();
  });
}

test('without JavaScript only the message is shown', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, javaScriptEnabled: false });
  try {
    await page.goto('/');
    await expect(page.getByRole('link', { name: '/api/v1/info' })).toBeVisible();
    await expect(page.locator(boot)).toBeHidden();
  } finally {
    await page.close();
  }
});
