import { defineConfig } from '@playwright/test';

// No web server: each test answers the requests itself from the built files (`npm run test:e2e` builds them).
export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  outputDir: './test-results/playwright',
  projects: [{ name: 'chromium', use: { browserName: 'chromium' } }],
});
