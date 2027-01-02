import { readFileSync } from 'node:fs';
import { expect, test, type Locator, type Page } from '@playwright/test';
import axe from 'axe-core';
import ts from 'typescript';
import { parse } from 'yaml';
import type { FakeWebSocketServer } from '../test/fake/websocket';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';
import fr from '../src/locales/fr.json' with { type: 'json' };

declare global {
  interface Window { chargeTestSocket: FakeWebSocketServer }
}

const contract = readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8');
const { states, info } = extractFixtures(contract);
const { schemas } = parse(contract).components;
// Every warning of the contract, so a new one is covered here without an edit.
const contractWarnings: string[] = schemas.StateWarning.enum;
const warnings = [...new Set(Object.keys(states).filter(name => name.startsWith('warning_')).flatMap(name => states[name].warnings))];
// Every load shedding pause: its banner is a sentence that wraps, and its length depends on the reason (fallback `stop`) or not (`min`).
const { sheddingFallback } = states;
for (const reason of schemas.Shedding.properties.reason.enum.filter(Boolean)) {
  states[`shedding_stop_${reason}`] = { ...sheddingFallback, shedding: { ...sheddingFallback.shedding, fallback: 'stop', reason } };
}
states.shedding_min = { ...sheddingFallback, shedding: { ...sheddingFallback.shedding, fallback: 'min' } };
states.stopping = { ...states.charging, mode: 'off' };
// Every solar banner, with three modes: the contract has the waiting, holding and dead meter states.
const { solarHolding, solarWaiting } = states;
const sun = (base: typeof solarHolding, over: object) => ({ ...base, solar: { ...base.solar, ...over } });
states.solar_following = sun(solarHolding, { state: 'following', hold_left_ms: null });
states.solar_option_off = sun(solarWaiting, { state: 'no_data', reason: 'option_off' });
for (const reason of schemas.Solar.properties.reason.enum.filter((reason: string | null) => reason && reason !== 'option_off')) {
  states[`solar_hold_${reason}`] = sun(solarHolding, { state: 'no_data', reason });
  states[`solar_paused_${reason}`] = sun(solarWaiting, { state: 'no_data', reason, hold_left_ms: null });
}
states.solar_user_pause = { ...solarWaiting, status: { ...solarWaiting.status, paused_by: 'user_pause' } };
states.solar_dwell = { ...sun(solarWaiting, { state: 'following' }), resume_in_ms: 30000 };
// The gauge with a battery and another limit, and a value above its target; the 100 % limit is in the contract.
const { vehicle_limit_soc: batteryLimit } = states;
states.gauge_battery_and_energy = { ...batteryLimit, session_limit: { target_wh: 10000, used_wh: 4200, reached: false } };
states.gauge_range_above = { ...batteryLimit, vehicle: { range_km: 312, range_age_s: 30 }, session_limit: { target_range_km: 300, reached: false } };
// A hot charger adds its sentence to those of load shedding and the sun, while the charge goes on.
const hot = (base: any) => ({ ...base, limits: { ...base.limits, temperature_ma: 6000 }, warnings: ['temperature_limited'] });
const shed = { ...states.temperature_hot.limits, permitted_ma: 10000, binding: 'load_shedding',
  caps: { ...states.temperature_hot.limits.caps, load_shedding: 10000 } };
for (const reason of schemas.Shedding.properties.reason.enum) {
  states[`hot_shedding_${reason ?? 'house'}`] = hot({ ...states.temperature_hot, limits: shed,
    shedding: { ...sheddingFallback.shedding, state: reason ? 'fallback' : 'active', fallback: reason && 'min', reason } });
}
for (const name of Object.keys(states).filter(name => name === 'solar_following' || name.startsWith('solar_hold'))) {
  states[`hot_${name}`] = hot(states[name]);
}
// The setup scenarios cover snapshots that route away from Charge.
// The solar ones first: the lost and refused stream checks keep the last situation they had before them.
const situations = Object.keys(states).filter(name => !name.startsWith('warning_') && states[name].installer.commissioned)
  .sort((a, b) => Number(b.startsWith('solar')) - Number(a.startsWith('solar')));
const screens = [[360, 640], [390, 844], [430, 932], [390, 740], [430, 830], [1280, 720], [1366, 768], [1920, 1080]] as const;
const languages = ['fr', 'en'] as const;
const themes = ['light', 'dark'] as const;

// Run the same scriptable socket as the component tests, including browser-style upgrade failures.
const socketSource = ts.transpileModule(
  readFileSync(new URL('../test/fake/websocket.ts', import.meta.url), 'utf8'),
  { compilerOptions: { target: ts.ScriptTarget.ESNext, module: ts.ModuleKind.ESNext } },
).outputText.replace(/^export /gm, '');

