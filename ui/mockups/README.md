# Nova web UI: mockups and design note

Status: for owner validation before M1-8. No production code.

## How to view

Open `index.html` in a browser (no server, no network). Everything is in that one file: CSS, inline SVG icons, two inline JSON dictionaries (FR, EN) and about 350 lines of vanilla JS.

- The dark bar on top is **scaffolding**, not product UI. It switches screen, charge state and feedback states (offline, stale, 503, 504, unsaved setting, PIN lockout, refused claim, recovery required, all warnings, no clock) and can show a 390 px phone frame.
- The product header has the FR/EN toggle and the day/night button (auto, light, dark). Auto follows `prefers-color-scheme`.
- The layout uses container queries, so the phone frame and a real phone behave alike. Under 900 px: bottom tab bar. From 900 px: sidebar and two columns.
- Deep links for review: `index.html?screen=charge&state=limited&theme=dark&lang=en&fb=stale,busy&phone=1`.
  `screen`: charge, firstrun, login, installer, prefs, diag, history, solar. `state`: see the selector.
- The mock state objects have the shape of `GET /api/v1/state` (`api/openapi.yaml` `State`), and the UI renders from them: nothing on screen is computed from data the API lacks, except what is stated below.

## Screens and the API fields they use

| Screen | Fields |
|---|---|
| Charge hero | `status.kind/paused_by/fault_state`, `link`, `measurements.current_ma/voltage_mv/session_energy_wh`, `limits.binding/permitted_ma/temporary`, `closed_gates`, `resume_in_ms`, `installer.commissioned` |
| Requested, allowed, measured | `requested.current_ma`, `limits.permitted_ma`, `measurements.current_ma` |
| Mode | `mode` (`normal`, `off`), `POST /commands/mode`. Solar and Scheduled are shown disabled with an M2+ badge. |
| Limit | `limits.permanent_ma/temporary`, `installer_max_ma` as slider maximum, `clock.state`, commands permanent/temporary/clear |
| First run, login | `installer.pin_status`, `POST /auth/pin`, `/auth/login`, 409 `pin_already_set`, 429 `locked_out`, 409 `recovery_required` |
| Installer | `GET/PUT /installer/limits` (`saved`, `apply_pending`), `/installer/system` (incl. read-only `dhcp_domain`, `wifi_psk_set`), `/restart`, `/factory-reset` (`confirm` + `current_pin`) |
| Settings, diagnostics | `warnings[]`, `link`, `clock`, `temperature_ddegc`, `controller_capacity_ma`, `events_dropped`, `seq`, `button_owned`, `GET /info` |
| History, Solar | M2+ placeholders (dashed, badged). No API yet. |

Honesty notes: the kW figure is `current × voltage`, shown with "≈" and labelled "computed". There is no vehicle name, no per-phase data, no graph and no decorative illustration. The reason for a limit or a pause is always on the hero card. There is exactly one primary action per state (pause, resume, switch to Normal, or set up the charger) and none when nothing can be done (disconnected, fault, link down).

## Design tokens

CSS custom properties on `:root`; the dark set applies from `prefers-color-scheme` unless `data-theme="light"`, or when `data-theme="dark"` is set. Contrast ratios were computed with the WCAG 2.x formula (script run during this work).

| Token | Light | Dark | Use |
|---|---|---|---|
| `--bg` / `--surface` | #f3f5f7 / #ffffff | #0d1217 / #161d24 | page, cards |
| `--text` on surface | #14202b, 16.5:1 | #e9eef3, 14.6:1 | body |
| `--muted` on surface | #4a5865, 7.3:1 | #9fadba, 7.4:1 | secondary text (also 6.2:1 on `--sunken` light, 7.9:1 dark) |
| `--accent` / `--on-accent` | #0a56c4 / #fff, 6.7:1 | #6aa9ff / #04101f, 7.9:1 | primary button, links, focus |
| `--ok` on `--ok-bg` | #0b6b36 / #e2f4e8, 5.8:1 | #5fd48a / #12301f, 7.7:1 | charging |
| `--warn` on `--warn-bg` | #7a4a00 / #fff1d1, 6.7:1 | #f3bd55 / #38290a, 8.2:1 | limited, paused, unsaved |
| `--danger` on `--danger-bg` | #b0261b / #fde7e4, 5.7:1 | #ff8f84 / #401a17, 6.9:1 | fault, link down, errors |
| `--info` on `--info-bg` | #0a5086 / #e3f0fb, 7.2:1 | #7cc0ff / #12293d, 7.7:1 | waiting, countdown |
| `--border` (controls) on surface | #8794a1, 3.1:1 | #6f7e8c, 4.1:1 | input and button borders, at least 3:1 (WCAG 1.4.11) |

