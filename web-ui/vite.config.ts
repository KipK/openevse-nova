import { defineConfig, loadEnv, type ProxyOptions } from 'vite';
import { svelte } from '@sveltejs/vite-plugin-svelte';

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

// D1: the build writes exactly index.html, app.js, success.html (Apple's captive success page, m1-setup-network 5.1) and apple-touch-icon.png (both from public/) into firmware/esp32/ui/.
export default defineConfig(({ mode }) => {
  const target = loadEnv(mode, '.', 'NOVA_').NOVA_TARGET;
  return {
    plugins: [svelte()],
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
