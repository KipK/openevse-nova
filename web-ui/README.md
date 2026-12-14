# Nova web UI

Svelte 5 (runes), Vite and TypeScript. The build writes exactly two files, `index.html` and `app.js`, into
`../firmware/esp32/ui/`; they are committed, and CI checks that a clean build reproduces them byte for byte.
Design: `openspec/changes/m1-web-ui/design.md` (D1 build, D11 i18n, D12 tokens).

## Commands

Node >= 22.12. Run from `web-ui/`.

| What | Command |
|---|---|
| Install exactly the lockfile | `npm ci` |
| Type check and lints | `npm run check` |
| Unit and component tests | `npm test` |
| Build into `firmware/esp32/ui/` and print the zlib-9 size line | `npm run build` |
| Browser checks (Chromium, against the built files, with the A9 policy) | `npm run build && npx playwright test` |

The size line is early feedback. The gate is the firmware host test, which uses the firmware's own compressor (D13).

## Dependencies

One runtime dependency: `svelte`. Everything else is a dev dependency and never ships. Versions are pinned.

| Package | Why |
|---|---|
| `svelte` | The framework. Compiles to a small runtime plus the components. |
| `vite` | Bundler and dev server. Vite 8 `codeSplitting: false` gives one `app.js`. |
| `@sveltejs/vite-plugin-svelte` | Compiles `.svelte` files in Vite and Vitest (`css: 'injected'`). |
| `typescript` | Types for components and modules (`svelte-check`, `vite`). |
| `svelte-check` | Type and a11y diagnostics for `.svelte` files (`npm run check`). |
| `vitest` | Test runner (shares the Vite config). |
| `@testing-library/svelte` | Mounts components and queries them as a user would. |
| `jsdom` | DOM for Vitest. |
| `axe-core` | Accessibility rules (names, roles, labels) in component tests. |
| `@playwright/test` | Real-browser checks that jsdom cannot give: applied tokens, CSP, requests, WebSocket. |
| `yaml` | Reads `api/openapi.yaml` to extract the fake API's fixtures. |

## Layout

- `src/tokens.css`: design tokens, a light set and a dark set. It is imported with `?inline` and injected once at
  start, so the build emits no CSS file (D1).