async function fakeCharger(page: Page, initial = 'charging', allWarnings = false, about = info) {
  let seq = 0;
  let latest = snapshot(initial, allWarnings);

  function snapshot(name: string, withWarnings: boolean) {
    return { ...states[name], seq: ++seq, warnings: withWarnings ? warnings : [] };
  }

  await page.addInitScript({ content: `(() => {
    ${socketSource}
    window.chargeTestSocket = new FakeWebSocketServer();
    window.WebSocket = window.chargeTestSocket.WebSocket;
  })();` });
  await page.route('/api/v1/state', route => route.fulfill({ json: latest }));
  await page.goto('/');
  async function connect() {
    await page.waitForFunction(() => window.chargeTestSocket.sockets.length > 0);
    // Nova sends `info` right after the first state: a settings page waits for it.
    await page.evaluate(([state, info]) => {
      window.chargeTestSocket.mode = 'manual';
      window.chargeTestSocket.last.accept();
      window.chargeTestSocket.last.sendState(state);
      window.chargeTestSocket.last.sendInfo(info);
    }, [latest, about]);
  }
  await connect();

  return {
    async reconnect() {
      await page.reload();
      await connect();
    },
    async send(name: string, withWarnings = false) {
      latest = snapshot(name, withWarnings);
      await page.evaluate(state => window.chargeTestSocket.last.sendState(state), latest);
    },
    async loseStream() {
      await page.evaluate(() => window.chargeTestSocket.last.drop());
      await expect(page.locator('.browser-strip strong')).toHaveText(/No connection|Connexion à la borne perdue/);
    },
    async refusedAtBoot() {
      await page.reload();
      await page.waitForFunction(() => window.chargeTestSocket.sockets.length > 0);
      await page.evaluate(() => {
        window.chargeTestSocket.mode = 'refuse';
        window.chargeTestSocket.last.refuse();
      });
      await expect(page.locator('.browser-strip strong')).toHaveText(/refus/i);
    },
  };
}

async function audit(page: Page) {
  const violations = await page.evaluate(async () => {
    const { violations } = await (window as unknown as { axe: typeof axe }).axe.run();
    return violations.map(violation => ({ id: violation.id, nodes: violation.nodes.map(node => node.target) }));
  });
  expect(violations).toEqual([]);
}

async function expectViewportFit(page: Page, label: string) {
  const issues = await page.evaluate(() => {
    const problems: string[] = [];
    const { scrollWidth, scrollHeight, clientWidth, clientHeight } = document.documentElement;
    if (scrollWidth > clientWidth || scrollHeight > clientHeight) {
      problems.push(`document ${scrollWidth}×${scrollHeight} exceeds viewport ${clientWidth}×${clientHeight}`);
    }
    const nav = document.querySelector('nav')!.getBoundingClientRect();
    const mobile = innerWidth < 900;
    if (mobile ? nav.bottom !== innerHeight : nav.left !== 0 || nav.height !== innerHeight) {
      problems.push('navigation is not anchored to the viewport');
    }
    const targets = 'nav a, main button, main input, main select, main summary, main h1, .hero, .facts, .facts dd, .banner, .banner strong, .browser-strip, .limit-column';
    for (const element of document.querySelectorAll<HTMLElement>(targets)) {
      const rect = element.getBoundingClientRect();
      if (!rect.width || !rect.height) continue;
      if (rect.left < -1 || rect.top < -1 || rect.right > clientWidth + 1 || rect.bottom > clientHeight + 1) {
        problems.push(`outside viewport: ${element.className || element.textContent?.trim()}`);
      }
      if (element.closest('main') && (mobile ? rect.bottom > nav.top + 1 : rect.left < nav.right - 1)) {
        problems.push('overlap with navigation: ' + element.className);
      }
      if (element.matches('a, button, input, select, summary') && (rect.width < 44 || rect.height < 44)) {
        problems.push(`small target: ${element.tagName} ${element.textContent?.trim()}`);
      }
      // A glyph can extend beyond the line box without being clipped.
      const { overflowY } = getComputedStyle(element);
      if (element.scrollWidth > element.clientWidth + 1
        || overflowY !== 'visible' && element.scrollHeight > element.clientHeight + 1) {
        problems.push(`clipped: ${element.tagName} ${element.textContent?.trim()}`);
      }
    }
    const card = document.querySelector('.status-card')!.getBoundingClientRect();
    const drawn = [...document.querySelectorAll('.fill, .scene, .scene svg')];
    if (!drawn.length) problems.push('no icon in the status block');
    for (const element of drawn) {
      const { left, top, right, bottom } = element.getBoundingClientRect();
      if (left < card.left - .5 || top < card.top - .5 || right > card.right + .5 || bottom > card.bottom + .5) {
        problems.push(`outside the status block: ${element.getAttribute('class') ?? element.tagName}`);
      }
    }
    return problems;
  });
  expect(issues, label).toEqual([]);
}

for (const [width, height] of screens) for (const locale of languages) for (const colorScheme of themes) {
  test.describe(`${width}×${height} ${locale} ${colorScheme}`, () => {
    test.use({ viewport: { width, height }, locale, colorScheme });
    test('Charge fits every status and health layer with and without all warnings', async ({ page }) => {
      test.setTimeout(60_000);
      const charger = await fakeCharger(page);
      await expect(page.locator('.live-charge')).toBeVisible();
      await expect(page.locator('html')).toHaveAttribute('lang', locale);
      await expect(page.locator('html')).toHaveAttribute('data-theme', colorScheme);
      expect(warnings).toEqual(contractWarnings);
      const heights = new Map<string, number>();
      async function expectSameHeight(situation: string, allWarnings: boolean) {
        const height = await page.locator('main').evaluate(main => main.getBoundingClientRect().height);
        if (allWarnings) expect(height, situation).toBe(heights.get(situation));
        else heights.set(situation, height);
      }
      for (const allWarnings of [false, true]) {
        for (const situation of situations) {
          await charger.send(situation, allWarnings);
          await expectViewportFit(page, `${situation}, all warnings: ${allWarnings}`);
          await expectSameHeight(situation, allWarnings);
        }
        if (allWarnings && width === 360 && locale === 'fr' && colorScheme === 'light') {
          const disclosure = page.getByText(`${contractWarnings.length} alertes`, { exact: false });
          await disclosure.press('Enter');
          const badges = page.locator('.badge');
          await expect(badges).toHaveText(contractWarnings.map(code => `▲ ${(fr as Record<string, string>)['warning.' + code]}`));
          await expectSameHeight(situations.at(-1)!, true);
          const ap = page.getByRole('button', { name: /mot de passe du point d’accès par défaut/i });
          await ap.press('Enter');
          const detail = page.getByRole('dialog', { name: /mot de passe du point d’accès par défaut/i });
          await expect(detail.getByRole('link', { name: /modifier le mot de passe/i })).toHaveAttribute('href', '#network');
          await page.keyboard.press('Escape');
          await expect(ap).toBeFocused();
          await ap.press('Escape');
          await expect(disclosure).toBeFocused();
        }
        await charger.loseStream();
        await expectViewportFit(page, `browser stream lost, all warnings: ${allWarnings}`);
        await expectSameHeight('browser stream lost', allWarnings);
        await charger.refusedAtBoot();
        await expectViewportFit(page, `browser stream refused, all warnings: ${allWarnings}`);
        await expectSameHeight('browser stream refused', allWarnings);
        if (!allWarnings) await charger.reconnect();
      }
    });
  });
}

