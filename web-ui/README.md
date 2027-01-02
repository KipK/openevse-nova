# Nova web UI

Svelte 5 (runes), Vite and TypeScript. The build writes exactly six files, `index.html`, `app.js`, and from `public/` `success.html` (Apple's captive success page), `apple-touch-icon.png` (iPhone home screen), `manifest.webmanifest` and `icon-512.png` (installation as an app, over https only), into
`../firmware/esp32/ui/`; they are committed, and CI checks that a clean build reproduces them byte for byte.

## Commands

Node >= 22.18. Run from `web-ui/`.

| What | Command |
|---|---|
| Install exactly the lockfile | `npm ci` |
| Dev server with hot reload against a real unit: put `NOVA_TARGET=http://<unit address>` in `web-ui/.env.local` (ignored by git) or the environment, then open the printed URL; `-- --host` serves it on the LAN for a phone. `/api` and `/debug`, the event stream included, go to the unit with its Host and without Origin (Nova refuses a foreign Origin) | `npm run dev` |
| Type check, lints, contrast and the help texts of `docs/help/` | `npm run check` |
| Unit and component tests | `npm test` |
| Build into `firmware/esp32/ui/` and print the zlib-9 size line | `npm run build` |
| Fixtures as contract samples, validated by `api/check.sh` (needs Python 3.10+ and network the first time) | `npm run fixtures:check` |
| Browser checks in Chromium, Firefox and WebKit against the built files with the firmware’s Content Security Policy. Covers the loading screen, the icons, two static assets, tokens, Charge layout with navigation, keyboard access, live Status and axe. CI and `tools/check.sh` run Chromium only; run all three before a release | `npm run build && npm run test:e2e` |

After a visible change of the UI, take the pictures of the README and the guides (`docs/images/`) again, in both languages: `npm run build && PICTURES=1 npx playwright test pictures --project=chromium`. Look at them before committing.

Install browsers with `npx playwright install chromium firefox webkit`. Playwright artifacts go in `test-results/playwright/`.

The size line is early feedback. The gate is the firmware host test, which uses the firmware's own compressor.

After building, run `tools/ui-size.sh HEAD` from the repository root to compare the working tree with the last
commit, or pass another revision such as `origin/main`. The host job publishes the same gzip comparison in the
GitHub Actions summary against the PR base (first parent on pushes). A missing base UI leaves the current size
and remaining budget visible. A negative remaining budget fails the job.

## Keeping the UI small

Every byte of the UI ships in the firmware image, and the size gate is hard. For every change of the UI:

- **Reuse the shared pieces before writing new ones**: `InstallerForm` and its `saveButton` snippet for a settings form,
  the class `credentials` of `tokens.css` for a PIN or password form, `formatNumber` (one decimal at most) and
  `formatTime` of `lib/i18n.svelte.ts`. Create an `Intl` formatter only for another precision or style.
- **Styles**: what two components share goes to `tokens.css` or `InstallerForm`, once. Write plain `<style>` blocks:
  the build packs, minifies and scopes them. Never go back to `css: 'injected'` or `?inline`.
- **Texts**: short lines, English first, then the other languages (`src/locales/`). Explanations go behind "?" (`docs/help/`), which costs the image nothing.
  Reuse an existing key when the words are the same.
- **No new runtime dependency, font or picture.**
- **Measure**: run `tools/ui-size.sh origin/main` after the build and give the signed difference in the task or commit.
  A difference larger than planned is looked into before the review. Raising the limit is the owner's decision.

## Dependencies

One runtime dependency: `svelte`. Everything else is a dev dependency and never ships. Versions are pinned.

| Package | Why |
|---|---|
| `svelte` | The framework. Compiles to a small runtime plus the components. |
| `vite` | Bundler and dev server. Vite 8 `codeSplitting: false` gives one `app.js`. |
| `@sveltejs/vite-plugin-svelte` | Compiles `.svelte` files in Vite and Vitest with external styles. |
| `typescript` | Types for components and modules (`svelte-check`, `vite`). |
| `svelte-check` | Type and a11y diagnostics for `.svelte` files (`npm run check`). |
| `vitest` | Test runner (shares the Vite config). |
| `@testing-library/svelte` | Mounts components and queries them as a user would. |
| `jsdom` | DOM for Vitest. |
| `axe-core` | Accessibility rules (names, roles, labels) in component tests. |
| `@playwright/test` | Real-browser checks that jsdom cannot give: applied tokens, CSP, requests, WebSocket. |
| `yaml` | Reads `api/openapi.yaml` to extract the fake API's fixtures. |

## Layout

- `src/tokens.css`: design tokens, a light set and a dark set. It loads before component styles. For production,
  `scripts/scopes.mjs` numbers sorted component paths under `src/`. Vite minifies all styles together, then
  `packStyles` in `vite.config.ts` embeds the stylesheet once in `app.js` and removes the CSS link and file.
  Keep scratch components outside `src/` to reproduce the same scope numbers.
- `src/lib/i18n.svelte.ts`, `src/locales/<code>.json`: `t(key, params)`, plurals as `<key>.one` / `<key>.other` (and the other
  forms of a language), fallback the language, English, the key. Only English is in the image. The page reads another one from
  `GET /api/v1/languages/<code>` before its first text, 3 s at most; a text with other placeholders than the English one stays
  English. Give `Intl` `getLocale()`, not `getLang()`. The keys keep their names in the build: a pack is read by them.
  The preview server of the browser tests keeps French (`previewFrench` in `vite.config.ts`); unit tests have it from the
  start (`test/french.ts`).
- `src/lib/languages.svelte.ts`: a language is added or removed (`PUT`, `DELETE`), outside the request queue; added means that
  its pack has been read. `src/LanguageOffer.svelte` is the bar above the page, and brings the language shown to the version
  of Nova; Settings has the list.
- `scripts/locales.mjs` (in `npm run check`): the other languages. A missing text is only counted (`--complete` refuses it). An English
  text reworded under the same key since the last version fails: use a new key, or add it with its new text to
  `scripts/reworded.json` if the old translations still fit.
- `src/lib/help.ts`, `src/Help.svelte`, `scripts/help.mjs`: the "?" help. A topic is a name in the list of `help.ts`, with `docs/help/en/<topic>.md` and `docs/help/fr/<topic>.md`; the window reads them from GitHub.
  To add one: add the name to `topics`, put `<Help topic="name" label={...} />` beside the label or heading (in a
  `div.with-help`), and write both files, at most 1,500 characters: a `# ` title, an empty line, paragraphs, `- ` lists
  and `**bold**` only, and last one link `[text](../../<guide>.md#<section>)`. `node scripts/help.mjs` checks them.
- `scripts/guides.mjs`: the guides and help texts in the other languages, against the English ones: links, names of the page,
  numbers, code. An English text that changed is listed as "to bring up to date" and does not fail. Translate it again, then
  `node scripts/guides.mjs --done <code> <file>`.
- `src/lib/prefs.ts`: the only module that uses browser storage: `nova.lang` and `nova.theme`, and in the storage of the tab `nova.session`, the installer token.
- `src/tokens.pairs.json`: the text/background token pairs `npm run check` holds to WCAG AA (4.5:1 text, 3:1 large text and graphics).
- `scripts/lint.mjs`: no literal text in templates, no `{@html}`, storage only through `prefs.ts`. Fixtures that break each lint are in `test/lint-fixtures/`.
- `scripts/fixtures-lib.mjs`: the OpenAPI examples and the variants derived from them (link down, stalled, every `paused_by`, every warning, ...).
- `test/fake/`: the fake API for tests, `installFakeApi()`. Scriptable `fetch` (silence, 503, 504, network error, delay) that fails a test on
  two requests in flight, and a `WebSocket` that sends state, info and console messages and records the client's frames. A refused
  upgrade is an `error` event then `close` 1006 with no status, as a browser shows it.
