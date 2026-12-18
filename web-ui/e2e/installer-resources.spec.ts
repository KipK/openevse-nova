import { readFileSync } from 'node:fs';
import { expect, test, type Page } from '@playwright/test';
import { extractFixtures } from '../scripts/fixtures-lib.mjs';

const { states } = extractFixtures(readFileSync(new URL('../../api/openapi.yaml', import.meta.url), 'utf8'));
const limit = { max_current_ma: 32000, phases: 1, phases_defaulted: false, saved: true, apply_pending: false };

async function prepare(page: Page) {
  let stored = limit;
  let pushState: (revision: number) => void = () => {};
  const snapshot = (revision: number) => ({
    ...states.charging, installer: { ...states.charging.installer, limits_rev: revision },
  });
  await page.route('/api/v1/state', route => route.fulfill({ json: snapshot(0) }));
  await page.routeWebSocket('/api/v1/events', ws => {
    pushState = revision => ws.send(JSON.stringify({ type: 'state', state: snapshot(revision) }));
    pushState(0);
  });
  await page.route('/api/v1/auth/login', route => route.fulfill({
    json: { token: '0123456789abcdef0123456789abcdef', idle_timeout_s: 600, expires_in_s: 3600 },
  }));
  await page.route('/api/v1/installer/limits', route => {
    if (route.request().method() === 'PUT') stored = { ...limit, max_current_ma: 16000, saved: false };
    return route.fulfill({ json: stored });
  });
  await page.goto('/#installer');
  await page.getByLabel('Mot de passe installateur', { exact: true }).fill('novatest42');
  await page.getByRole('button', { name: 'Déverrouiller', exact: true }).click();
  return () => {
    stored = { ...limit, max_current_ma: 24000 };
    pushState(1);
  };
}

for (const [width, height] of [[390, 844], [1280, 720]] as const) {
  for (const colorScheme of ['light', 'dark'] as const) {
    test(`French installer resources, ${width}×${height}, ${colorScheme}`, async ({ browser, baseURL }) => {
      const page = await browser.newPage({ baseURL, viewport: { width, height }, colorScheme, locale: 'fr-FR' });
      const button = (name: string) => page.getByRole('button', { name, exact: true });
      const capture = (name: string) => page.screenshot({
        path: `test-results/screens/installer-${name}-fr-${width}x${height}-${colorScheme}.png`,
      });
      try {
        const changeLimit = await prepare(page);
        await button('Maximum installateur').click();
        const current = page.getByLabel('Courant maximal (A)', { exact: true });
        await expect(current).toHaveValue('32');
        await current.fill('16');
        await button('Enregistrer').click();
        await expect(page.getByText('Appliqué, pas encore enregistré.')).toBeVisible();
        await capture('unsaved');

        await current.fill('20');
        changeLimit();
        await expect(page.getByText('Valeur modifiée sur la borne : 24')).toBeVisible();
        await expect(current).toHaveValue('20');
        await capture('changed-on-unit');

        await button('Point d’accès et redémarrage').click();
        await button('Réinitialiser la borne').click();
        await expect(page.getByLabel('Saisissez factory-reset pour confirmer')).toBeVisible();
        await expect(button('Effacer les réglages et redémarrer')).toBeDisabled();
        await capture('factory-reset');
      } finally {
        await page.close();
      }
    });
  }
}
