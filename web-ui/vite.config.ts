import { defineConfig, loadEnv, type Plugin, type ProxyOptions } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

import en from './src/locales/en.json';
import fr from './src/locales/fr.json';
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

function packEnglish(): Plugin {
  return {
    name: 'nova-pack-english',
    apply: 'build',
    enforce: 'pre',
    load: (id) => id.endsWith('/locales/en.json') ? JSON.stringify(pageTexts(en)) : undefined,
  };
}

// The charger of the browser tests keeps French.
function previewFrench(): Plugin {
  return {
    name: 'nova-preview-french',
    configurePreviewServer({ middlewares }) {
      middlewares.use('/api/v1/languages/fr', (_, response) => { response.end(JSON.stringify(pageTexts(fr))); });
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
      packEnglish(),
      previewFrench(),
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