// The words differ in length from one language to the other: every situation, with every warning, in each.
for (const code of ['en', 'fr', 'es', 'de', 'cs', 'nl', 'it', 'pt', 'zh', 'ja', 'ko', 'hu']) {
  test(`Longest texts: Charge fits 360×640 with every warning, ${code}`, async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 360, height: 640 });
    await page.addInitScript(lang => localStorage.setItem('nova.lang', lang), code);
    if (code !== 'en') {
      const pack = readFileSync(new URL(`../src/locales/${code}.json`, import.meta.url), 'utf8');
      await page.route(`/api/v1/languages/${code}`, route => route.fulfill({ body: pack, contentType: 'application/json' }));
    }
    // Kept by the charger, so no offer of it is above the page.
    const charger = await fakeCharger(page, 'charging', true, { ...info, languages: [{ code, version: info.build }] });
    await expect(page.locator('html')).toHaveAttribute('lang', code === 'pt' ? 'pt-PT' : code);
    for (const situation of situations) {
      await charger.send(situation, true);
      await expectViewportFit(page, `${code}, ${situation}`);
    }
  });
}

test('scenario_smallest_phone_french_all_warnings', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  const charger = await fakeCharger(page, 'fault', true);
  await expect(page.getByRole('heading', { name: 'Défaut de la borne' })).toBeVisible();
  await expect(page.getByText('Contrôle de diode échoué (code 5)')).toBeVisible();
  await expect(page.locator('.banner-count')).toContainText(`+${contractWarnings.length + 1} `); // and the closed gate
  await expectViewportFit(page, 'fault and all French warnings');
  await charger.send('cableLimited', true);
  await expect(page.locator('.banner-count')).toContainText(`+${contractWarnings.length} `);
  await expect(page.locator('.banner')).toContainText('Le câble limite la charge');
  await expectViewportFit(page, 'cable and all French warnings');
});

test('scenario_no_scrolling, a limit in progress or reached, French, every warning, three modes', async ({ page }) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  const charger = await fakeCharger(page);
  const limited = ['energy', 'time', 'waiting', 'reached_energy', 'reached_time'].map(name => `session_limit_${name}`);
  // A limit on a value of the car takes the tile of the measured current; "waiting" adds its line to the banner.
  for (const name of [...limited, ...['soc', 'waiting', 'no_value', 'reached'].map(name => `vehicle_limit_${name}`)]) {
    const base = states[name];
    for (const mode of ['normal', 'solar', 'off']) {
      const status = base.status.kind === 'disconnected' ? base.status : { ...base.status, kind: 'paused', paused_by: 'mode_off' };
      states.limited = {
        ...base, mode, solar: states.solarHolding.solar,
        // A solar sentence beside the figures of a limit, the longest page.
        ...mode === 'solar' && { limits: { ...base.limits, binding: 'solar' } },
        ...mode === 'off' && { status, closed_gates: ['mode_off', ...base.closed_gates] },
      };
      await charger.send('limited', true);
      await expect(page.locator('.modes button')).toHaveCount(3);
      await expect(page.locator('.facts small')).toBeVisible();
      if (name === 'vehicle_limit_waiting' && mode === 'normal') {
        await expect(page.locator('.banner')).toContainText('Attend une nouvelle valeur de la voiture.');
      }
      await page.screenshot({ path: `test-results/screens/${name}-${mode}-fr-360.png` });
      await expectViewportFit(page, `${name}, ${mode}`);
    }
  }
});

test('scenario_smallest_phone, the limit of this charge in French', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  await fakeCharger(page, 'session_limit_energy', true);
  await page.getByRole('button', { name: 'Limite de charge' }).click();
  const dialog = page.getByRole('dialog', { name: 'Limite de charge' });
  await dialog.getByRole('button', { name: 'Cette charge' }).click();
  await expect(dialog.getByRole('button', { name: 'Enlever la limite' })).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
  expect(await dialog.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0);
  for (const target of await dialog.locator('button').all()) {
    const box = (await target.boundingBox())!;
    expect(Math.min(box.width, box.height), await target.textContent() ?? '').toBeGreaterThanOrEqual(44);
  }
  await page.screenshot({ path: 'test-results/screens/limit-this-charge-fr-360.png' });
});

