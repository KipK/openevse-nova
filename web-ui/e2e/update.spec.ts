import { readFileSync } from 'node:fs';
import { createServer, type IncomingHttpHeaders } from 'node:http';
import type { AddressInfo } from 'node:net';
import { expect, test } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));

test('native confirmation sends a raw ESP32 image and shows the new version after the UI reload', async ({ page, request: preview }) => {
  const snapshot = states.charging;
  const old = { ...info, firmware_version: '1.0', build: 'old' };
  const next = { ...info, firmware_version: '2.0', build: 'new' };
  const password = ' installer42 ';
  const bytes = Buffer.alloc(512);
  bytes.writeUInt32LE(0xabcd5432, 32);
  bytes.write('2.0+new', 48);
  bytes.write('nova-esp32', 80);
  let upload: { streamClosed: boolean; method?: string; headers: IncomingHttpHeaders; body: Buffer } | undefined;
  let reloads = 0;
  let streamClosed = false;
  // The unit: the built UI, and a real request for the image, because Playwright cannot read the body of a File upload in WebKit.
  const unit = createServer(async (request, response) => {
    if (request.url === '/api/v1/installer/firmware') {
      const { method, headers } = request;
      upload = { streamClosed, method, headers, body: Buffer.concat(await request.toArray()) };
      response.writeHead(202, { 'Content-Type': 'application/json' });
      response.end(JSON.stringify({ project: 'nova-esp32', version: '2.0+new', foreign: false }));
      return;
    }
    const asset = await preview.get(request.url!);
    response.writeHead(asset.status(), {
      'Content-Type': asset.headers()['content-type'],
      'Content-Security-Policy': asset.headers()['content-security-policy'],
    });
    response.end(await asset.body());
  });
  await new Promise<void>(resolve => { unit.listen(0, 'localhost', resolve); });
  const origin = `http://localhost:${(unit.address() as AddressInfo).port}`;

  await page.route(origin + '/api/v1/state', route => route.fulfill({ json: snapshot }));
  await page.routeWebSocket(origin.replace('http', 'ws') + '/api/v1/events', ws => {
    ws.onClose(() => {
      streamClosed = true;
      ws.close();
    });
    ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    ws.send(JSON.stringify({ type: 'info', info: upload ? next : old }));
  });
  await page.route(origin + '/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));

  await page.goto(origin + '/#update');
  // Counted from here: Firefox also reports the load of the initial about:blank.
  page.on('load', () => { reloads++; });
  const pin = page.getByLabel('Installer password', { exact: true });
  await pin.fill('valid123');
  await page.getByRole('button', { name: 'Unlock', exact: true }).click();
  await page.getByLabel('Firmware image').setInputFiles({ name: 'firmware.bin', mimeType: 'application/octet-stream', buffer: bytes });
  await expect(page.getByText('Image: nova-esp32 · 2.0+new')).toBeVisible();
  await page.getByRole('button', { name: 'Review installation' }).click();
  const dialog = page.getByRole('dialog', { name: 'Confirm Nova firmware update' });
  await expect(dialog).toBeVisible();
  await dialog.getByLabel('Installer password', { exact: true }).fill(password);
  expect(await dialog.evaluate(element => element.matches(':modal'))).toBe(true);
  expect(upload).toBeUndefined();
  await dialog.getByRole('button', { name: 'Install firmware' }).click();
  await expect(page.getByText('Restarting…')).toBeVisible();
  expect(upload).toMatchObject({
    streamClosed: true,
    method: 'POST',
    headers: {
      'content-type': 'application/octet-stream',
      authorization: 'Bearer 0123456789abcdef0123456789abcdef',
      'nova-installer-pin': btoa(password),
    },
  });
  expect(upload!.body).toEqual(bytes);
  await expect(page.getByText('Running version: 2.0 · new')).toBeVisible({ timeout: 8000 });
  await expect.poll(() => reloads).toBe(1);
  await expect(page.getByRole('button', { name: 'Unlock', exact: true })).toBeVisible();
  await new Promise(resolve => { unit.close(resolve); unit.closeAllConnections(); });
});

test('a published version is read from the site under the page policy, then downloaded by Nova', async ({ page }) => {
  const idle = states.charging;
  const running = { ...idle, closed_gates: ['firmware_update'], firmware_update: { received_bytes: 400, total_bytes: 1000 } };
  const published = { ...info, build: 'v1.1.0', open_pages: ['firmware'] };
  let asked: string | null = null;
  let streams = 0;
  await page.route('**/api/v1/state', route => route.fulfill({ json: asked ? running : idle }));
  await page.routeWebSocket('**/api/v1/events', ws => {
    streams++;
    ws.onClose(() => ws.close());
    ws.send(JSON.stringify({ type: 'state', state: asked ? running : idle }));
    ws.send(JSON.stringify({ type: 'info', info: published }));
  });
  await page.route('https://kipk.github.io/openevse-nova/latest.json', route => route.fulfill({
    headers: { 'access-control-allow-origin': '*' }, json: { stable: 'v1.2.0' },
  }));
  // A proxy that gives up.
  await page.route('**/api/v1/installer/firmware/download', route => {
    asked = route.request().postData();
    return route.fulfill({ status: 504, contentType: 'text/html', body: '<html>Gateway Timeout</html>' });
  });

  await page.goto('/#update');
  await page.getByRole('button', { name: 'Check for updates', exact: true }).click();
  await page.getByRole('button', { name: 'Install v1.2.0' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Install firmware' }).click();
  await expect(page.getByText('Update in progress. You can close this page.')).toBeVisible();
  await expect(page.getByRole('progressbar')).toHaveAttribute('value', '0.4');
  expect(asked).toBe('{"version":"v1.2.0"}');
  expect(streams).toBe(2);
});

// The order of the real charger: the 502 first, the gate open about a second later.
test('a failed download keeps its reason while the gate is still closed', async ({ page }) => {
  const idle = states.charging;
  const held = { ...idle, closed_gates: ['firmware_update'] };
  const published = { ...info, build: 'v1.1.0', open_pages: ['firmware'] };
  let failed = false;
  let opened = false;
  await page.route('**/api/v1/state', route => route.fulfill({ json: idle }));
  await page.routeWebSocket('**/api/v1/events', ws => {
    ws.onClose(() => ws.close());
    ws.send(JSON.stringify({ type: 'state', state: failed ? held : idle }));
    ws.send(JSON.stringify({ type: 'info', info: published }));
    if (failed) setTimeout(() => { ws.send(JSON.stringify({ type: 'state', state: idle })); opened = true; }, 1000);
  });
  await page.route('https://kipk.github.io/openevse-nova/latest.json', route => route.fulfill({
    headers: { 'access-control-allow-origin': '*' }, json: { stable: 'v1.2.0' },
  }));
  await page.route('**/api/v1/installer/firmware/download', route => {
    failed = true;
    return route.fulfill({ status: 502, json: { error: { code: 'download_failed', reason: 'not_published' } } });
  });

  await page.goto('/#update');
  await page.getByRole('button', { name: 'Check for updates', exact: true }).click();
  await page.getByRole('button', { name: 'Install v1.2.0' }).click();
  await page.getByRole('dialog').getByRole('button', { name: 'Install firmware' }).click();
  const reason = page.getByText('This version is not ready yet. Try again in ten minutes.');
  await expect(reason).toBeVisible();
  await expect(page.getByText('Update in progress')).toHaveCount(0);
  await expect.poll(() => opened).toBe(true);
  await expect(reason).toBeVisible();
  await expect(page.getByRole('button', { name: 'Install v1.2.0' })).toBeEnabled();
});

// The order of B34 is the browser's own `localeCompare`.
test('each channel is offered with its warnings', async ({ page }) => {
  const published = { ...info, build: 'v1.3.0-beta.10', open_pages: ['firmware'] };
  await page.route('**/api/v1/state', route => route.fulfill({ json: states.charging }));
  await page.routeWebSocket('**/api/v1/events', ws => {
    ws.onClose(() => ws.close());
    ws.send(JSON.stringify({ type: 'state', state: states.charging }));
    ws.send(JSON.stringify({ type: 'info', info: published }));
  });
  let latest: Record<string, string> = { stable: 'v1.3.0', beta: 'v1.3.0-beta.9' };
  await page.route('https://kipk.github.io/openevse-nova/latest.json', route => route.fulfill({
    headers: { 'access-control-allow-origin': '*' }, json: latest,
  }));

  await page.goto('/#firmware');
  const versions = page.getByLabel('Versions', { exact: true });
  const check = page.getByRole('button', { name: 'Check for updates', exact: true });
  const older = page.getByText('This version may be older.');
  await expect(versions).toHaveValue('beta');
  await check.click();
  await expect(page.getByRole('button', { name: 'Install v1.3.0-beta.9' })).toBeVisible();
  await expect(older).toBeVisible();
  await versions.selectOption('stable');
  await expect(page.getByRole('button', { name: 'Install v1.3.0' })).toBeVisible();
  await expect(older).toHaveCount(0);
  latest = { development: 'ccccccc' };
  await check.click();
  await expect(page.getByText('No other version in this channel.')).toBeVisible();
  await versions.selectOption('development');
  await expect(page.getByRole('button', { name: 'Install ccccccc' })).toBeVisible();
  await expect(page.getByText('Test version,')).toBeVisible();
  await expect(older).toBeVisible();
});
