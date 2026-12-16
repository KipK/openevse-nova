import { readFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));

test('native confirmation sends a raw ESP32 image and shows the new version after the UI reload', async ({ page }) => {
  const snapshot = states.charging;
  const old = { ...info, firmware_version: '1.0', build: 'old' };
  const next = { ...info, firmware_version: '2.0', build: 'new' };
  const password = ' installer42 ';
  const bytes = Buffer.alloc(512);
  bytes.writeUInt32LE(0xabcd5432, 32);
  bytes.write('2.0+new', 48);
  bytes.write('nova-esp32', 80);
  let uploaded = false;
  let loads = 0;
  let streamClosed = false;
  page.on('load', () => { loads++; });

  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.onClose(() => {
      streamClosed = true;
      ws.close();
    });
    ws.send(JSON.stringify({ type: 'state', state: snapshot }));
    ws.send(JSON.stringify({ type: 'info', info: uploaded ? next : old }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/firmware', async route => {
    expect(streamClosed).toBe(true);
    expect(route.request().method()).toBe('POST');
    const headers = await route.request().allHeaders();
    expect(headers['content-type']).toBe('application/octet-stream');
    expect(headers.authorization).toBe('Bearer 0123456789abcdef0123456789abcdef');
    expect(headers['nova-installer-pin']).toBe(btoa(password));
    expect(route.request().postDataBuffer()).toEqual(bytes);
    uploaded = true;
    await route.fulfill({ status: 202, json: { project: 'nova-esp32', version: '2.0+new', foreign: false } });
  });

  await page.goto('/#update');
  const pin = page.getByLabel('Installer password', { exact: true });
  await pin.fill('valid123');
  await page.getByRole('button', { name: 'Unlock', exact: true }).click();
  await page.getByLabel('Firmware image').setInputFiles({ name: 'firmware.bin', mimeType: 'application/octet-stream', buffer: bytes });
  await expect(page.getByText('Image: nova-esp32 · 2.0+new')).toBeVisible();
  await pin.fill(password);
  await page.getByRole('button', { name: 'Review installation' }).click();
  const dialog = page.getByRole('dialog', { name: 'Confirm Nova firmware update' });
  await expect(dialog).toBeVisible();
  expect(await dialog.evaluate(element => element.matches(':modal'))).toBe(true);
  expect(uploaded).toBe(false);
  await dialog.getByRole('button', { name: 'Install firmware' }).click();
  await expect(page.getByText('Restarting…')).toBeVisible();
  await expect(page.getByText('Running version: 2.0 · new')).toBeVisible({ timeout: 8000 });
  await expect.poll(() => loads).toBe(2);
  await expect(page.getByRole('button', { name: 'Unlock', exact: true })).toBeVisible();
});