test('scenario_smallest_phone, a limit of the car in French', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  await fakeCharger(page, 'vehicle_limit_soc', true);
  await page.getByRole('button', { name: 'Limite de charge' }).click();
  const dialog = page.getByRole('dialog', { name: 'Limite de charge' });
  await dialog.getByRole('button', { name: 'Cette charge' }).click();
  for (const kind of ['Autonomie', 'Batterie']) {
    await dialog.getByRole('button', { name: kind, exact: true }).click();
    expect(await dialog.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0);
    for (const target of await dialog.locator('button').all()) {
      const box = (await target.boundingBox())!;
      expect(Math.min(box.width, box.height), await target.textContent() ?? '').toBeGreaterThanOrEqual(44);
      expect(await target.evaluate(element => element.scrollWidth - element.clientWidth), kind).toBeLessThanOrEqual(1);
    }
  }
  await expect(dialog.getByText('La voiture s’arrête à 90 %.')).toBeVisible();
  await expect(dialog.getByText('Voiture : 90 %')).toBeVisible();
  await page.screenshot({ path: 'test-results/screens/limit-car-fr-360.png' });
  await page.emulateMedia({ colorScheme: 'dark' });
  await page.screenshot({ path: 'test-results/screens/limit-car-fr-360-dark.png' });
});

for (const colorScheme of themes) {
  test(`scenario_temporary_limit, French at 360×640 with one in force, ${colorScheme}`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await page.emulateMedia({ colorScheme });
    await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
    await fakeCharger(page, 'temporary_limit', true);
    await page.getByRole('button', { name: 'Limite de charge' }).click();
    const dialog = page.getByRole('dialog', { name: 'Limite de charge' });
    await dialog.getByRole('button', { name: 'Temporaire', exact: true }).click();
    await expect(dialog.getByRole('slider')).toHaveCount(2);
    await expect(dialog.getByRole('button', { name: 'Enlever la limite' })).toBeVisible();
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
    expect(await dialog.evaluate(element => element.scrollWidth - element.clientWidth)).toBeLessThanOrEqual(0);
    for (const target of await dialog.locator('button, input').all()) {
      const box = (await target.boundingBox())!;
      expect(Math.min(box.width, box.height), await target.evaluate(element => element.outerHTML)).toBeGreaterThanOrEqual(44);
    }
  });
}

test('the arrow keys move a slider of a limit from a value between two positions', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  states.between = { ...states.charging, session_limit: { target_wh: 3000, used_wh: 0, reached: false } };
  await fakeCharger(page, 'between');
  await page.getByRole('button', { name: 'Charging limit' }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByRole('button', { name: 'This charge' }).click();
  const slider = dialog.getByRole('slider', { name: 'Energy' });
  const shown = dialog.locator('.stepper strong');
  await expect(shown).toHaveText('3 kWh');
  for (const [key, value] of [['ArrowLeft', '1 kWh'], ['ArrowRight', '5 kWh'], ['ArrowUp', '10 kWh'], ['ArrowDown', '5 kWh']] as const) {
    await slider.press(key);
    await expect(shown).toHaveText(value);
  }
});

// Every banner and Boost with the four modes, and the sun allowed outside the slots.
const fourModes = (name: string) => ({
  ...states[name], solar: { ...states[name].solar, enabled: true }, schedule: { ...states[name].schedule, enabled: true },
});

test('scenario_smallest_phone, four modes and Boost in French with every warning', async ({ page }) => {
  test.setTimeout(60_000);
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  const names = Object.keys(states).filter(name => /^(schedule|boost)/.test(name));
  for (const name of names) states[`four_${name}`] = fourModes(name);
  // The goal of the banner is in the stored schedule.
  await page.route('**/api/v1/schedule', route => route.fulfill({ json: { ...storedSchedule, goal_wh: 200000 } }));
  const charger = await fakeCharger(page, `four_${names[0]}`, true);
  for (const allWarnings of [false, true]) {
    for (const name of names) {
      await charger.send(`four_${name}`, allWarnings);
      await expect(page.locator('.modes button')).toHaveCount(4);
      await expectViewportFit(page, `${name}, all warnings: ${allWarnings}`);
      // A mode keeps its word on one line.
      for (const mode of await page.locator('.modes button').all()) {
        expect(await mode.evaluate(element => element.scrollWidth - element.clientWidth), name).toBeLessThanOrEqual(0);
        expect((await mode.boundingBox())!.height).toBe(44);
      }
    }
  }
});

const storedSchedule = {
  enabled: true, slots: Array(6).fill({ days: 127, start_minute: 1320, end_minute: 360 }), sun_outside: true, goal_wh: 15000, random_start_min: 30,
  time_zone: { name: 'Europe/Paris', offset_min: 60, summer: null },
};