All text pairs are at least 4.5:1 (AA). `--line` is a decorative divider, not a control border (2.8:1 on `--bg`, not used to identify a control).

- **Spacing:** 4, 8, 12, 16, 24, 32 px (`--s1` to `--s6`).
- **Radius:** 8 (controls), 14 (cards), 22 (reserved).
- **Type scale:** 13, 15, 16, 20, 28, 52 px (`--fs-xs` to `--fs-hero`), system font stack, tabular numerals for measurements. Weights 500, 600, 650, 750.
- **Touch:** `--touch: 48px` for buttons and fields, 44 px minimum for chips, tabs, segment options, range input; the tab bar is 60 px.

## Components (inventory)

Shell: AppHeader (brand, ConnPill, LangSwitch, ThemeButton), TabBar / SideNav, SubNav (pills), Banner (tones ok, info, warn, danger), Toast area.
Charge: StateHero (status icon + label, hero number, reason callout, primary action), TripleReadout (requested, allowed, measured), Segmented (radio group, used for mode, scope, theme, Wi-Fi password choice), RangeSlider with scale, DurationSelect.
Forms: Field (label, input, hint, error), PasswordInput with reveal, ChipList (extra host names), ReadOnlyField (DHCP domain), Steps (first run).
Lists: KeyValueList (about, diagnostics), ListRow (languages, warnings), Badge (M2+, Preview), Pill (status), Skeleton (placeholders).
Overlay: ConfirmDialog (native `<dialog>`, factory reset).
Icons: 24 inline SVG symbols in a sprite (about 2 KB raw), stroke style, always paired with text.

## Navigation model

- **Mobile (≤ 899 px):** bottom tab bar with three tabs: Charge, History, Settings. Charge is the default and fits one screen's top half with the primary button visible. Inside Settings, a pill sub-navigation: Preferences, Installer (lock icon), Diagnostics. The primary action is full width, within thumb reach.
- **Desktop (≥ 900 px):** same three destinations in a left sidebar. Charge becomes two columns (state and readouts on the left; mode and limit on the right). Installer becomes two columns (limits, PIN and reset on the left; system and network on the right). Content is capped at 1100 px.
- **Installer** is not a fourth tab: it is under Settings and gated by the PIN. Its three states are first run (claim), login, and session. The Charge card for a fresh unit links straight to first run.
- History and Solar are reachable only as M2+ placeholders (History tab; Solar card appears only when a meter exists).

## CSS approach: recommendation

**Recommendation: home-made CSS, token-based, about 5 to 6 KB gzip in the real UI. No framework.**

Measured with `gzip -9` on the files from jsDelivr (2026-12-08):

| Option | Raw | gzip |
|---|---|---|
| Pico.css 2.0.6 (`pico.min.css`) | 82.2 KB | 11.5 KB |
| Pico.css classless | 70.2 KB | 10.2 KB |
| Bulma 1.0.2 | 677 KB | 65 KB |
| water.css 2.1.1 | 22.7 KB | 3.6 KB |
| simple.css 2.3.0 | 8.7 KB | 2.6 KB |
| mvp.css 1.17.2 | 10.2 KB | 2.6 KB |
| **This mockup's whole stylesheet** (tokens, 25 components, both themes, layout; whitespace-minified by hand-rolled regex) | 12.0 KB | **3.2 KB** |

