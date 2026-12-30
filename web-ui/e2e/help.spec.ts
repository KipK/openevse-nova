import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import axe from 'axe-core';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

// The help window (change m2-online-help) under the firmware's own Content-Security-Policy: nothing here bypasses it.
const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const help = 'https://raw.githubusercontent.com/KipK/openevse-nova/main/docs/help/';

/** As long as a help file may be, with a word too long for a phone. */
const longest = (() => {
  const end = '\n\n[Guide complet (en anglais)](../../mqtt-meter-recipe.md#6-voltage)\n';
  const start = '# Titre\n\nUn mot interminable : maison/energie/compteur/linky/puissance_instantanee_apparente_soutiree.\n\n- **En gras** : ';
  return start + 'la puissance de toute la maison, voiture comprise. '.repeat(40).slice(0, 1500 - start.length - end.length) + end;
})();

const names = ['grid_power', 'grid_voltage', 'grid_current_l1', 'grid_current_l2', 'grid_current_l3', 'grid_power_limit'];
const measurements = {
  ...Object.fromEntries(names.map(name => [`${name}_topic`, ''])), use_retained: false, http_inputs: [], mqtt_state: 'connected',
  readings: Object.fromEntries(names.map(name => [name, null])),
};
const mqtt = {
  enabled: true, host: 'broker.lan', port: 1883, protocol: '5', client_id: 'nova', user: '', base_topic: 'nova/garage', home_assistant: false, accept_commands: false, password_set: false,
  status: { state: 'connected', last_error: null, last_error_age_ms: null, connected_for_ms: 800, dropped: { retained: 0, unknown_topic: 0, oversized: 0 } },
};

/** The fake unit and the fake GitHub. Returns every request that left for another host. */
async function serve(page: Page, texts: (path: string) => string | null = () => longest) {
  const snapshot = states.sheddingFallback;
  await page.addInitScript({ content: axe.source });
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
  await page.route('/api/v1/installer/limits', route => route.fulfill(
    { json: { max_current_ma: 32000, phases: 3, phases_defaulted: false, saved: true, apply_pending: false } }));
  await page.route('/api/v1/installer/shedding', route => route.fulfill(
    { json: { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 60, fallback: 'stop', rise_filter_s: 60 } }));
  const away: { url: string; headers: Record<string, string> }[] = [];
  page.context().on('request', request => {
    if (!request.url().startsWith('http://localhost')) away.push({ url: request.url(), headers: request.headers() });
  });
  await page.context().route('https://raw.githubusercontent.com/**', route => {
    const body = texts(route.request().url().slice(help.length));
    return route.fulfill({ status: body === null ? 404 : 200, body: body ?? '404: Not Found', contentType: 'text/plain; charset=utf-8',
      headers: { 'access-control-allow-origin': '*' } });
  });
  await page.context().route('https://github.com/**', route => route.fulfill({ body: 'guide', contentType: 'text/plain' }));
  return away;
}

async function open(page: Page, hash: string) {
  const response = await page.goto('/' + hash);
  expect(response!.headers()['content-security-policy']).toContain("script-src 'self'");
  await page.getByLabel('Mot de passe installateur', { exact: true }).fill('novatest42');
  await page.getByRole('button', { name: 'Déverrouiller', exact: true }).click();
  await expect(page.getByRole('button', { name: 'Enregistrer', exact: true })).toBeVisible();
}

async function audit(page: Page) {
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  expect(await page.evaluate(async () =>
    (await (window as never as { axe: typeof axe }).axe.run()).violations.map(violation => violation.id))).toEqual([]);
}

test.use({ viewport: { width: 360, height: 640 }, locale: 'fr-FR' });

