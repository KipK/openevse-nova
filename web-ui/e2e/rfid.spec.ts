// Access by badge (change m4-rfid): the Access page and what Charge says of it, in both languages.
import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const shots = process.env.NOVA_SCREENS;
const waiting = {
  ...states.charging, rfid: 'waiting', remote_start: true, closed_gates: ['rfid'], vehicle_connected: true,
  status: { kind: 'paused', paused_by: 'gate', fault_state: null }, requested: { kind: 'pause', current_ma: null },
  measurements: { ...states.charging.measurements, current_ma: { ...states.charging.measurements.current_ma, value: 0 }, power_w: null },
};

async function serve(page: Page, state: object, access: object = {}) {
  let doc = {
    required: true, remote_start: false, reader_ok: true, record_ok: true, badges: ['Anna', 'Marc'],
    scan: { waiting: false, left_s: null as number | null, result: null as string | null }, ...access,
  };
  const writes: string[] = [];
  await page.route('/api/v1/state', route => route.fulfill({ json: state }));
  await page.routeWebSocket('/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state }));
    ws.send(JSON.stringify({ type: 'info', info }));
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/commands/resume', route => {
    writes.push('resume');
    return route.fulfill({ json: { settings_rev: 1 } });
  });
  await page.route(/\/api\/v1\/installer\/rfid/, route => {
    const request = route.request();
    const action = new URL(request.url()).pathname.split('/rfid')[1]!;
    if (request.method() !== 'GET') writes.push(`${request.method()} ${action} ${request.postData()}`);
    if (action === '/scan') doc.scan = { waiting: true, left_s: 47, result: null };
    if (action === '/cancel') doc.scan = { waiting: false, left_s: null, result: 'cancelled' };
    if (request.method() === 'PUT') doc = { ...doc, ...request.postDataJSON() };
    return route.fulfill({ json: doc });
  });
  return { writes, finish: (result: string) => { doc.scan = { waiting: false, left_s: null, result }; } };
}

/** No sideways scroll at phone width, no accessibility fault, and a picture when asked for. */
async function check(page: Page, name: string) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  const violations = await page.evaluate(async source => {
    // The page's CSP refuses an added script: evaluate axe in the test's own world.
    if (!(window as never as { axe?: unknown }).axe) new Function(source)();
    return (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id);
  }, axe.source);
  expect(violations).toEqual([]);
  if (shots) await page.screenshot({
    path: `${shots}/${name}.png`, fullPage: true,
    // In a whole-page picture the fixed tabs would cross the middle of it.
    style: name.startsWith('access') ? 'nav { display: none !important }' : undefined,
  });
}

