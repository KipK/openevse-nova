import { defineConfig, loadEnv, type Plugin, type ProxyOptions } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

import en from './src/locales/en.json';
import fr from './src/locales/fr.json';
import { shortenKeys } from './scripts/message-keys.mjs';
import { componentScope } from './scripts/scopes.mjs';

// Keep Vite's CSS ordering and minification, then ship the stylesheet inside the existing script.
function packStyles(): Plugin {
  return {
    name: 'nova-pack-styles',
    apply: 'build',
    enforce: 'post',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const js = bundle['app.js'];
        const css = bundle['style.css'];
        const html = bundle['index.html'];
        if (js?.type !== 'chunk' || css?.type !== 'asset' || !css.source.length || html?.type !== 'asset') {
          this.error('Expected app.js, style.css and index.html to pack the UI');
        }
        const shell = String(html.source);
        const link = /^ *<link rel="stylesheet"[^>]* href="\/style\.css">\n/m;
        if (!link.test(shell)) this.error('Missing style.css link in index.html');
        html.source = shell.replace(link, '');
        js.code = `document.head.appendChild(document.createElement("style")).textContent=${JSON.stringify(String(css.source))};` + js.code;
        delete bundle['style.css'];
      },
    },
  };
}

// The words of the charger's two-line screen are in the locale files, but the page never shows them.
const pageTexts = (texts: Record<string, string>) => Object.fromEntries(Object.entries(texts).filter(([key]) => !key.startsWith('lcd.')));

// Ship the message keys once: the French texts follow the order of the English ones, about 5 kB less after gzip.
function packFrench(): Plugin {
  const id = '\0nova-french';
  return {
    name: 'nova-pack-french',
    apply: 'build',
    enforce: 'pre',
    resolveId: (source) => source.endsWith('/locales/fr.json') ? id : undefined,
    load(loaded) {
      if (loaded.endsWith('/locales/en.json')) return JSON.stringify(pageTexts(en));
      if (loaded !== id) return;
      const texts: Record<string, string> = fr;
      const keys = Object.keys(pageTexts(en));
      if (keys.length !== Object.keys(pageTexts(fr)).length || keys.some(key => !(key in fr))) this.error('en.json and fr.json need the same keys');
      return `import en from '/src/locales/en.json';
        const texts = ${JSON.stringify(keys.map(key => texts[key]))};
        export default Object.fromEntries(Object.keys(en).map((key, index) => [key, texts[index]]));`;
    },
  };
}

function packKeys(): Plugin {
  return {
    name: 'nova-pack-keys',
    apply: 'build',
    enforce: 'post',
    generateBundle: {
      order: 'post',
      handler(_, bundle) {
        const js = bundle['app.js'];
        if (js?.type !== 'chunk') return this.error('Expected app.js to shorten the message keys');
        js.code = shortenKeys(js.code, this.parse(js.code), Object.keys(en));
      },
    },
  };
}

// `npm run dev` against a real unit: NOVA_TARGET=http://<unit address> in `.env.local` or the environment.
// The proxy sends the unit's own Host and drops Origin: Nova's guard refuses a foreign Origin, and a
// request without one is allowed (as curl). Dev only: the build and the preview do not use it.
type ProxyHooks = {
  on(event: 'proxyReq' | 'proxyReqWs', listener: (request: { removeHeader(name: string): void }) => void): void;
};

function devProxy(target: string): Record<string, ProxyOptions> {
  const route: ProxyOptions = {
    target,
    changeOrigin: true,
    ws: true,
    configure: (proxy) => {
      // Typed by hand: without the node types the proxy's event emitter methods are not visible.
      const hooks = proxy as unknown as ProxyHooks;
      for (const event of ['proxyReq', 'proxyReqWs'] as const) {
        hooks.on(event, (request) => request.removeHeader('origin'));
      }
    },
  };
  return { '/api': route, '/debug': route };
}

// D1: the build writes index.html, app.js and the files of public/ into firmware/esp32/ui/; scripts/size.mjs has the exact list.
export default defineConfig(({ mode, command }) => {
  const target = loadEnv(mode, '.', 'NOVA_').NOVA_TARGET;
  return {
    plugins: [
      svelte(command === 'build' ? { compilerOptions: { cssHash: componentScope() } } : {}),
      packStyles(),
      packFrench(),
      packKeys(),
    ],
    server: target ? { proxy: devProxy(target) } : undefined,
    base: '/',
    // A9, so the e2e run proves the injected CSS works under the firmware's policy (never add default-src or style-src).
    preview: {
      // Without this the preview takes the proxy of `server`, and a request that a browser test forgot reaches the real unit.
      proxy: {},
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
  };
});