Reasoning: Pico costs 10 to 11 KB gzip, about three times the full mockup stylesheet, and styles generic HTML. This UI is mostly custom components (segmented control, hero card, banners, slider scale) that Pico does not provide, so we would pay for the framework and still write the components. The classless micro-frameworks (simple, mvp, water) are cheap but give a "blog page" look, set their own colour variables that would fight our AA-checked tokens, and have no 48 px touch targets. With Svelte 5 scoped styles, the tokens go in one global file and each component adds its small block. Utility frameworks (Tailwind) add a build step and class noise for a 3-tab app; not worth it.

Browser baseline assumed: container queries, `:focus-visible`, `<dialog>` (all of 2023+). If the owner needs older phones, replace container queries with media queries (about 0 KB difference); the phone frame in the mockup is the only reason they were used.

## Size estimate against 100 KB gzip

| Part | Estimate (gzip) | Basis |
|---|---|---|
| Svelte 5 runtime, tree-shaken | 12 to 18 KB | typical small-app figure, unverified for this build |
| App components and logic (state store, WS client, API client, 8 screens, validation) | 25 to 35 KB | the mockup's un-minified JS, which renders most screens and contains the mock data, is 8 KB gzip; the real app has client code for 15 endpoints |
| CSS | 5 to 6 KB | measured 3.2 KB for the mockup |
| Icons | 1 to 2 KB | 24 symbols |
| i18n loader | about 1 KB | 40 lines |
| Language packs, **one loaded at a time** | FR 5.0 KB, EN 4.4 KB (246 keys; expect about 6 KB for about 350 keys) | measured on the inline dictionaries |
| **Total, first load** | **about 50 to 70 KB** | leaves 30 KB or more of margin; 2 languages on flash: about +10 KB |

Everything must be measured with the real build (`vite build`, `gzip -9`); these figures are a plan, not a result.

## i18n proposal

### File layout

```text
ui/i18n/en.json     # source of truth, also the fallback, always compiled in
ui/i18n/fr.json
ui/i18n/<code>.json # community languages: in the repo, not necessarily on flash
```

The device serves packs as static files `/i18n/<code>.json` (gzip-encoded, long cache keyed by build). `en` is bundled into the JS (fallback); the selected language is loaded on demand. The choice is remembered in the browser (not a secret) and defaults to `navigator.language`.

### Format (version 1)

```json
{
  "meta": {
    "format": 1,
    "code": "fr",
    "name": "Français",
    "english_name": "French",
    "dir": "ltr",
    "ui_version": "0.1.0",
    "ui_commit": "c92016e"
  },
  "strings": {
    "state.charging": "En charge",
    "paused.countdown": "Reprise dans {time} (durée minimale d'arrêt pour protéger le relais).",
    "dur.hours.one": "{count} heure",
    "dur.hours.other": "{count} heures",
    "error.too_soon": "Trop tôt : réessayez dans {retry_after_s} s."
  }
}
```

- **Key naming:** flat, lowercase, dot-separated `area.element[.variant]`. Keys that mirror API enums use the enum value verbatim, so a new enum value only needs one new key: `state.<status.kind>`, `paused.<paused_by>`, `gate.<gate>`, `reason.binding.<cap_source>`, `link.<link>`, `warn.<warning>` (+ `.help`), `error.<error.code>` (+ `.title`, `.body`). The API returns codes and parameters, never messages (api D4), so the UI builds every error sentence from `error.<code>` and the response params (`{retry_after_s}`, `{min_ma}`, ...).
- **Interpolation:** `{name}` only. No markup, no nested logic. Values are formatted by the UI before substitution.
- **Plurals:** CLDR suffixes `.zero .one .two .few .many .other`, chosen with `Intl.PluralRules(lang)` when a `count` param is passed; `.other` is required, and the bare key is the last fallback. No ICU MessageFormat parser needed.
- **Numbers, units, dates:** only through `Intl` (`NumberFormat`, `DateTimeFormat`, `RelativeTimeFormat`, `PluralRules`). Finding: the `unit` style of `Intl.NumberFormat` has no ampere, volt, watt or kilowatt-hour (it fails on them; only `celsius` of ours exists), so the UI formats the number with `Intl` and appends the SI symbol with a non-breaking space. Symbols are not translated.
- **Fallback:** key missing in the current pack, then the English pack, then the key itself (visible, so it gets reported).
- **`meta`:** `format` (integer; the loader refuses a higher major than it knows), `code` (BCP 47), `name` (shown in the picker, in its own language), `english_name`, `dir`, and `ui_version` + `ui_commit` which say which UI build the keys match. A mismatch is allowed (missing keys fall back to English) but shown as "partial".

