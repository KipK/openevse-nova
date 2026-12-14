import { defineConfig } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

// D1: the build writes exactly index.html and app.js into firmware/esp32/ui/.
export default defineConfig({
  plugins: [svelte()],
  base: '/',
  // A9, so the e2e run proves the injected CSS works under the firmware's policy (never add default-src or style-src).
  preview: {
    headers: {
      'Content-Security-Policy': "script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'",
    },
  },
  build: {
    outDir: '../firmware/esp32/ui',
    emptyOutDir: true,
    modulePreload: false,
    cssCodeSplit: false,
    sourcemap: false,
    reportCompressedSize: false,
    rollupOptions: {
      output: {
        codeSplitting: false,
        entryFileNames: 'app.js',
        assetFileNames: '[name][extname]',
      },
    },
  },
});
