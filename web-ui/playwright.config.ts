import { defineConfig } from '@playwright/test';

// Runs against the committed build in firmware/esp32/ui, served with the A9 policy (`npm run build` first).
export default defineConfig({
  testDir: './e2e',
  // Every test opens its own page: the layout matrix of charge.spec.ts then uses every worker.
  fullyParallel: true,
  outputDir: './test-results/playwright',
  webServer: { command: 'npx vite preview --port 4173 --strictPort', url: 'http://localhost:4173', reuseExistingServer: false },
  use: { baseURL: 'http://localhost:4173' },
  projects: [
    { name: 'chromium', use: { browserName: 'chromium' } },
    { name: 'firefox', use: { browserName: 'firefox' } },
    { name: 'webkit', use: { browserName: 'webkit' } },
  ],
});