for (const colorScheme of themes) {
  test(`scenario_smallest_phone, six slots and the Boost choice in French, ${colorScheme}`, async ({ page }) => {
    await page.setViewportSize({ width: 360, height: 640 });
    await page.emulateMedia({ colorScheme });
    await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
    await page.route('**/api/v1/schedule', route => route.fulfill({ json: storedSchedule }));
    states.boostable = { ...fourModes('scheduleWaiting') };
    await fakeCharger(page, 'boostable', true);
    async function targets(root: Locator) {
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
      for (const target of await root.locator('button, input, select').all()) {
        const box = await target.evaluate(element => {
          const { width, height } = (element.closest('label') ?? element).getBoundingClientRect();
          return { width, height, html: element.outerHTML };
        });
        expect(Math.min(box.width, box.height), box.html).toBeGreaterThanOrEqual(44);
      }
    }
    await page.getByRole('button', { name: 'Boost', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Boost' });
    await expect(dialog.getByRole('slider')).toBeVisible();
    await targets(dialog);
    await page.goto('/#schedule');
    await expect(page.getByRole('group', { name: 'Jours' })).toHaveCount(6);
    await targets(page.locator('main'));
  });
}

for (const [width, height] of [[360, 640], [1280, 800]] as const) {
  test.describe(`a click outside a window, ${width}×${height}`, () => {
    test.use({ viewport: { width, height } });

    async function openBoost(page: Page, name = 'Boost') {
      await page.route('**/api/v1/schedule', route => route.fulfill({ json: storedSchedule }));
      states.boostable = { ...fourModes('scheduleWaiting') };
      await fakeCharger(page, 'boostable');
      const sent: string[] = [];
      page.on('request', request => { if (request.method() !== 'GET') sent.push(request.url()); });
      const opener = page.getByRole('button', { name, exact: true });
      await opener.click();
      const dialog = page.getByRole('dialog', { name });
      await expect(dialog.getByRole('slider')).toBeVisible();
      return { dialog, opener, sent };
    }

    for (const locale of languages) {
      test(`scenario_click_beside_the_boost_window, ${locale}`, async ({ page }) => {
        await page.addInitScript(lang => localStorage.setItem('nova.lang', lang), locale);
        const { dialog, opener, sent } = await openBoost(page);
        await page.mouse.click(10, 10);
        await expect(dialog).toBeHidden();
        await expect(opener).toBeFocused();
        expect(sent).toEqual([]);
      });
    }

    test('scenario_slider_released_outside', async ({ page }) => {
      const { dialog } = await openBoost(page);
      const slider = dialog.getByRole('slider');
      const before = await slider.inputValue();
      const box = (await slider.boundingBox())!;
      await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await page.mouse.down();
      await page.mouse.move(10, 10, { steps: 5 });
      await page.mouse.up();
      await expect(dialog).toBeVisible();
      expect(await slider.inputValue()).not.toBe(before);
      await expect(slider).toHaveValue((await slider.getAttribute('min')) ?? '0');
    });

    test('scenario_click_inside_the_window', async ({ page }) => {
      const { dialog } = await openBoost(page);
      const box = (await dialog.boundingBox())!;
      // The padding of the body, then the border, which is the dialog itself.
      for (const inset of [8, 0.5]) {
        await page.mouse.click(box.x + inset, box.y + box.height / 2);
        await expect(dialog).toBeVisible();
      }
      // A press that starts on the text of the window and ends outside: a click on the dialog in every browser.
      const line = (await dialog.locator('.with-help p').boundingBox())!;
      await page.mouse.move(line.x + 5, line.y + line.height / 2);
      await page.mouse.down();
      await page.mouse.move(10, 10, { steps: 5 });
      await page.mouse.up();
      await expect(dialog).toBeVisible();
    });
  });
}

// Every number of modes, with no, one and two buttons beside or under them.
for (const [width, height] of [[320, 640], [360, 640], [390, 844]] as const) for (const locale of languages) {
  test(`no mode name is cut, ${width}×${height} ${locale}`, async ({ page }) => {
    test.setTimeout(90_000);
    await page.setViewportSize({ width, height });
    await page.addInitScript(lang => localStorage.setItem('nova.lang', lang), locale);
    const bases = {
      off: states.modeOff,
      stopping: { ...states.charging, mode: 'off' },
      pause: states.charging,
      none: { ...states.charging, vehicle_connected: false, requested: { kind: 'stop' }, status: { ...states.charging.status, kind: 'ready' } },
      waiting: states.scheduleWaiting,
      boost: states.boostTimed,
      sun: states.solarWaiting,
    };
    const names: string[] = [];
    for (const [base, state] of Object.entries(bases)) for (const solar of [false, true]) for (const schedule of [false, true]) {
      const name = `modes_${base}_solar_${solar}_schedule_${schedule}`;
      states[name] = { ...state, solar: { ...states.solarWaiting.solar, ...state.solar, enabled: solar }, schedule: { ...states.scheduleWaiting.schedule, ...state.schedule, enabled: schedule } };
      names.push(name);
    }
    const charger = await fakeCharger(page, names[0]);
    for (const name of names) {
      await charger.send(name);
      const cut = await page.evaluate(() => [...document.querySelectorAll<HTMLElement>('.controls button, .controls .stopping')].flatMap(element => {
        const range = document.createRange();
        const words = (element.firstChild!.textContent ?? '').trim();
        range.selectNodeContents(element.firstChild!);
        const lines = new Set([...range.getClientRects()].map(rect => Math.round(rect.top))).size;
        const mode = !!element.closest('.modes');
        return element.scrollWidth > element.clientWidth || mode && lines > 1 ? [`${words}: ${lines} lines`] : [];
      }));
      expect(cut, name).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth), name).toBe(width);
      // The 320 px screen scrolls: only the taller ones hold everything.
      if (width > 320) await expectViewportFit(page, name);
    }
  });
}

test.describe('the time zone, with the real clock of the browser', () => {
  test.use({ timezoneId: 'Europe/Paris' });

  test('scenario_first_use_in_france', async ({ page }) => {
    const empty = { enabled: false, slots: [], sun_outside: false, goal_wh: null, random_start_min: 0, time_zone: null };
    const sent: { time_zone: unknown }[] = [];
    await page.route('**/api/v1/schedule', route => {
      if (route.request().method() === 'PUT') sent.push(route.request().postDataJSON());
      return route.fulfill({ json: sent.at(-1) ?? empty });
    });
    await fakeCharger(page);
    await page.goto('/#schedule');
    await page.getByRole('checkbox', { name: 'Schedule charging' }).check();
    await expect(page.getByRole('combobox', { name: 'Time zone' })).toHaveValue('Europe/Paris');
    await expect(page.getByText(/save again after each change/)).toHaveCount(0);
    await page.getByRole('button', { name: 'Save' }).click();
    await expect(page.getByText('Saved and applied.')).toBeVisible();
    expect(sent.map(document => document.time_zone)).toEqual([{ name: 'Europe/Paris', offset_min: 60, summer: {
      offset_min: 120, start: { month: 3, week: 5, weekday: 7, minute: 120 }, end: { month: 10, week: 5, weekday: 7, minute: 180 },
    } }]);
  });
});