### Validation of a downloaded pack (never trust it)

1. **Size cap:** at most 32 KB raw (the current FR pack is 13.7 KB). Enforced by the downloader, by the device on upload, and by the loader.
2. `JSON.parse`; top-level keys exactly `meta` and `strings`; `meta.format` is supported; `code` matches `^[a-z]{2,3}(-[A-Z][A-Za-z]{1,3})?$` and matches the file name.
3. **Keys only:** every key must exist in `en.json` of the same build; unknown keys are dropped. Values must be strings of at most 512 characters, without control characters.
4. **Placeholders:** the set of `{name}` placeholders in a value must be a subset of the English one for that key.
5. **Rendered as text, never HTML:** values go through Svelte text interpolation or `textContent`. `{@html}` is banned for strings (lint rule). In this mockup `esc()` is applied to every dictionary value to model that.
6. Pin to the build: the URL contains the commit of the running firmware, so the pack cannot change after release (a Git commit content is immutable). The firmware build can embed a manifest `{code: sha256, size}` so the device can check what the browser uploads (the browser cannot hash it itself: `crypto.subtle` needs HTTPS, and v1 is plain HTTP).
7. Worst case after all this is a misleading wording, not code execution. Hence the upload should require installer level (open question 5).

### Language download, later: two options

**(a) The firmware fetches the pack from GitHub.**
- Pros: the phone needs no Internet; one tap, works from any client including HA; the device can verify against its embedded manifest before storing.
- Cons: needs an HTTPS client and TLS on the ESP32. TLS is planned only for M6, so this is blocked until then. Costs flash (a CA root or bundle), about 40 KB RAM during the handshake, a correct clock first (SNTP), redirect and error handling, and a new outbound network dependency for a safety-adjacent device.

**(b) The browser fetches from `raw.githubusercontent.com` at the build commit and uploads the pack to the device.**
- Pros: no TLS or HTTPS client in the firmware; works in v1 (plain HTTP page, HTTPS fetch is allowed); the device only needs `PUT /api/v1/i18n/{code}` plus size and manifest checks; no new outbound traffic from the charger.
- Cons: the phone must have Internet (often the garage Wi-Fi has it, a phone on mobile data cannot reach the LAN device at the same time on some OSes); needs a CSP `connect-src https://raw.githubusercontent.com` exception, ideally only for the settings view, which slightly widens the attack surface; the UI must know the build commit (see API gaps); a new upload endpoint and a FS partition budget for packs.

**Recommendation: (b) for the first downloadable-language release, keep (a) as an M6+ option.** It needs no TLS, keeps the charger offline from the Internet, and the validation steps above apply in the same way for both. The UI part (picker, validation, upload) is a self-contained Settings card, which the mockup already shows as "Preview".

## Accessibility

- Touch targets: 48 px for buttons and fields, 44 px minimum for everything tappable (chips, tabs, segment options, the range input, icon buttons).
- Focus: `:focus-visible` 3 px outline with 2 px offset in a token colour that passes 3:1 on both themes; the segmented radios show focus on their label; the dialog is the native `<dialog>` (focus trap and Esc for free).
- Reduced motion: no animation is required to understand anything; a `prefers-reduced-motion` rule disables transitions.
- Colour is never the only signal: every status has an icon and text (charging = bolt + "En charge", fault = warning triangle + code), the tab bar has labels, active tab has a bar, disabled options have an M2+ badge or an explanation.
- Semantics: `role=radiogroup` for segmented controls, `aria-live=polite` on the hero, `role=alert` for errors and lockout, labelled inputs, `aria-describedby` on the temporary-limit option when the clock is missing, `lang` follows the pack, `aria-label` on icon-only buttons.
- Zoom: layout is fluid; type in rem; tested at 390 px.
- Not done in the mockup: screen reader testing, forced-colors mode, RTL (the `dir` field of `meta` is reserved).