test('the page behind an open window does not scroll', async ({ page }) => {
  await serve(page, () => '# Titre\n\nUn texte court.\n\n[Guide complet (en anglais)](../../mqtt-meter-recipe.md#6-voltage)\n');
  await open(page, '#measurements');
  await page.locator('button.help').first().click();
  await expect(page.getByText('Un texte court.')).toBeVisible();
  // The wheel over the window, then over the dimmed page above it.
  for (const y of [600, 40]) {
    await page.mouse.move(180, y);
    await page.mouse.wheel(0, 300);
    await page.waitForTimeout(300);
    expect(await page.evaluate(() => scrollY)).toBe(0);
  }
  await page.getByRole('button', { name: 'Fermer', exact: true }).click();
  await page.mouse.wheel(0, 300);
  await expect.poll(() => page.evaluate(() => scrollY)).toBeGreaterThan(0);
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`every link has a colour of the palette, never the browser's own, ${colorScheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await serve(page);
    await open(page, '#measurements');
    // The colours of the visible links that are no token of the theme.
    const strangers = () => page.evaluate(() => {
      const root = getComputedStyle(document.documentElement);
      const probe = document.body.appendChild(document.createElement('i'));
      const palette = ['ink', 'muted', 'limeink', 'blueink', 'greenink', 'amberink', 'redink'].map(name => {
        probe.style.color = root.getPropertyValue('--' + name);
        return getComputedStyle(probe).color;
      });
      probe.remove();
      const links = [...document.querySelectorAll('a')].filter(link => link.checkVisibility());
      return { count: links.length, strangers: links.filter(link => !palette.includes(getComputedStyle(link).color)).map(link => link.textContent) };
    });
    for (const hash of ['charge', 'settings', 'status', 'electrical', 'mqtt', 'measurements', 'shedding', 'developer']) {
      await page.goto('/#' + hash);
      await expect(page.locator('h1')).toBeFocused();
      const found = await strangers();
      expect(found.count).toBeGreaterThan(0);
      expect(found.strangers, hash).toEqual([]);
    }
    await page.goto('/#measurements');
    await page.getByRole('button', { name: 'Aide : Puissance réseau', exact: true }).click();
    await expect(page.getByRole('dialog').getByRole('link')).toBeVisible();
    expect((await strangers()).strangers).toEqual([]);
  });
}

test('nothing leaves for another host before a click on "?", and one click sends one request', async ({ page }) => {
  const away = await serve(page);
  await open(page, '#measurements');
  for (const hash of ['charge', 'history', 'settings', 'status', 'electrical', 'network', 'mqtt', 'measurements', 'shedding', 'firmware', 'solar']) {
    await page.goto('/#' + hash);
    await expect(page.locator('h1')).toBeFocused();
    if (['mqtt', 'measurements', 'shedding'].includes(hash)) await expect(page.locator('button.help').first()).toBeVisible();
  }
  expect(away).toEqual([]);
  await page.goto('/#measurements');
  await page.getByRole('button', { name: 'Aide : Puissance réseau', exact: true }).click();
  await expect(page.getByRole('dialog').getByRole('link')).toBeVisible();
  expect(away.map(request => request.url)).toEqual([help + 'fr/grid_power.md']);
  expect(away[0]!.headers.authorization).toBeUndefined();
  expect(away[0]!.headers.cookie).toBeUndefined();
});

test('keyboard only: the focus goes to the close button, stays inside and returns to the same "?"', async ({ page }) => {
  await serve(page);
  await open(page, '#shedding');
  const button = page.getByRole('button', { name: 'Aide : Quand les valeurs du compteur n’arrivent plus', exact: true });
  await button.focus();
  await page.keyboard.press('Enter');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('button', { name: 'Fermer', exact: true })).toBeFocused();
  await expect(dialog.getByRole('link')).toBeVisible();
  for (let i = 0; i < 4; i += 1) {
    await page.keyboard.press('Tab');
    expect(await page.evaluate(() => !!document.activeElement?.closest('dialog[open]'))).toBe(true);
  }
  await page.keyboard.press('Shift+Tab');
  expect(await page.evaluate(() => !!document.activeElement?.closest('dialog[open]'))).toBe(true);
  await page.keyboard.press('Escape');
  await expect(dialog).toBeHidden();
  await expect(button).toBeFocused();
});

test('an unsaved edit is kept after the guide link', async ({ page }) => {
  await serve(page);
  await open(page, '#measurements');
  const topic = page.locator('#measurement-grid_power-topic');
  await page.locator('#measurement-grid_power-source').selectOption('mqtt');
  await topic.fill('typed/not/saved');
  await page.getByRole('button', { name: 'Aide : Puissance réseau', exact: true }).click();
  const link = page.getByRole('dialog').getByRole('link');
  await expect(link).toHaveAttribute('href', 'https://github.com/KipK/openevse-nova/blob/main/docs/mqtt-meter-recipe.md#6-voltage');
  const popup = page.waitForEvent('popup');
  await link.click();
  const guide = await popup;
  expect(await guide.evaluate(() => window.opener)).toBeNull();
  await guide.close();
  await page.getByRole('button', { name: 'Fermer', exact: true }).click();
  await expect(topic).toHaveValue('typed/not/saved');
});

test('screen reader: the text arrives in a live region, marked English when it replaces the French one', async ({ page }) => {
  const away = await serve(page, path => path.startsWith('en/') ? '# T\n\nEnglish text.\n\n[Guide](../../load-shedding.md#quick-setup)\n' : null);
  await open(page, '#mqtt');
  await page.getByRole('button', { name: 'Aide : Activer MQTT', exact: true }).click();
  await expect(page.locator('dialog [aria-live=polite] [lang=en]')).toContainText('English text.');
  expect(away.map(request => request.url)).toEqual([help + 'fr/mqtt.md', help + 'en/mqtt.md']);
});

for (const colorScheme of ['light', 'dark'] as const) {
  test(`small phone, ${colorScheme}: the three pages and the longest French text`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    await serve(page);
    await open(page, '#measurements');
    for (const [hash, name] of [['measurements', 'Puissance réseau'], ['mqtt', 'Activer MQTT'], ['shedding', 'Activer le délestage']] as const) {
      await page.evaluate(to => { location.hash = to; }, hash);
      const button = page.getByRole('button', { name: `Aide : ${name}`, exact: true });
      await expect(button).toBeVisible();
      await audit(page);
      for (const box of await page.locator('button.help:visible').evaluateAll(all => all.map(one => one.getBoundingClientRect().toJSON()))) {
        expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44);
      }
      // The "?" adds no height to its row, and its target covers no other control.
      expect(await page.evaluate(() => {
        const all = [...document.querySelectorAll('main button.help, main input, main select, main form > button')]
          .filter(one => one.checkVisibility())
          .map(one => ({ name: one.getAttribute('aria-label') ?? one.id, help: one.matches('.help'), box: one.getBoundingClientRect() }));
        return all.flatMap((a, i) => all.slice(i + 1)
          // A pixel of rounding is let through.
          .filter(b => (a.help || b.help) && a.box.left < b.box.right - 1 && b.box.left < a.box.right - 1 &&
            a.box.top < b.box.bottom - 1 && b.box.top < a.box.bottom - 1)
          .map(b => `${a.name} [${a.box.top}-${a.box.bottom}] / ${b.name} [${b.box.top}-${b.box.bottom}]`));
      })).toEqual([]);
      expect(await page.locator('.with-help:has(> h2, > h3)').evaluateAll(rows => rows.filter(row =>
        row.getBoundingClientRect().height > row.firstElementChild!.getBoundingClientRect().height + 1).length)).toBe(0);
      await page.screenshot({ path: `test-results/screens/help-page-${hash}-${colorScheme}.png`, fullPage: true });
      await button.click();
      const dialog = page.getByRole('dialog');
      await expect(dialog.getByRole('link')).toBeVisible();
      await expect(dialog.getByRole('button', { name: 'Fermer', exact: true })).toBeInViewport({ ratio: 1 });
      for (const target of [dialog.getByRole('button'), dialog.getByRole('link')]) {
        expect((await target.boundingBox())!.height).toBeGreaterThanOrEqual(44);
      }
      expect(await dialog.evaluate(element => element.scrollWidth - element.clientWidth)).toBe(0);
      await audit(page);
      await page.screenshot({ path: `test-results/screens/help-window-${hash}-${colorScheme}.png` });
      await dialog.getByRole('button', { name: 'Fermer', exact: true }).click();
    }
  });
}