test('scenario_smallest_phone, the solar banners in French with three modes', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  const charger = await fakeCharger(page);
  for (const scheme of themes) {
    await page.emulateMedia({ colorScheme: scheme });
    for (const name of situations.filter(name => name.startsWith('solar'))) {
      await charger.send(name);
      await expect(page.locator('.modes button')).toHaveText(['Normal', 'Solaire', 'Arrêt']);
      await page.screenshot({ path: `test-results/screens/charge-${name}-fr-360-${scheme}.png` });
      await expectViewportFit(page, name);
    }
  }
  // The narrowest phones: each mode on one line.
  await page.setViewportSize({ width: 320, height: 640 });
  await charger.send('solarWaiting');
  for (const button of await page.locator('.modes button').all()) {
    expect(await button.evaluate(element => {
      const range = document.createRange();
      range.selectNodeContents(element);
      return range.getClientRects().length;
    })).toBe(1);
  }
  await page.screenshot({ path: 'test-results/screens/charge-waiting-fr-320.png' });
});

test('scenario_greyscale_reading', async ({ page }) => {
  const charger = await fakeCharger(page);
  await page.addStyleTag({ content: 'html { filter: grayscale(1); }' });
  for (const [name, level, symbol, words] of [
    ['paused_user_pause', 'Information', 'ⓘ', 'Your limit sets the maximum.'],
    ['charging', 'Ready', '✓', 'Your limit sets the maximum.'],
    ['cableLimited', 'Warning', '▲', 'The cable limits charging to 13 A.'],
    ['fault', 'Fault', '⨯', 'Your limit sets the maximum.'],
  ]) {
    await charger.send(name);
    await expect(page.locator('.banner').getByRole('img', { name: level })).toHaveText(symbol);
    await expect(page.locator('.banner')).toContainText(words);
  }
  await expect(page.getByRole('heading', { name: 'Charger fault' })).toBeVisible();
  await expect(page.locator('.status-symbol')).toHaveText('⨯');
});

// The colours as painted: the empty part is mixed by the browser, and the icon lies under the text.
for (const colorScheme of themes) {
  test(`scenario_power_over_the_edge_of_the_fill, every colour, ${colorScheme}`, async ({ page }) => {
    await page.emulateMedia({ colorScheme });
    const gauge = { vehicle_connected: true, vehicle: { soc_pct: 30, soc_age_s: 30 }, session_limit: { target_soc_pct: 80, reached: false } };
    const cases = {
      accent: 'charging', warning: 'cableLimited', info: 'paused_user_pause', fault: 'fault', idle: 'modeOff',
    };
    const charger = await fakeCharger(page);
    async function measure(label: string, partial: boolean) {
      const { ratios, grounds } = await page.evaluate(() => {
        const context = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!;
        const rgb = (color: string) => {
          context.fillStyle = '#010203';
          context.fillStyle = color;
          if (context.fillStyle === '#010203') throw new Error(`colour not read: ${color}`);
          context.fillRect(0, 0, 1, 1);
          return [...context.getImageData(0, 0, 1, 1).data].slice(0, 3);
        };
        const luminance = (color: number[]) => color.map(value => value / 255)
          .map(value => value <= .04045 ? value / 12.92 : ((value + .055) / 1.055) ** 2.4)
          .reduce((sum, value, index) => sum + value * [.2126, .7152, .0722][index], 0);
        const contrast = (a: number[], b: number[]) => {
          const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
          return (light + .05) / (dark + .05);
        };
        const card = document.querySelector('.status-card')!;
        const icon = rgb(getComputedStyle(card).color);
        const alpha = Number(getComputedStyle(card.querySelector('.scene')!).opacity);
        const grounds = [card, ...card.querySelectorAll('.fill:not(.mark)')].map(element => rgb(getComputedStyle(element).backgroundColor));
        const texts = [...card.querySelectorAll('h2, p, dt, dd')].map(element => rgb(getComputedStyle(element).color));
        return { grounds, ratios: grounds.flatMap(ground => {
          const under = ground.map((value, index) => value * (1 - alpha) + icon[index] * alpha);
          return texts.flatMap(text => [contrast(text, ground), contrast(text, under)]);
        }) };
      });
      expect(new Set(grounds.map(String)).size, label).toBe(partial ? 2 : 1);
      expect(Math.min(...ratios), label).toBeGreaterThanOrEqual(4.5);
    }
    for (const [tone, name] of Object.entries(cases)) {
      states.contrast = { ...states[name], ...gauge };
      await charger.send('contrast');
      await expect(page.locator('.status-card')).toContainClass(tone);
      await measure(tone, true);
    }
    // An old power keeps the colour of the block, and its age.
    const { power_w } = states.charging.measurements;
    states.contrast = { ...states.charging, ...gauge, measurements: { ...states.charging.measurements, power_w: { ...power_w, stale: true, age_ms: 20000 } } };
    await charger.send('contrast');
    await expect(page.locator('.power .age')).toBeVisible();
    await measure('old power', true);
    await charger.send('link_syncing');
    await measure('connecting', false);
    await charger.loseStream();
    await measure('browser lost', false);
  });
}

test('scenario_limit_at_one_hundred_percent and scenario_value_above_the_target', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  const charger = await fakeCharger(page, 'vehicle_limit_soc');
  const right = (selector: string) => page.locator(selector).evaluate(element => element.getBoundingClientRect().right);
  await expect(page.locator('.mark')).toBeVisible();
  expect(await right('.mark')).toBeCloseTo(await right('.status-card'), 0);
  await expectViewportFit(page, 'limit at 100 %');
  await charger.send('gauge_range_above');
  await expect(page.locator('.mark')).toHaveCount(0);
  expect(await right('.fill')).toBeCloseTo(await right('.status-card'), 0);
  await expectViewportFit(page, 'range above its target');
});

