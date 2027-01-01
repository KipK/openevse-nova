import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';
import en from '../src/locales/en.json' with { type: 'json' };
import fr from '../src/locales/fr.json' with { type: 'json' };

// Takes the pictures of README.md and of the guides (docs/images). Not a check: it runs only on request, after a change of the UI:
//   npm run build && PICTURES=1 npx playwright test pictures --project=chromium
test.skip(!process.env.PICTURES, 'writes docs/images: set PICTURES=1');

const { states, info } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const { charging } = states;
const images = new URL('../../docs/images/', import.meta.url).pathname;
const texts = { en, fr };
type Lang = keyof typeof texts;

const car = { soc_pct: 62, range_km: 248, charge_time_left_s: 9000, charge_limit_pct: 80, soc_age_s: 30, range_age_s: 30 };
const normal = { ...charging, vehicle: car, session_limit: { target_soc_pct: 80, reached: false } };
const measured = (current_ma: number, power_w: number) => ({
  ...charging.measurements,
  current_ma: { ...charging.measurements.current_ma, value: current_ma },
  power_w: { ...charging.measurements.power_w, value: power_w },
});
const allowed = (permitted_ma: number, binding: string) => ({
  ...charging.limits, permitted_ma, binding, caps: { ...charging.limits.caps, [binding]: permitted_ma },
});
// A sunny afternoon: 11 A for the car, and almost nothing to the grid.
const solar = {
  ...normal, mode: 'solar', limits: allowed(11000, 'solar'), measurements: measured(10700, 2470),
  schedule: { ...charging.schedule, enabled: true },
  solar: { ...states.solarHolding.solar, state: 'following', hold_left_ms: null, grid_power_w: -120 },
};
// Dinner is cooking: the car gets what the subscription leaves.
const gridPower = { status: 'live', value_milli: 8740000, age_ms: 3000 };
const shedding = {
  ...normal, limits: allowed(9000, 'load_shedding'), measurements: measured(8800, 2030),
  shedding: { state: 'active', fallback: null, reason: null, power_limit_w: 9000, inputs: { grid_power: gridPower } },
};
const setup = { ...states.claimed_uncommissioned, vehicle_connected: false };

