import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';

export default defineConfig({
  plugins: [svelte()],
  resolve: { conditions: ['browser'] },
  // The fixtures import ../api/openapi.yaml: without this, a kept transform cache refuses it once it changes.
  server: { fs: { allow: ['..'] } },
  test: { environment: 'jsdom', include: ['test/**/*.test.ts'], setupFiles: ['test/french.ts'], css: true },
});