test('scenario_reduced_motion', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' });
  const charger = await fakeCharger(page, 'session_limit_energy');
  await expect(page.locator('.fill')).toBeVisible();
  await charger.send('session_limit_time');
  expect(await page.evaluate(() => document.getAnimations().length)).toBe(0);
});

for (const colorScheme of themes) {
  test.describe(`axe ${colorScheme}`, () => {
    test.use({ colorScheme });
    test('Charge, Details and the limit sheet follow axe rules', async ({ page }) => {
      await page.setViewportSize({ width: 390, height: 844 });
      const charger = await fakeCharger(page, 'cableLimited', true);
      await page.evaluate(axe.source);
      await audit(page);
      await page.getByRole('button', { name: 'Charging limit' }).click();
      await expect(page.getByRole('dialog')).toBeVisible();
      await audit(page);
      await page.keyboard.press('Escape');
      await charger.send('link_down');
      await page.getByRole('button', { name: 'Details' }).click();
      await expect(page.getByRole('dialog')).toBeVisible();
      await audit(page);
    });
  });
}

test('Details and the limit sheet trap focus, close on Escape and restore focus', async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await fakeCharger(page);
  for (const name of ['Details', 'Charging limit']) {
    const trigger = page.getByRole('button', { name });
    await trigger.focus();
    await page.keyboard.press('Enter');
    const dialog = page.getByRole('dialog', { name });
    const close = dialog.getByRole('button', { name: 'Close' });
    await expect(close).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(name === 'Details' ? close : dialog.getByRole('button', { name: 'Apply limit' })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(close).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    // The browser gives the focus back at once, the `close` event of the window again a moment later: after it, the
    // window is empty. Without this wait, that second time can take the focus from the next button.
    await expect(page.locator('dialog .body > *')).toHaveCount(0);
    await expect(trigger).toBeFocused();
  }
  await page.setViewportSize({ width: 1280, height: 720 });
  const details = page.getByRole('button', { name: 'Details' });
  await details.click();
  const close = page.getByRole('dialog', { name: 'Details' }).getByRole('button', { name: 'Close' });
  await expect(close).toBeFocused();
  await page.keyboard.press('Escape');
  await expect(details).toBeFocused();
});

test('keyboard navigation preserves one stream and opens the live status without a request', async ({ page }) => {
  const requests: string[] = [];
  page.on('request', request => requests.push(new URL(request.url()).pathname));
  await page.setViewportSize({ width: 390, height: 844 });
  await fakeCharger(page);
  const links = page.getByRole('navigation').getByRole('link');
  await expect(links).toHaveText(['Charging', 'History', 'Settings']);
  await links.first().focus();
  for (const index of [1, 2]) {
    await page.keyboard.press('Tab');
    await expect(links.nth(index)).toBeFocused();
  }
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeFocused();
  await page.keyboard.press('Tab');
  await expect(page.getByRole('link', { name: 'Charger status' })).toBeFocused();
  await page.keyboard.press('Enter');
  await expect(page.getByRole('heading', { name: 'Charger status' })).toBeFocused();
  await expect(links.last()).toHaveAttribute('aria-current', 'page');
  await expect(page.getByText('31.2 °C')).toBeVisible();
  await page.goBack();
  await expect(page.getByRole('heading', { name: 'Settings' })).toBeFocused();
  await page.getByRole('combobox', { name: 'Language' }).selectOption('fr');
  await page.getByLabel('Thème').selectOption('dark');
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await links.first().click();
  await expect(page.locator('.live-charge')).toBeVisible();
  expect(await page.evaluate(() => window.chargeTestSocket.sockets.length)).toBe(1);
  // French, that this charger does not say it keeps: asked for, then read.
  expect(requests.sort()).toEqual(['/', '/api/v1/languages/fr', '/api/v1/languages/fr', '/api/v1/state', '/app.js']);
});

test('navigation changes sides at 900 px and Status remains accessible with warnings', async ({ page }) => {
  await page.setViewportSize({ width: 899, height: 720 });
  await fakeCharger(page, 'link_down', true);
  const nav = page.getByRole('navigation');
  await expect(nav).toHaveCSS('flex-direction', 'row');
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.evaluate(axe.source);
  await audit(page);
  await page.setViewportSize({ width: 900, height: 720 });
  await expect(nav).toHaveCSS('flex-direction', 'column');
  await page.getByRole('link', { name: 'Charger status' }).click();
  await expect(page.getByText('Storage is read-only')).toBeVisible();
  await audit(page);
  await page.setViewportSize({ width: 360, height: 640 });
  await page.emulateMedia({ colorScheme: 'dark' });
  await expect(page.locator('html')).toHaveAttribute('data-theme', 'dark');
  await audit(page);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
});

