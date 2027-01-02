import { svelte } from '@sveltejs/vite-plugin-svelte';
import { readdirSync, readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import type { Plugin } from 'vite';
import { defineConfig } from 'vite';

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url));

/** Every package whose code is in the page: its licence files go with it (esptool-js is Apache-2.0). */
const shipped = ['esptool-js', 'esp-flasher-stub', 'pako', 'atob-lite', 'svelte'];
const licences = (): Plugin => ({
  name: 'licences',
  generateBundle() {
    const text = shipped.map((name) => {
      const dir = here(`node_modules/${name}/`);
      const files = readdirSync(dir).filter((file) => /^(licen[sc]e|notice)/i.test(file));
      if (!files.length) this.error(`no licence file in ${name}`);
      const { version, license } = JSON.parse(readFileSync(`${dir}package.json`, 'utf8'));
      return [`== ${name} ${version} (${license}) ==`, ...files.map((file) => readFileSync(dir + file, 'utf8'))].join('\n\n');
    });
    this.emitFile({ type: 'asset', fileName: 'licenses.txt', source: text.join('\n\n') });
  },
});

// `--mode e2e` replaces the serial loader by a false board, for the browser tests only.
export default defineConfig(({ mode }) => ({
  base: './',
  plugins: [svelte(), licences()],
  resolve: { alias: mode === 'e2e' ? [{ find: /^\.\/esptool$/, replacement: here('e2e/fake-esptool.ts') }] : [] },
  build: { outDir: mode === 'e2e' ? 'dist-e2e' : 'dist', modulePreload: { polyfill: false } },
}));