const schedule = {
  enabled: true, slots: [{ days: 127, start_minute: 1320, end_minute: 360 }], sun_outside: true, goal_wh: 20000, random_start_min: 15,
  time_zone: { name: 'Europe/Paris', offset_min: 60, summer: null },
};
const at = (day: number, hour: number, minute: number) => Date.UTC(2026, 11, day, hour, minute) / 1000;
const history = {
  started_at_s: [at(29, 17, 42), at(27, 11, 5), at(26, 18, 20), at(23, 17, 55), at(21, 10, 30), at(19, 18, 10), at(16, 17, 48)],
  charge_time_s: [9912, 14520, 6010, 12105, 17340, 4380, 10925],
  energy_wh: [10120, 9870, 6140, 12380, 11450, 4460, 11160],
};
const answers: Record<string, unknown> = {
  'auth/login': { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  'installer/controller': { hardware_max_current_ma: { value: 32000, changeable: false } },
  'installer/shedding': { enabled: true, power_limit_w: 9000, current_limit_ma: null, refresh_delay_s: 90, fallback: 'stop', rise_filter_s: 60 },
  schedule, history, info,
};

async function open(page: Page, state: typeof charging, hash = '') {
  const limits = { max_current_ma: state === setup ? null : 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };
  await page.route('**/api/v1/**', route => {
    const path = new URL(route.request().url()).pathname.slice('/api/v1/'.length);
    // The preview server has the pack of French.
    if (path === 'languages/fr') return route.continue();
    const json = { ...answers, state, 'installer/limits': limits }[path];
    return json ? route.fulfill({ json }) : route.abort();
  });
  await page.routeWebSocket('**/api/v1/events', ws => {
    ws.send(JSON.stringify({ type: 'state', state }));
    ws.send(JSON.stringify({ type: 'info', info }));
  });
  await page.goto('/' + hash);
}

async function unlock(page: Page, lang: Lang) {
  await page.locator('input[type=password]').fill('novatest42');
  await page.locator('input[type=password]').press('Enter');
  await expect(page.locator('input[type=password]')).toHaveCount(0);
}

async function save(page: Page, name: string) {
  await page.evaluate(() => document.fonts.ready);
  await page.mouse.move(0, 0);
  await page.screenshot({ path: `${images}${name}.png`, animations: 'disabled' });
}

test.use({ viewport: { width: 390, height: 780 }, deviceScaleFactor: 1.5, timezoneId: 'Europe/Paris' });

for (const [name, state, colorScheme] of [['charge-light', normal, 'light'], ['charge-dark', solar, 'dark']] as const) {
  test.describe(name, () => {
    test.use({ locale: 'en-GB', colorScheme });
    test('README', async ({ page }) => {
      await open(page, state);
      await expect(page.locator('.plug')).toBeVisible();
      await save(page, name);
    });
  });
}

for (const [name, state, colorScheme] of [['desktop-light', normal, 'light'], ['desktop-dark', solar, 'dark']] as const) {
  test.describe(name, () => {
    test.use({ locale: 'en-GB', colorScheme, viewport: { width: 1180, height: 670 }, deviceScaleFactor: 1.25 });
    test('README', async ({ page }) => {
      await open(page, state);
      await expect(page.locator('.plug')).toBeVisible();
      await save(page, name);
    });
  });
}

for (const lang of ['en', 'fr'] as const) {
  test.describe(lang, () => {
    test.use({ locale: lang === 'en' ? 'en-GB' : 'fr-FR', colorScheme: 'light' });

    for (const [name, state] of [['charging', normal], ['solar', solar]] as const) {
      test(name, async ({ page }) => {
        await open(page, state);
        await expect(page.locator('.plug')).toBeVisible();
        await save(page, `${lang}/${name}`);
      });
    }

    test('history', async ({ page }) => {
      await open(page, normal, '#history');
      await expect(page.getByRole('listitem')).toHaveCount(history.energy_wh.length);
      await save(page, `${lang}/history`);
    });

    test('schedule', async ({ page }) => {
      await open(page, normal, '#schedule');
      await expect(page.getByRole('heading', { name: texts[lang]['nav.schedule'], level: 1 })).toBeVisible();
      await expect(page.locator('main input[type=time]').first()).toBeVisible();
      await save(page, `${lang}/schedule`);
    });

    test('settings', async ({ page }) => {
      await open(page, normal, '#settings');
      await expect(page.getByText(texts[lang]['nav.electrical'])).toBeVisible();
      // The whole list on one picture, with the navigation bar below it.
      const height = await page.evaluate(() => document.documentElement.scrollHeight);
      const { height: bar } = (await page.locator('nav').boundingBox())!;
      await page.setViewportSize({ width: 390, height: Math.ceil(height + bar) });
      await save(page, `${lang}/settings`);
    });

    test('load shedding', async ({ page }) => {
      await open(page, shedding, '#shedding');
      await unlock(page, lang);
      await expect(page.getByRole('checkbox').first()).toBeChecked();
      await save(page, `${lang}/load-shedding`);
    });

    test('setup', async ({ page }) => {
      await open(page, setup);
      await unlock(page, lang);
      await page.getByRole('button', { name: texts[lang]['setup.skip'] }).click({ timeout: 2000 }).catch(() => {});
      await expect(page.getByRole('heading', { name: texts[lang]['setup.limits'], level: 1 })).toBeVisible();
      await page.getByRole('slider').first().fill('10');
      await expect(page.locator('.stepper strong').first()).toHaveText('16 A');
      await page.getByRole('slider').first().blur();
      await save(page, `${lang}/setup`);
    });
  });
}