test('installer credentials stay out of navigation, persistent storage and logs', async ({ page }) => {
  const token = '0123456789abcdef0123456789abcdef';
  const pin = ' a~!3 ';
  const next = ' ' + 'a~!'.repeat(10) + ' ';
  const logs: string[] = [];
  page.on('console', message => logs.push(message.text()));
  page.on('request', request => logs.push(request.url()));
  await page.setViewportSize({ width: 360, height: 640 });
  await fakeCharger(page);
  await page.route('/api/v1/auth/login', route => route.fulfill({ json: { token, idle_timeout_s: 600, expires_in_s: 3600 } }));
  await page.route('/api/v1/auth/pin', route => route.fulfill({ json: {} }));
  await page.getByRole('link', { name: 'Settings' }).click();
  await page.route('/api/v1/installer/host-names', route => route.fulfill({ json: { extra_host_names: [] } }));
  await page.getByRole('link', { name: 'Access' }).click();
  await expect(page.getByText(new URL(page.url()).host, { exact: true })).toBeVisible();
  await page.evaluate(axe.source);
  await audit(page);
  const input = page.getByLabel('Installer password', { exact: true });
  await expect(input).toHaveAttribute('autocomplete', 'current-password');
  await input.fill('x'.repeat(33));
  await input.press('Enter');
  await expect(page.getByRole('status')).toContainText('6 to 32 printable ASCII');
  await expect(input).toHaveValue('x'.repeat(33));
  await input.fill(pin);
  await page.getByRole('button', { name: 'Show Installer password' }).click();
  await expect(input).toHaveAttribute('type', 'text');
  await expect(input).toHaveValue(pin);
  await page.getByRole('button', { name: 'Hide Installer password' }).click();
  await expect(input).toHaveAttribute('type', 'password');
  const login = page.waitForRequest('**/api/v1/auth/login');
  await input.press('Enter');
  expect((await login).postDataJSON()).toEqual({ pin });
  await expect(page.getByRole('button', { name: 'Lock', exact: true })).toBeVisible();
  await page.emulateMedia({ colorScheme: 'dark' });
  await audit(page);
  const current = page.getByLabel('Current password', { exact: true });
  await expect(current).toHaveAttribute('autocomplete', 'current-password');
  await current.fill(pin);
  for (const label of ['New password', 'Confirm new password']) {
    const field = page.getByLabel(label, { exact: true });
    await expect(field).toHaveAttribute('autocomplete', 'new-password');
    await field.fill(next);
    await page.getByRole('button', { name: 'Show ' + label, exact: true }).click();
    await expect(field).toHaveAttribute('type', 'text');
    await expect(field).toHaveValue(next);
  }
  const sent = page.waitForRequest('**/api/v1/auth/pin');
  await page.getByRole('button', { name: 'Change password' }).click();
  const request = await sent;
  expect(request.headers().authorization).toBe('Bearer ' + token);
  expect(request.postDataJSON()).toEqual({ current_pin: pin, new_pin: next });
  await expect(page.getByText(/Password changed/)).toBeVisible();
  await expect(input).toHaveValue('');
  await expect(input).toHaveAttribute('type', 'password');
  const surface = await page.evaluate(() => JSON.stringify([localStorage, sessionStorage, document.cookie, location.href, document.body.innerHTML]));
  for (const secret of [token, pin, next]) expect([surface, ...logs].join(' ')).not.toContain(secret);
});

test('the list of alerts closes on a click outside, and stays behind the window of an alert', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  const charger = await fakeCharger(page, 'temperature_hot');
  await charger.send('temperature_hot', true);
  const list = page.locator('details', { hasText: `${contractWarnings.length} warnings` });
  const badge = list.getByRole('button').first();
  await list.locator('summary').click();
  await badge.click();
  await expect(page.getByRole('dialog')).toBeVisible();
  await page.mouse.click(180, 5);
  await expect(page.getByRole('dialog')).toBeHidden();
  await expect(badge).toBeVisible();
  await page.locator('main h1').click();
  await expect(badge).toBeHidden();
  await list.locator('summary').click();
  await expect(badge).toBeVisible();
  await list.locator('summary').click();
  await expect(badge).toBeHidden();
});

test('scenario_smallest_phone, a hot charger in French with every warning, then the charger health', async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 640 });
  await page.addInitScript(() => localStorage.setItem('nova.lang', 'fr'));
  const charger = await fakeCharger(page, 'temperature_hot');
  for (const scheme of themes) {
    await page.emulateMedia({ colorScheme: scheme });
    await charger.send('temperature_hot', true);
    await expect(page.locator('.banner')).toContainText('Borne chaude : courant abaissé à 12 A.');
    await expect(page.locator('.banner-count')).toContainText(`+${contractWarnings.length - 1} `);
    await expectViewportFit(page, `hot, every warning, ${scheme}`);
  }
  await page.emulateMedia({ colorScheme: 'light' });
  await charger.send('temperature_hot');
  await page.screenshot({ path: 'test-results/screens/health-hot-fr-360.png' });
  await charger.send('hot_shedding_house');
  await expect(page.locator('.banner strong')).toHaveText('Borne chaude : courant abaissé à 6 A. Courant réduit à 10 A pour protéger la maison.');
  await page.screenshot({ path: 'test-results/screens/health-hot-shedding-fr-360.png' });
  const info = structuredClone(extractFixtures(contract).info) as any;
  info.controller.health.fault_counts = { gfci: 0, ground: 14, stuck_relay: 0 };
  Object.assign(info.controller.health.safety_checks, { ground: false, gfi_self_test: false, boot_lock: null });
  await page.goto('/#status');
  await page.evaluate(([state, info]) => {
    window.chargeTestSocket.last.sendState(state);
    window.chargeTestSocket.last.sendInfo(info);
  }, [{ ...states.charging, seq: 1000, warnings: ['safety_check_disabled'] }, info]);
  const panel = page.locator('section', { has: page.getByRole('heading', { name: 'Santé de la borne' }) });
  await expect(panel.locator('.alert')).toHaveText('Contrôle de terreDésactivé');
  await panel.scrollIntoViewIfNeeded();
  await page.screenshot({ path: 'test-results/screens/health-status-fr-360.png', fullPage: true });
  await panel.screenshot({ path: 'test-results/screens/health-panel-fr-360.png' });
  for (const scheme of themes) {
    await page.emulateMedia({ colorScheme: scheme });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(360);
    await page.evaluate(source => new Function(source)(), axe.source);
    await audit(page);
  }
});