for (const [locale, text] of [
  ['en-GB', {
    password: 'Installer password', unlock: 'Unlock', remote: 'Allow start without badge from the web page or MQTT', cancel: 'Cancel', allow: 'Allow',
    warning: 'Anyone on this network can start without a badge from the web page, and through MQTT if commands are enabled. At the charger, a badge is always needed.',
    name: 'Badge name', add: 'Add badge', left: '47 s left', known: 'This badge already exists.', required: 'Require a badge to charge',
    reader: 'The badge reader does not respond.', wait: 'Present your badge to charge.', start: 'Start without badge',
    unlimited: 'Start without badge or limit', reached: 'Stopped after', unknown: 'Unknown badge.',
    damaged: 'Badge settings are damaged: turn protection off.',
  }],
  ['fr-FR', {
    password: 'Mot de passe installateur', unlock: 'Déverrouiller', remote: 'Autoriser le démarrage sans badge depuis la page web ou MQTT', cancel: 'Annuler',
    allow: 'Autoriser',
    warning: 'Toute personne sur ce réseau pourra démarrer sans badge depuis la page web, et via MQTT si les commandes sont activées. Sur la borne, il faut toujours un badge.',
    name: 'Nom du badge', add: 'Ajouter un badge', left: 'encore 47 s', known: 'Ce badge existe déjà.',
    required: 'Exiger un badge pour charger', reader: 'Le lecteur de badge ne répond pas.',
    wait: 'Présentez votre badge pour charger.', start: 'Démarrer sans badge', unlimited: 'Démarrer sans badge ni limite',
    reached: 'Arrêtée après', unknown: 'Badge inconnu.',
    damaged: 'Les réglages des badges sont abîmés : désactivez la protection.',
  }],
] as const) {
  const lang = locale.slice(0, 2);
  test.describe(lang, () => {
    test.use({ locale, viewport: { width: 360, height: 640 }, bypassCSP: true });

    async function access(page: Page, over: object = {}) {
      const fake = await serve(page, states.charging, over);
      await page.goto('/#access');
      await page.getByLabel(text.password, { exact: true }).fill('novatest42');
      await page.getByRole('button', { name: text.unlock, exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Badges' })).toBeVisible();
      return fake;
    }

    test('confirm the scope of remote start', async ({ page }) => {
      const fake = await access(page);
      await check(page, `access-list-${lang}`);
      await expect(page.getByRole('button', { name: lang === 'fr' ? 'Aide : Badges' : 'Help: Badges', exact: true })).toBeVisible();
      const remote = page.getByRole('checkbox', { name: text.remote });
      await remote.click();
      await expect(page.getByRole('alert')).toHaveText(text.warning);
      await check(page, `access-warning-${lang}`);
      await page.getByRole('button', { name: text.cancel, exact: true }).click();
      await expect(remote).not.toBeChecked();
      expect(fake.writes).toEqual([]);
      await remote.click();
      await page.getByRole('button', { name: text.allow, exact: true }).click();
      await expect(remote).toBeChecked();
      expect(fake.writes).toEqual(['PUT  {"required":true,"remote_start":true}']);
    });

    test('add a badge already enrolled', async ({ page }) => {
      const fake = await access(page);
      await page.getByLabel(text.name).fill('Paul');
      await page.getByRole('button', { name: text.add }).click();
      await expect(page.getByRole('timer')).toContainText(text.left);
      await check(page, `access-waiting-${lang}`);
      fake.finish('already_known');
      await expect(page.getByText(text.known)).toBeVisible();
      await expect(page.getByRole('listitem')).toHaveCount(2);
    });

    test('a broken reader leaves protection to turn off', async ({ page }) => {
      const fake = await access(page, { reader_ok: false });
      await expect(page.getByText(text.reader)).toBeVisible();
      await page.getByRole('checkbox', { name: text.required }).click();
      await expect(page.getByRole('checkbox', { name: text.required })).not.toBeChecked();
      expect(fake.writes).toEqual(['PUT  {"required":false,"remote_start":false}']);
    });

    test('a damaged record is said', async ({ page }) => {
      await access(page, { record_ok: false, badges: [] });
      await expect(page.getByText(text.damaged)).toBeVisible();
      await check(page, `access-damaged-${lang}`);
    });

    test('a plain wait offers no start without a badge', async ({ page }) => {
      await serve(page, { ...waiting, remote_start: false });
      await page.goto('/');
      await expect(page.locator('.banner')).toContainText(text.wait);
      await expect(page.locator('.main-action')).toHaveCount(0);
      await check(page, `charge-wait-plain-${lang}`);
    });

    test('a wait during a slot can be started without a badge, only on a press', async ({ page }) => {
      const fake = await serve(page, { ...waiting, mode: 'scheduled' });
      await page.goto('/');
      await expect(page.locator('.banner')).toContainText(text.wait);
      await check(page, `charge-wait-${lang}`);
      expect(fake.writes).toEqual([]);
      await page.getByRole('button', { name: text.start, exact: true }).click();
      await expect.poll(() => fake.writes).toEqual(['resume']);
    });

    test('a reached limit says both consequences', async ({ page }) => {
      await serve(page, { ...waiting, session_limit: { target_wh: 10000, used_wh: 10000, reached: true },
        closed_gates: ['session_limit', 'rfid'] });
      await page.goto('/');
      await expect(page.locator('.banner')).toContainText(text.wait);
      await expect(page.locator('.banner')).toContainText(text.reached);
      await expect(page.getByRole('button', { name: text.unlimited })).toBeVisible();
      await check(page, `charge-wait-limit-${lang}`);
    });

    for (const [rfid, message] of [['unknown_badge', text.unknown], ['reader_error', text.reader],
      ['settings_error', text.damaged]] as const) {
      test(`Charge says ${rfid}`, async ({ page }) => {
        await serve(page, { ...waiting, rfid });
        await page.goto('/');
        await expect(page.locator('.banner')).toContainText(message);
        await check(page, `charge-${rfid}-${lang}`);
      });
    }
  });
}
