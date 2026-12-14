# Design

## Facts and assumptions

Each claim this design rests on, with its evidence. "unverified" claims that a decision depends on are probes in tasks group 0. Paths are relative to the repo root unless they start with `../` (workspace) or `~/.cargo/registry/…/<crate>/` (crate sources as vendored on the build machine).

| # | Claim | Evidence | Status |
|---|---|---|---|
| F1 | The firmware serves every file of `firmware/esp32/ui/` gzip (flate2 best, miniz_oxide) from the image, with `Cache-Control: no-cache`, a content `ETag`, 304 on match and `Content-Security-Policy: frame-ancestors 'none'`. Lookup is exact path, `/` = `/index.html` | `crates/api/src/ui.rs:7-10,25-34`; `firmware/esp32/src/assets.rs:58-90`; `m1-firmware-integration` design D12 | verified (code) |
| F2 | Size gate: every image kind ≤ 1,074,560 B. Measured on 2026-12-14: `release esp32` 948,800 B (headroom 125,760 B), `test esp32s3` 1,002,896 B (headroom 71,664 B) | `AGENTS.md` commands table; `m1-firmware-integration` tasks.md 10.2 | verified (build record) |
| F3 | Access point: 2 HTTP connection tasks; the station has 7. At most 3 long-lived slots (WebSocket or firmware upload), at most 1 of them through the AP. Keep-alive idle timeout 1 s | `crates/api/src/ws.rs:51-55,295-325`; `m1-firmware-integration` D12 | verified (code) |
| F4 | A firmware upload takes one of the same long-lived slots: through the AP, an open UI WebSocket makes the upload fail with 503 `too_many_clients` | `crates/api/src/ws.rs:300-305` (`admit_upload`, same totals) | verified (code) |
| F5 | smoltcp answers a SYN that no listening socket takes with a RST. A browser's third concurrent connection to the AP is therefore reset, not queued | `~/.cargo/registry/…/smoltcp-0.13.1/src/iface/interface/tcp.rs:31-57` (embassy-net 0.9.1 uses smoltcp 0.13, `m1-api-v1` D9) | verified (source) |
| F6 | WebSocket: the first message is a full state. After that, a state is sent on change at most once per 1000 ms and at least every 30 s (`STATE_MAX_INTERVAL_MS`). Countdown ages are excluded from the change test. Queue of 8, then a `resync` state. Text frames from the client are ignored | `crates/api/src/ws.rs:65-72,96-147`; `m1-api-v1` D7 | verified (code) |
| F7 | Browsers expose no WebSocket ping API to scripts, and a peer that vanishes without FIN is detected only when the browser writes. The UI sends nothing. So only a silence timer detects a dead Nova | RFC 6455 §5.5.2 (ping/pong are control frames the user agent handles); WHATWG WebSocket API has no ping method | unverified in target browsers (design does not depend on `onclose` timing) |
| F8 | State document: worst case 1,553 B, `STATE_BUF` = 1600 B. `FRAME_BUF` = `STATE_BUF` + 80. The reply buffers come from the heap per request | `crates/api/src/render.rs:28-31`; `ws.rs:77`; `m1-firmware-integration` D12 "As built 5.1" | verified (code) |
| F9 | Free heap must stay ≥ 80 KB 60 s after boot with station, AP, one AP client and one WebSocket client (classic ESP32, L3) | `m1-firmware-integration` D14 | owner decision |
| F10 | The link already holds `$GS` elapsed time (`elapsed_s`), `$GU` session Ws and lifetime Wh (`energy`), `$GV` firmware and RAPI strings (`version`, 24 B and 16 B), the cable cap and the temperatures | `crates/rapi/src/link/snapshot.rs:20,34,43,46-47`; `crates/rapi/src/typed.rs:85-89,103-118,138-149` | verified (code) |
| F11 | `$GS` elapsed is the time with the relay closed (state C) accumulated over the plug-in session. It resets when a vehicle connects and when a new session starts after `ECVF_SESSION_ENDED`. It holds while paused | `../open_evse/firmware/open_evse/J1772EvseController.cpp:465-474,1476-1480,2139-2140`; `.h:399-400` (v9 tree) | verified on v9 source; v8.2 unverified (task 3.6 L3) |
| F12 | `$GU` lifetime total excludes the running session until unplug | `.local/docs/audit-m0-existing-firmware.md:118` | verified (audit) |
| F13 | The resolver computes the state of every cap (`comms_loss`, `cable`, `controller_max`, `installer`, `user`) as Fresh / Stale (safe value) / Absent. `ChargerState` exposes only `permitted_ma` and `binding` | `crates/evse-core/src/constraints.rs:88-145`; `charger/types.rs:191-225` | verified (code) |
| F14 | Vehicle presence: state B or C, or the EV flag `0x0100` in state A or sleeping, on a fresh reading. Anything else is unknown | `crates/api/src/firmware_update.rs:438-476` (`vehicle_check`, `m1-ota` D5) | verified (code) |
| F15 | User limits are accepted from 6000 mA to `installer_max_ma`, not to the controller maximum. A temporary limit needs the clock (`ClockNotSet`) | `crates/evse-core/src/charger/user.rs:151-160,189-196` | verified (code) |
| F16 | While the link is down, `SetMode`, the limits and `Pause` are accepted and stored. `Resume` is refused: a stale controller fault counts as present, so a gate is closed | `charger/mod.rs:750-770`; `constraints.rs:224-230,391` | verified (code) |
| F17 | esp-radio 1.0.0-rc.0 `WifiController::scan_async(&mut self, &ScanConfig) -> Result<Vec<AccessPointInfo>, WifiError>`. Facts: it needs the controller exclusively; it takes an event-channel subscriber with `.expect`; it is "not supported in AccessPoint-only mode"; a scan during a connect is aborted with an error; the default is active, 10–20 ms per channel, hidden networks off, `max` optional | `~/.cargo/registry/…/esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3744-3790,3796-3800`; `src/wifi/scan.rs:62-69,85-109` | verified (source) |
| F18 | The `wifi` task is the sole owner of `WifiController`. It holds one event subscriber slot at a time, out of 4. A fresh unit runs AP-only. A connect attempt is bounded by 20 s. Probe 0.2 adds: `apply_radio(ApAndStation)` returns `InvalidArguments` when no station is stored (`wifi.rs` match arm), so an idle station on a unit with no SSID needs its own configuration (the driver accepts the default one, F19). | `firmware/esp32/src/wifi.rs:1-37,59,186-197`; `crates/config/src/wifi.rs:26-30` | verified (code) |
| F19 | Probe 0.2, **L2 (esp-emu 1.5.0, `test esp32s3` image plus a throwaway scan probe, branch `ui-probe-fw` commit 10c7819 on ffde29e; blank NVS, esp-emu's station joined the AP, the probe ran 10 s later; two full runs agree)**. Emulated Wi-Fi: the 481 ms scan time is esp-emu's constant, not a radio figure. (1) `scan_async` in AP-only: `Err(WifiError::Other)` at 0 ms. (2) `set_config(AccessPointStation(StationConfig::default(), ap))`, an idle station with an empty SSID: accepted, 1 ms; the scan then returns `Ok` with the emulator AP (`myssid`, ch 1, -30 dBm, WPA2), 481 ms, twice in a row. (3) The switch AP-only to AP+STA **dropped the associated AP client**: `AccessPointStationDisconnected {reason 2}` then `AccessPointStop`, and the emulated station re-associated 505 ms later (a phone's behaviour is L3, probe 0.3). Source agrees: `set_config` calls `stop_impl` (`esp_wifi_stop`) whenever the mode changes (`esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3480`). Two `Lost event` warnings came with it (event channel capacity), and the `wifi` task saw none of these events (the blind spot of F18). (4) During a connect attempt (station set to an absent SSID, connect started by the first poll of `connect_async`, future dropped): two scans in a row returned `Err(WifiError::Other)` at 0 ms, a control scan with the same configuration and no connect returned `Ok`, a scan 3.5 s later returned `Ok`. The error is the same variant as in AP-only, so the two cannot be told apart by value. (5) Future dropped after 50 ms: no leak (free heap 80,772 B before and after 10 cycles of drop, 1.5 s, full scan; every full scan `Ok` with 1 network). But a scan started while the dropped one was still running **returns `Ok` with 0 networks at 0 ms**, not an error: gaps of 0, 100, 250 and 400 ms gave that empty result, gaps of 600, 1000, 1500 and 3000 ms gave a normal scan (the dropped scan lasts 481 ms). esp-radio 1.0.0-rc.0 has no public scan stop (`esp_wifi_scan_stop` exists in `esp-wifi-sys`, but `esp_radio::sys` is `pub(crate)`). (6) Heap (sampled every 5 ms, read back with `/debug/stats` over the AP): free 82,376 B in AP-only with one client, 80,772 B in AP+STA idle (-1,604 B), the scan itself -192 B (80,580 B); lowest `min_free` over the whole probe 77,024 to 77,124 B, against 78,728 B at boot before the probe (the dip is 1.7 KB under the boot low-water mark, 5.4 KB under the free heap at the start of the probe); free 78,712 B at the end, back in AP-only with the client. Still **unverified, L3 (0.3)**: real scan duration, the phone and station-link effect, ping loss, keep-alive and WebSocket survival, heap on silicon | `/tmp` probe logs (not kept); `firmware/esp32/src/probe.rs` on `ui-probe-fw`; `esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3480,3744-3790`, `scan.rs:206-222` | verified (L2) / L3 pending |
| F20 | Scan results carry the SSID as bytes up to 32, the RSSI as `i8` and an `Option<AuthenticationMethod>`. SSIDs are untrusted: any bytes, any encoding | `scan.rs:115-140` | verified (source) |
| F21 | The AP address is 192.168.4.1. The AP SSID is the hostname. Default password `openevse` | `firmware/esp32/src/net.rs:45`; `m1-firmware-integration` spec `network` | verified (code, spec) |
| F22 | The installer token must live in memory only, never in Web Storage, IndexedDB or a cookie. The login shows the host when it is an extra name | `m1-api-v1` D9, D11; tasks.md follow-up "Web UI change" | decided |
| F23 | The console view polls `GET /api/v1/console` every 1 s and holds no WebSocket slot. It is owned by `m1-debug-console` task 6.1 | `m1-debug-console` proposal and design (option A) | decided (owner Q3 below) |
| F24 | Svelte 5 + Vite produce a deterministic, small bundle with no inline script; `css: 'injected'` puts the component CSS in the JS; the output runs under `script-src 'self'`. **Probe 0.1 (2026-12-14, node 24.22.1, svelte 5.61.0, vite 8.4.3, @sveltejs/vite-plugin-svelte 7.3.3):** hello world (one rune component, tokens.css, D11 loader with en/fr JSON, WebSocket) = `index.html` 311 B raw / **237 B** gzip -9, `app.js` 38,005 B raw / **15,027 B** gzip -9 (plus `style.css` 224 B / 194 B, see below); whole output 15,316 B gzip -9. Slice (hello + range slider + segmented control + bottom-sheet `<dialog>`): `app.js` 52.9 KB raw / **20,645 B** gzip -9, so about +5.6 KB gzip for three small components. Rebuilds byte-identical (sha256 of all outputs) after `rm -rf dist`, after touching sources, from another directory path, and under another `TZ`. `index.html` has one `<script type="module" crossorigin src="/app.js">`, no inline script, no `on*=` attribute; no `eval`/`new Function` in `app.js`. **Pass.** Two deviations: (1) `css: 'injected'` covers component `<style>` only; a plain `import './tokens.css'` is still emitted as a separate `style.css` (`<link>`), so the build has 3 assets unless the tokens go in a `:global` block or are injected another way. (2) Vite 8 wants `build.rollupOptions.output.codeSplitting: false` (`inlineDynamicImports` warns as deprecated); with it the two locale JSON files are inlined in `app.js` and the loader still works | probe 0.1 (scratch directory, not kept) | **verified (probe 0.1)** |
| F25 | CSP: `connect-src` falls back to `default-src`. Leaving both unset does not restrict `ws:`. `script-src 'self'` blocks inline and injected scripts. Style injection (CSSOM, `<style>`) is governed by `style-src` only. **Probe 0.1** (playwright 1.66.0: Chromium 160.0.8195.19, Firefox 162.0, WebKit 27.2 = the WPE headless build, not Safari) served the hello page with exactly A9 and a same-port WebSocket echo server: **no `securitypolicyviolation` event and no console error in all three; WebSocket opened and echoed; the injected component CSS applied (`min-height: 44px`)**; a script node injected at runtime did not run. Controls: A9 + `connect-src 'none'` blocks the WebSocket (violation `connect-src`) in all three, so the WebSocket pass is not vacuous; A9 + `style-src 'self'` and A9 + `default-src 'self'` both block the injected `<style>` (violation `style-src-elem`, CSS lost) in all three. **Pass.** Consequence for A9: adding any `default-src` or `style-src` later breaks the injected CSS | none | **verified (probe 0.1)** |
| F26 | `Intl.NumberFormat`, `Intl.DateTimeFormat`, `Intl.PluralRules`, `matchMedia('(prefers-color-scheme)')`, `prefers-reduced-motion` and `visibilitychange` are available in current Chrome, Firefox and Safari. **Probe 0.1**, same three engines: `Intl.NumberFormat('fr')` gives `1 234 567,5` (narrow no-break space), `en` gives `1,234,567.5`; `Intl.DateTimeFormat` UTC `fr` `1 janv. 1970, 00:00`, `en` `Jan 1, 1970, 12:00 AM`; `PluralRules` `en` 1 = one, 2 = other; **`fr` 0 = one, 1 = one, 2 = other** (so `fr` renders "0 fichier", the `<key>.one` text must read right for 0); the D11 `<key>.one`/`.other` lookup rendered `1 fichier / 1 234 fichiers`. `matchMedia('(prefers-color-scheme: dark)')` matched the emulated scheme at load and its `change` listener fired on `emulateMedia` in all three; `prefers-reduced-motion: reduce` read true when emulated. `visibilitychange`: the `<svelte:document onvisibilitychange>` handler ran and read `document.visibilityState` in all three, **but headless Playwright cannot truly hide a page** (`bringToFront` fired no event), so the test dispatched a synthetic event with an overridden `visibilityState`: the handler is proven, the browsers' real firing is not (L3 on a phone). **Pass, with that one limit** | MDN baseline | **verified (probe 0.1), visibilitychange firing on a real hide: L3** |
| F27 | OpenAPI `components.examples` hold states, and `api/check.sh` validates samples against the schemas (Redocly + Python jsonschema) | `api/check.sh:1-20`; `api/openapi.yaml` examples `StateCharging`… | verified |

## Context

- See proposal.md (Why). Inputs:
  - the owner-approved Direction B rules (2026-12-14), restated as requirements in `specs/web-ui`. The `.local/` mockup is a visual reference only;
  - the plan M1 item 8 decisions (Svelte 5, mobile first, under 100 KB gzip, FR/EN JSON, themes, sections, embedded gzip);
  - spec §5, §11 and §13.4.
- UI handoffs from the other changes, all folded in here:
  - `m1-api-v1` tasks follow-up (token in memory, host on the login form, `ws:`/`wss:`, countdowns, refused claim, AP obligations, `recovery_required`, commissioning warning, `saved: false`, extra host names editor);
  - `m1-firmware-integration` tasks follow-up (the bundle, the scan endpoint, AP obligations);
  - `m1-ota` D2 ("What the UI and HA show");
  - `m1-config` follow-up (commissioning warning);
  - `m1-debug-console` 6.1, which keeps ownership of the console view.

## Goals / Non-Goals

**Goals:** the UI is a pure view of the latest state, and every command goes back through the API. The UI never makes an unsafe claim: no stale value shown as live, no fallback current, no claimed success before a state confirms it. The UI and the firmware update together in one image. Every behaviour is testable at L1 against a fake API made from the contract.

**Non-Goals:** client-side charging logic, client-side caps, offline mode, service workers, PWA install, push notifications, any client storage of secrets, charts.

## Decisions

### D1. Source, build and assets
- The source is in `web-ui/`: Svelte 5 with runes, Vite and TypeScript. Runtime dependency: `svelte` only. No router, i18n, state or CSS library: a hash router (`#/charge`, `#/settings/wifi`, …), a small i18n module and component CSS on design tokens.
- The build writes **two assets** into `firmware/esp32/ui/`:
  - `index.html`: the shell, with `<link rel="icon" href="data:,">` so the browser makes no favicon request;
  - `app.js`: one ES module, with the CSS injected (`css: 'injected'`).
  - No hashed names, no long `max-age`: a reload costs two 304s. This rejects the D12 handoff: hashed names buy nothing at two assets.
  - **Why two:** the AP has 2 connection tasks and resets a third connection (F3, F5). Shell, then script, then GETs, then the WebSocket stay within 2 connections.
- The built assets are **committed**. `build.rs` stays Node-free, and the firmware build and OTA keep UI and firmware as one coherent pair. The CI job `ui` checks:
  - that a clean `npm ci && npm run build` reproduces the committed files byte for byte;
  - the lint, the tests and the size gate (D13).
- Rejected:
  - building the UI inside `firmware/esp32/build.sh`: it puts Node in every firmware build and in the L2 image;
  - a single inline-everything `index.html`: it needs `script-src 'unsafe-inline'` (D15);
  - a UI copy in the FS partition: plan fallback, deferred to the M3 size decision.

### D2. Data flow and resync (owner decision 1)
- **Boot:**
  1. `GET /api/v1/state` loads the data tree and the first render happens;
  2. `GET /api/v1/info` reads the identity once (versions, `build`, hostname);
  3. the UI opens `ws(s)://<page host>/api/v1/events`.
  The steps run in sequence, so the AP's 2 connections are enough.
- **View model:** the UI keeps one `latest` state (the last received) and its local receive time.
  - Every WebSocket state replaces it whole, with `resync` true or not. The GET result is applied only if no stream state has arrived yet, so a reordered GET never overwrites a newer state.
  - **Events are not used for display** (YAGNI). A state carries everything the screens need, and states are display snapshots (`m1-api-v1` D7). Seq gaps and dropped events therefore need no client handling: the next state (≤ 1000 ms, F6) repairs the view.
- **Silence:** the server sends a state at least every **5 s** (API addition A7, was 30 s). The UI marks the browser ↔ Nova link **lost** after **12 s** without any message (2 keepalives plus margin), or at once on `close`/`error`. It then closes the socket.
- **Reconnect:** at once, then 1, 2, 4, 8 s and every 10 s after that, with ±20 % jitter. An immediate attempt also follows `visibilitychange` → visible and the `online` event. There is no HTTP polling. The stream's first state is the resync, and nothing else is fetched except:
  - one `GET /api/v1/info` after each reconnect. If `build` differs from the one the page loaded with, the page reloads itself (`location.reload()`), so the UI always matches the firmware after an OTA or a rollback.
  - The installer token survives a reconnect in memory. A Nova restart invalidates it, and the next installer call gets 401 and returns to the PIN screen.
- **Hidden tab:** after 60 s hidden, the UI closes its stream to free a slot (3 slots shared with HA, F3) and reopens it when visible again. Mobile browsers freeze background tabs. Without this, a dead tab holds a slot until the server's write deadline cuts it.
- **Refused stream** (503 `too_many_clients`): the view stays at the GET state, greyed. A message names the cause: too many open pages or devices, or, through the AP, another page. A retry follows on the backoff. The UI does not fall back to polling.
- Section resources (installer `limits` and `system`, `info.network`) are read once when the section opens, with a manual "Refresh". They are configuration and diagnostics, not the live tree. Owner question Q4.
- Rejected:
  - HTTP polling as a fallback (owner decision);
  - event-driven partial updates (more states to reconcile, no benefit over full states);
  - a 30 s silence bound (a dead Nova would show as live for 30–40 s);
  - a new `keepalive` message type (a state every 5 s costs about 1.6 KB per client each 5 s and also refreshes the ages).

### D3. Health layers and what each shows (owner decision 2)
Derived in this order. The first match wins for the banner. Values follow the column.

| Layer | Condition | Banner (level, symbol) | Values | Commands |
|---|---|---|---|---|
| Browser ↔ Nova | no stream and no state received ≤ 12 s ago (D2) | fault "No connection to the charger. Reconnecting…" + attempt countdown | greyed, with "as of hh:mm:ss" (local receive time) | all disabled |
| Nova internal | `status.kind == unknown` while `link == up` (core 1 stalled, `m1-api-v1` D1) | fault "Nova is not updating charger data" | measurements hidden ("—"), settings shown | all disabled |
| Nova ↔ controller | `link` ∈ {`down`, `unsupported`} | fault "Charging controller not responding" / "Controller not supported". Says that Nova can neither measure nor control charging. **No current figure** | measurements greyed with their age (`age_ms`), or "—" if never observed. Allowed maximum shown as "—" (amber block) | all disabled (owner Q2) |
| Starting | `link == syncing` | info "Connecting to the controller…" | hidden | disabled |
| Charger | otherwise | per `status`, `closed_gates`, `binding`, `warnings` (D5) | live unless a measurement is `stale` (then greyed with its age) | per D5 |

- The two link failures read differently in wording, symbol and placement. Browser ↔ Nova is a full-width strip that names the browser connection. Nova ↔ controller is a fault card in the status area that names the controller.
- A `stale` measurement is greyed and dashed with its age, and never enters a "live" figure such as the kW estimate.
- No "updated 1 s ago" text anywhere (Direction B rule 2). Ages appear only on greyed values.

### D4. Commands: pending, confirmation, errors
- One request in flight per control. The control shows "in progress…" until confirmation, failure or timeout.
- **Confirmation** comes only from a later state:

  | Command | Confirmed when |
  |---|---|
  | mode | `mode` = asked and `settings_rev` ≥ the returned rev |
  | permanent limit | `limits.permanent_ma` = asked and `settings_rev` ≥ rev |
  | temporary limit | `limits.temporary.limit_ma` = asked and rev |
  | clear temporary | `limits.temporary == null` and rev |
  | pause | `requested.kind == pause` |
  | resume | `requested.kind == run` or `paused_by == resuming` |

  A rev is valid only on the connection it came from: a reconnect clears every pending command, and the view simply shows the new state. No confirmation within 5 s → "Not confirmed yet; the screen shows the charger's current state". No retry.
- **Errors** (`m1-api-v1` D4):

  | Error | Display |
  |---|---|
  | 409 `too_soon` | countdown from `retry_after_s` |
  | 409 `gate_closed` | the named gates |
  | 409 `mode_off` | "Switch back to Normal first" |
  | 409 `clock_not_set` | explains the clock |
  | 422 | the bounds, and the draft resets to the state value |
  | 503 `busy` | "Busy, try again". Manual retry allowed: nothing was applied |
  | 504 `outcome_unknown`, or a network error after the request was sent | "Outcome unknown; check the state below" |
  | 403 `origin_rejected` | the extra-host-name hint |
  | 401 (installer) | the PIN screen |
  | 429 | lockout countdown |

  After a 504 or a network error, the retry control stays disabled until a state received after the error. **The UI never re-sends a command on its own.**
- **Drafts:** the limit slider and the forms edit a local draft. Incoming states update the displayed values and the track marks, never the draft. If the range shrinks below the draft (a new installer maximum), the draft is clamped and a notice says so. The server validates anyway.

### D5. Charge screen rules (Direction B)
- **Allowed maximum** = `limits.permitted_ma` in every state, including unplugged (rule 1). It is never `installer_max_ma`. Block colour:
  - lime only when nominal;
  - neutral in mode Off and in a fault;
  - amber when the controller link is lost (shown as "—") and, in M2, under load shedding.
- **Banner**: one strip with the most severe item and "+N". Levels: info (blue, ⓘ), success (✓), warning (amber, ▲), fault (red, ⨯). "Ready" and "target reached" are not warnings. The strip shows the binding constraint first (`binding`); "Details" lists every cap from `limits.caps` with its value, plus the closed gates.
- **Mode ≠ state**: the mode selector always shows `mode`. A fault is a status, never a mode. The selector is a segmented control sized for 4 modes (Normal, Off now; Solar, Scheduled later).
- **Main button**, from `mode`, `status.kind`, `paused_by`, `requested`:

  | Situation | Action |
  |---|---|
  | mode `off` | "Switch back to Normal" (mode normal) |
  | `requested.kind == run` and a vehicle is connected | "Pause" |
  | paused by `user_pause` or `external` | "Resume" |
  | paused by `min_off_time` or `gate` with `resume_in_ms` | countdown "Resumes in m:ss", action "Stay paused" (Pause) |
  | paused by `gate` without a countdown, `disabled`, `fault`, unplugged and nothing to do | hidden, with the reason shown |
  | health layer ≠ Charger | disabled |

  Never a clickable "—".
- **Fact tiles:** session energy (`session_energy_wh`, kept after a stop or a fault, rule 8), "Charging time" (`charge_time_s`), measured current, the "≈ kW" estimate (current × `voltage_mv`, marked as an estimate). A label follows its meaning: "Charging time" vs "Resumes in". Between readings, the charging time counts up locally once a second, only while `status.kind == charging` and the reading is not stale. The next reading corrects it.
- **Durations**: one format everywhere: `m:ss` below 1 h, `h:mm:ss` from 1 h. Times of day use `Intl.DateTimeFormat` in the UI language.
- **Limit control** (sheet on phone, side column on desktop):
  - the draft value with − / + buttons (1 A steps) and a slider in whole amperes, from 6 A to `installer_max_ma` (F15);
  - the track marks the allowed maximum and the installation maximum (rule 6);
  - Permanent or Temporary (a duration list). Temporary is disabled with an explanation while `clock.state == unset`;
  - "Clear temporary limit" when one is active;
  - a disabled "Session limit" tab labelled "Planned".
- **Details**: a panel on desktop, a bottom sheet on phone, never an `alert()`. It shows the chosen limit, the allowed maximum and the list of caps, the measured current, the voltage, the session energy and charging time, the vehicle presence, the fault code, and for each value its source and age.
- **Fixed screen**: the Charge screen never scrolls on phones from 360×640 to 430×932, nor on desktop from 1280×720, in FR and EN, in every status, with every warning active. Between 900 and 1279 px wide it may scroll (mockup v3 measurement). Under pressure the layout drops lines in a fixed order (the explanation line, then the requested/allowed pair). The banner collapses to one line plus "+N".

### D6. Navigation, Settings, installer session
- Phone: tab bar Charge · History · Settings. Desktop (≥ 900 px): sidebar. History is a "Planned" placeholder (owner decision 3).
- Settings sections:
  - Wi-Fi (D10);
  - Status: live parts from the state (link, clock, temperature, lifetime energy, warnings); static parts from `info` (Nova version and build, controller firmware, hostname, device id, network);
  - Installer 🔒: limits, system with the extra host names editor, AP password, PIN change, restart, factory reset, firmware update;
  - Developer: the console view from `m1-debug-console` 6.1, which this change hosts but does not build, plus `info.flash_erases` and the build. Reading is open; the installer controls are locked (owner Q6);
  - placeholders MQTT, Home Assistant, Load shedding, Solar: a title, one "Planned for a later version" line, no controls and no fake data.
- Installer session:
  - PIN form with the host shown when it is an extra name (F22);
  - 429 shows a lockout countdown;
  - `recovery_required` explains the USB erase;
  - the token is kept in a module variable only, never in storage or the URL;
  - expiry: the idle bound of 600 s is not tracked client-side. The next 401 returns to the PIN form with "Session ended";
  - a "Lock" button calls logout and drops the token;
  - `saved: false` after a limits PUT shows "applied, not saved yet".
- Warnings are discrete badges that open the detail. `ap_password_default` offers the AP password change. `last_update_failed` says the previous version is running.

### D7. First-run setup over the access point
- Entered when `installer.pin_status == unclaimed`. A claimed but uncommissioned unit shows "Commission" (installer login, then step 3). Steps (owner decision 3):
  1. Welcome: what will happen, and the AP name.
  2. Create the PIN: `POST /auth/pin`, then `POST /auth/login` with the same PIN (token in memory). Any refused claim (409 `pin_already_set`, or 401 with `pin_status` claimed) is shown as a possible takeover with the USB erase instructions (`m1-api-v1` D12). Then, skippable: change the AP password (`PUT /installer/ap-password`, at the next restart), with no security advice (owner 2026-12-10).
  3. Installer maximum: `PUT /installer/limits`, sent only after an explicit confirmation. Before it, a warning: "a vehicle plugged in starts charging about 60 s after you set this". The warning is emphasised when `vehicle_connected == true`. The controller maximum (`controller_max_ma`) is shown as the hardware bound.
  4. Wi-Fi: scan list or manual SSID, plus password. Then `GET /installer/system` and `PUT /installer/system` with the other fields unchanged.
  5. Confirmation, shown **before** the restart: the new address `http://<hostname>.local`, and what to do if it does not answer (the AP `<hostname>` comes back 60 s after a failed join, with the AP password in force). Then "Restart now" sends `POST /installer/restart`.
- The steps are idempotent and resumable: each reads the state first, so a reload or a reconnect lands on the first unfinished step.

### D8. Firmware update page (`m1-ota` D2)
- File picker. The descriptor (project, version) is read in the browser from bytes 32–288. The PIN field is the step-up.
- A non-Nova image opens a dialog. It shows `controller_max_ma` next to `installer_max_ma` and says three things: the other firmware takes over, Nova's settings are not kept, and no vehicle may be connected. Confirming sends `?confirm=foreign-image`.
- **The UI closes its own stream before the upload and reopens it after** (F4). Progress is the upload's own `XMLHttpRequest.upload` progress, not `firmware_update`. Then 202 → "Restarting" → the D2 reconnect. After reconnect, `info` shows the new version, or the old one plus the warning `last_update_failed` if a rollback happened. There is no polling loop.

### D9. API additions and how they are specified
| # | Addition | Source in the firmware | Size |
|---|---|---|---|
| A1 | `measurements.charge_time_s`: `Measurement \| null` | link `elapsed_s` (`$GS`), stale like `status` | about 81 B worst |
| A2 | `measurements.lifetime_energy_wh`: `Measurement \| null` | link `energy.total_wh` (`$GU`) | about 86 B |
| A3 | `vehicle_connected`: `boolean \| null` | F14 rule on the link's state and vflags, null when unknown | about 26 B |
| A4 | `limits.caps`: `{comms_loss, cable, controller_max, installer, user}`, each `integer \| null` (the value that entered the minimum, null when absent) | `Resolution::caps` (F13), carried in `ChargerState` | about 122 B |
| A5 | `info.controller`: `{firmware, rapi} \| null` | link `version` (`$GV`) | ≤ 90 B |
| A6 | `info.network`: `{station: {ssid, ipv4, rssi_dbm} \| null, access_point: {ssid, clients} \| null}` | `wifi` task and stacks | ≤ 300 B |
| A7 | WebSocket keepalive: a state at least every 5000 ms (`STATE_MAX_INTERVAL_MS` 30000 → 5000) | `crates/api/src/ws.rs` | — |
| A8 | `POST /api/v1/installer/wifi-scan` `{}` → 200 `{networks: [{ssid, rssi_dbm, open}]}`; 503 `busy`, 503 `scan_failed` (new code) | D10 | ≤ 1,600 B reply |
| A9 | UI `Content-Security-Policy`: `script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'` | `api::ui` constant | — |

- None adds RAPI traffic or changes a control decision. `STATE_BUF` grows to 1,920 B (worst case about 1,870 B, asserted by the existing worst-case test). The extra heap per concurrent reply is about 320 B; task 3.5 measures it against F9.
- A4 carries the resolver's values, stale-safe ones included. The UI therefore never recomputes caps. Invariant: the minimum of the non-null caps equals `permitted_ma`.
- **How the deltas are written.** `local-api`, `network` and `http-server` are in flight (`m1-api-v1`, `m1-firmware-integration`), not in `openspec/specs/`.
  - **Chosen:** ADDED-only deltas on those capability paths, with requirement names that are new. They are additive by construction (`m1-api-v1` D5: v1 only grows). They archive cleanly in either order, and leave the API contract where HA (M3) will look for it. A7 does not contradict "at least every 30 s": it tightens it.
  - Rejected: editing `m1-api-v1`'s spec in place. That change is 29/30 done, and the new requirements would have no tasks there.
  - Rejected: putting the API requirements under `web-ui` as `m1-ota` did with `firmware-update`. The scan and the new state fields are API contract for every client, not UI behaviour.

### D10. Wi-Fi scan
- `POST /api/v1/installer/wifi-scan`, installer session, POST because it acts on the radio. The handler sends one request to the `wifi` task over a depth-1 channel with a one-shot reply (`m1-firmware-integration` D10 plan). The task, which owns the controller (F18), runs it as follows:
  - **refuses at once** with 503 `busy` while a scan or a station connect attempt runs. Nothing waits, so the AP's only free connection is not held (F3);
  - in AP-only mode, switches to AP+STA with the station idle, scans, then restores the mode the policy asks for. If probe 0.3 shows the switch drops AP clients, fresh units start in AP+STA with an idle station instead (policy change, task 3.3);
  - scans with the default active scan, hidden networks off and `max(24)`, bounded at 5 s. On timeout or driver error the answer is 503 `scan_failed`, and the scan is stopped before the next one can start (probe 0.2);
  - never stores anything, never starts a connect, never changes the policy's retry timers.
- **Untrusted SSIDs:** the reply drops hidden networks and SSIDs that are not valid UTF-8 or contain a control character. It removes duplicates by SSID, keeping the strongest, sorts by RSSI and keeps at most 12. So the worst case fits 1,600 B without `\u` escapes. `open` = no authentication. The UI renders SSIDs as text only, never as HTML, and the manual SSID field covers the networks the list drops.
- Failure behaviour: a scan can delay the station or AP traffic by the scan time (about 0.3–1 s, unverified). It never touches RAPI or control (core 1). Probe 0.3 records the effect on a phone associated to the AP, on an open WebSocket, and on a connected station.

### D11. i18n
- One file per locale: `web-ui/src/locales/en.json` and `fr.json`, UTF-8. The format:

  ```json
  {
    "$meta": {"locale": "fr", "keys": 1},
    "charge.status.charging": "En charge",
    "charge.resumes_in": "Reprise dans {duration}",
    "unit.amps": "{value} A"
  }
  ```

  - flat dotted keys;
  - string values only, with `{name}` placeholders;
  - plurals as `<key>.one` / `<key>.other`, chosen with `Intl.PluralRules`;
  - `$meta.keys` is the key-schema version.
- Every user-visible text comes from a key: a lint walks the Svelte AST and fails on a literal text node or text attribute (`title`, `aria-label`, `placeholder`, `alt`). Units and numbers go through `Intl.NumberFormat`.
- Language: an explicit choice stored in `localStorage` (`nova.lang`, not a secret), else `navigator.language` starting with `fr`, else `en`.
- Loader: `loadLocale(code)` returns a bundled locale in v1. A later language pack (plan: fetched from the repository at the build's commit) goes through the same call and is accepted only if:
  - it is a JSON object of strings ≤ 64 KB;
  - its `$meta.keys` matches the bundled one.
  A missing key falls back to English, then to the key itself. A pack is rendered as text only. The size check, the schema check and the fallback are in v1, because they are the contract; the fetch is not.

### D12. Themes, tokens, accessibility
- CSS custom properties in one `tokens.css`, with a light set and a dark set. Every text-on-colour pair has a token per theme (`--amber`/`--amberink`, `--red`/`--redink`…), never a fixed hex in a component. Theme choice: auto (`prefers-color-scheme`), light or dark, stored in `localStorage` (`nova.theme`).
- WCAG 2.2 AA in both themes:
  - an L1 script computes the contrast of every declared text/background token pair: ≥ 4.5:1 for text, ≥ 3:1 for large text and UI graphics;
  - L1 component tests run axe-core rules (names, roles, labels);
  - status never relies on colour alone: every level has a symbol and words;
  - targets are ≥ 44 px;
  - keyboard: focus visible, Esc closes sheets, focus is trapped in sheets and returned on close;
  - `aria-live="polite"` only on status and banner changes, not on numbers that change every second;
  - `prefers-reduced-motion`: no animation, a static energy-flow mark.
- No web font, no bitmap, inline SVG icons.

### D13. Size gates
- UI: the sum of the gzip sizes of `firmware/esp32/ui/*`, measured with the firmware's own compressor, is **≤ 102,400 B (hard, owner)**. The target is ≤ 80 KB (plan estimate 60–80 KB). Checked in two places:
  - the `ui` CI job (zlib level 9, early feedback);
  - `build.rs` (exact, from the embedded table), which fails the firmware build above the gate.
- Firmware: the 1,074,560 B gate for every kind is unchanged by this change.
  - Release esp32 has 125,760 B of headroom (F2): a 100 KB UI and about 10 KB of code fit.
  - **Probe 0.4 measured (L1, tree ffde29e, `build.sh`, one incompressible file `ui/dummy.txt` of 102,400 B, 102,448 B once gzipped by the firmware's own compressor; not committed):**

    | image | without | with the dummy | change | gate | headroom with |
    |---|---|---|---|---|---|
    | `release esp32` | 949,056 B | 1,051,472 B | +102,416 B | 1,074,560 B | 23,088 B (passes) |
    | `test esp32s3` | 1,003,168 B | 1,103,104 B | +99,936 B | 1,074,560 B | -28,544 B (**`build.sh` refuses it**) |

    - Q1 in numbers: a 100 KB UI fits `release esp32` with 23,088 B left, which is about 13 KB once the roughly 10 KB of UI code is added, a little under the 15 KB expected below. `test esp32s3` starts at 71,392 B of headroom (272 B below the 71,664 B above) and does not fit a UI over about 71 KB gzip (and no UI code at that size), so the "about 60 KB" estimate is confirmed as a safe bound. The two deltas differ by 2.5 KB for the same file; not investigated.
  - **`test esp32s3` has 71,664 B and does not fit a UI over about 60 KB** (probe 0.4 measures it). Owner question Q1.
  - Recommended answer: test and emu kinds, which are never shipped and never carry TLS, are gated at 1,474,560 B, and release kinds stay at 1,074,560 B.
  - Rejected: a stub UI in test images, because then L2 would not test the shipped UI.
- After this change the release image is expected at about 1,055,000–1,060,000 B, leaving about 15 KB for M2/M3. The M3 decision recorded in `m1-firmware-integration` D14 (move the UI to the FS on 4 MB, or raise the bound) becomes due at M2.

### D14. Test levels
- **L1, host:** Vitest with `@testing-library/svelte` (jsdom) against a **fake API**:
  - its fixtures are the OpenAPI examples, extracted by a script, plus derived variants;
  - every fixture is validated with `api/check.sh` as samples, so the fake cannot drift from the contract;
  - it fakes `fetch` and `WebSocket`, including silence, close, 503 `too_many_clients`, 504, network errors, link down and stalled.
  
  Playwright, on the Vite preview against the same fake, runs the no-scroll matrix (D5) in Chromium, Firefox and WebKit, the CSP check and the theme/axe checks. Each spec scenario has one test named after it. Rust additions keep the host suite (`cargo test`) and the worst-case buffer tests.
- **L2, esp-emu:**
  - pytest on the `test esp32s3` image for A1–A9: the fields, the keepalive interval, the scan (it returns the emulator's AP), `busy` during a connect attempt, the CSP header, the asset sizes;
  - a Playwright (Python) smoke against the emulated unit: load, live state, pause round trip, Nova restart → "No connection" → reconnect, RAPI link cut → controller fault, both distinct.
- **L3, owner, 4 MB board:**
  - first run on a phone over the AP, including the scan and the AP-client effect;
  - page load and update through the AP;
  - link loss with a real controller;
  - phone sleep and wake;
  - Safari iOS and Chrome Android in both themes;
  - free heap with the UI open (F9);
  - the image size.

### D15. Content Security Policy
- A9 adds `script-src 'self'; object-src 'none'; base-uri 'none'` to `frame-ancestors 'none'`. It sets no `default-src` and no `connect-src`, so the event stream (`ws:`/`wss:`, any port behind a proxy) is never blocked (F25), and no `style-src`, so the injected CSS works.
- Why: SSIDs from a scan, extra host names, console lines and future language packs are hostile strings. Svelte escapes text, and the CSP makes an escaping slip non-executable.
- The cost is about 80 B per UI response. Probe 0.1 confirms that the build runs under it.

## Failure modes (command paths)

Steps that act, from the UI. The server-side guarantees are those of `m1-api-v1` D3/D4 and `m1-ota`. This table covers what the UI does and why the result is safe.

| Step | Error answer | Nova power cut or restart mid-request | Restart requested elsewhere | Concurrent client | Client gone (tab closed, phone asleep) | Stale or reordered input |
|---|---|---|---|---|---|---|
| Mode, pause, resume, limits (user) | D4 mapping. Nothing is re-sent | request lost or 504; the reconnect state shows the truth; no retry (I3) | stream closes → offline; pending cleared on reconnect | the state shows the other client's value; pending times out "not confirmed" | the server applies it or drops it at its deadline (`Slots`, D4 there); nothing client-side is left | the draft is never overwritten by a state; 422 resets it; the GET never overwrites a stream state (I6) |
| Commissioning `PUT limits` | 503 `storage_error`: nothing applied; 504 `stored_apply_pending`: the applier keeps the latest value | the stored value is applied at boot by the charger | as left | the latest PUT wins (applier generations) | the PUT is applied if staged; on resume, the wizard re-reads and shows the value | the warning and the confirmation are shown before sending (I12) |
| `PUT system` (Wi-Fi) | 422 shows the field; 503 retry manual | applied at the next restart, or not stored | same | last writer wins: GET → PUT race between 2 installer sessions, accepted residual | stored or not; the re-read shows it | the PUT sends the fields read on opening; residual as above |
| AP password, restart, factory reset | per code; reset 503 `pause_not_confirmed`: nothing erased | restart and reset are the intent; the reset is safe at every prefix (`m1-config` D8) | — | a reset latch refuses others (503 `busy`) | the held tokens are dropped by the server (restart and erase proceed) | strong confirmation; `current_pin` re-asked |
| Firmware upload | refusal closes the connection; the UI shows the code or "connection reset"; the stream reopens | otadata never in doubt (`m1-ota`); a rollback shows `last_update_failed` | the restart cuts the upload; nothing is switched | one update at a time (409 `update_in_progress`) | the upload is aborted, the slot is left unswitched | foreign: explicit dialog; the vehicle check is server-side at switch time |
| Claim and login | 409/401/429 per D6/D7; refused claim → possible-takeover message | claim serialised server-side; a lost reply → the state shows `claimed` → login | — | the second claimer gets 409 → takeover message | the server counts the attempt (lease) | the PIN is never stored |
| Wi-Fi scan | 503 `busy`/`scan_failed` → "Scan again" (manual); manual entry always possible | no stored effect | — | one scan at a time | the scan completes in the `wifi` task; the reply is dropped | results are a snapshot; the user picks and types the password |

**Invariants** (each is a task with a test):
- **I1** A value is shown as live only if the latest state arrived ≤ 12 s ago and its `stale` flag is false. Otherwise it is greyed with its age, or hidden.
- **I2** While `link ≠ up`, no current figure from `limits` is shown (no `permitted_ma`, no fallback), the controller fault is shown, and every command control is disabled.
- **I3** After a 504 or a network error, the UI never re-sends that command, and its control stays disabled until a state received after the error.
- **I4** The installer token never reaches `localStorage`, `sessionStorage`, IndexedDB, a cookie or the URL.
- **I5** Every "allowed maximum" figure equals `limits.permitted_ma` of the latest state.
- **I6** A state from the boot GET never replaces a state received on the stream, and no state from a previous connection replaces one from the current connection.
- **I7** No user-visible literal text exists in a component (lint).
- **I8** Every banner level and status carries a symbol and words, never colour alone.
- **I9** No control shows success before a state confirms it.
- **I10** The commissioning PUT, restart, factory reset and upload are sent only after an explicit user confirmation in the same screen.
- **I11** Untrusted strings (SSIDs, host names, console lines, locale values) are rendered as text: no `{@html}` anywhere (lint).
- **I12** The commissioning warning is visible before the confirmation control that sends the PUT.
- **F-I1** The minimum of the non-null `limits.caps` equals `permitted_ma` (proptest, `crates/evse-core`).
- **F-I2** A scan never stores a setting, never starts a connect, and leaves the radio in the mode the policy asks for.
- **F-I3** A scan reply never holds a hidden, non-UTF-8 or control-character SSID, and holds at most 12 entries.
- **F-I4** Every WebSocket client receives a message at least every 5000 ms.
- **F-I5** `vehicle_connected` is `null` whenever the link is not up or the reading is stale.

## Risks / Trade-offs

- [Flash] A 100 KB UI leaves about 15 KB under the release gate, and the test esp32s3 image overflows → owner Q1 now; UI target 80 KB; the M3 size decision moves to M2.
- [Radio] An unverified scan effect on AP clients → probes 0.2 and 0.3 before task 3.3; manual SSID entry always available.
- [Slots] 3 long-lived slots shared by browsers, HA and uploads → the hidden-tab release (60 s), a "too many clients" message, the upload closes its own stream.
- [Heap] `STATE_BUF` +320 B per concurrent reply and frame → measured at L2 (task 3.5) and L3 (F9).
- [Browsers] iOS Safari background freeze, CSP and `Intl` support → probe 0.1, the L3 phone checks.
- [Poisoned UI over plain HTTP] (`m1-api-v1` D9 residual) is unchanged. The help text on clearing site data and the host on the login form are kept.
- [Polling exception] The console view polls (`m1-debug-console`) → owner Q3.

## Migration Plan

No data migration. The first OTA carrying this change replaces the placeholder page. A rollback restores the previous image with its own UI: the pair stays coherent.

## Owner questions

- **Q1. Size gate for non-shipped images.** `test esp32s3` has 71,664 B of headroom; a 100 KB UI does not fit. Recommended: gate the `test`/`emu` kinds at 1,474,560 B and keep 1,074,560 B for `release`. Alternative: cap the UI at about 60 KB.
- **Q2. Commands while the controller link is lost.** Applied as decided: all commands disabled. The API still accepts and stores Off, Pause and limits, applied when the link returns. Should "Off" stay enabled, labelled "applies when the controller answers"? Default: no.
- **Q3. Console polling** (`m1-debug-console`, 1 s while the view is open, to keep WebSocket slots free): accept it as the one exception to "no polling"? Default: yes.
- **Q4. Boot reads and section reads.** Boot does `GET state` (the data tree) and `GET info` (identity, needed to reload the UI after an OTA). Settings pages read their resources once on opening, with a manual Refresh. Is that OK? Default: yes.
- **Q5. Liveness.** Keepalive state every 5 s, "No connection" after 12 s of silence. OK? Default: yes.
- **Q6. Developer zone** visible to all (the console is readable on the LAN) with installer-only controls, or hidden without a session? Default: visible.