## API data missing for a screen

1. **Charge hero, elapsed session time:** the plan wireframe shows "Session 12,4 kWh · 1 h 42", but `State` has only `measurements.session_energy_wh`. Needs a session start or elapsed field (for example `session_elapsed_s`). The mockup shows energy only.
2. **Diagnostics, `reset_stalled`:** `m1-config` D8 raises this warning, but `StateWarning` in `api/openapi.yaml` does not list it, and neither does `EventWarning`. The mockup shows it; the enum needs it.
3. **Charge, fault text:** `status.fault_state` is a raw RAPI `$GS` number. A readable message needs a code-to-text table in the UI (keys `fault.<code>`) taken from the controller's documented states; the mockup shows the code only.
4. **Charge, minimum-off countdown:** `resume_in_ms` does not say whether a resume was requested or whether the wait is only the minimum off time, and `paused_by` after a Resume press is not specified. The mockup assumes `paused` + `user_pause` + `resume_in_ms`, with the button disabled. Needs a decision (open question 3).
5. **Language download (option b), build commit:** `Info.build` is a free string ("date and source revision", ≤ 48 chars). The UI needs a separate `git_commit` field to build the GitHub URL. Needs `GET /i18n` (installed packs, sizes) and `PUT/DELETE /i18n/{code}`; none exists. Not M1 if downloads come later; the `ui_commit` in `meta` already works for bundled packs.
6. **Diagnostics, network:** no IP address, Wi-Fi SSID in use, RSSI, uptime or reset reason in `State` or `Info`. The plan wireframe's "Wi-Fi" indicator is shown in the mockup as the *UI's connection to the charger* (WebSocket), which is what the UI really knows. If the owner wants the Wi-Fi signal, a `network` block is needed.
7. **Login, lockout on load:** a lockout can only be discovered by trying to log in (429 + `retry_after_s`). The mockup shows it after an attempt; a locked unit cannot be shown on page load. Acceptable, flagged only.
8. **Settings, user preferences:** the API has no user-level setting other than mode and limits (no unit, no display, no language preference). Language and theme are therefore browser-local in the mockup.
9. **Temporary limit, bounds:** the duration range (60 to 86400 s) and the 6 A minimum are only in error params and the schema description, not in `/state`. The mockup hard-codes presets (30 min to 24 h) and 6 A.
10. **History and Solar:** nothing in M1 (placeholders only).

## Open questions for the owner

1. **History tab in v1.** The plan says a session list is the v1 history, but no endpoint stores sessions. Keep the tab as a placeholder until M2, or hide it in v1 (two tabs)?
2. **Power display.** Show the derived "≈ kW" (current × measured voltage), or only amperes and kWh?
3. **Pending resume.** During the 60 s minimum off time, should the user be able to cancel (a Pause), and should the hero still say "Paused"? The mockup disables the button and shows the countdown.
4. **Language and theme storage.** Browser-local only (mockup), or stored on the device so every phone shows the same language?
5. **Who may upload a language pack?** User level (anyone on the LAN) or installer only? Recommended: installer.
6. **Fault messages.** Is the code alone acceptable in v1, or do we write a text for each controller fault state (needs a source table and a translation per code)?
7. **Installer session on the Charge screen.** Should the Charge card for an uncommissioned unit link to first run (mockup) or only say "ask your installer"?
8. **Lower browser baseline.** Is a phone older than 2023 a supported target? It decides container queries and `<dialog>`.
9. **FR style.** "Borne" (charger) and "Courant maximal" are used; confirm terms, and whether the installer vocabulary should stay in French for a French installer.
10. **Hostname in the header.** Keep `openevse-xxxx` visible on the phone? It helps multi-charger homes but costs width (hidden under 480 px in the mockup).
