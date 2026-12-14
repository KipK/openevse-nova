# Design

## Facts and assumptions

Each claim this design rests on, with its evidence. "unverified" claims that a decision depends on are probes in tasks group 0. Paths are relative to the repo root unless they start with `../` (workspace) or `~/.cargo/registry/…/<crate>/` (crate sources as vendored on the build machine).

| # | Claim | Evidence | Status |
|---|---|---|---|
| F1 | The firmware serves every file of `firmware/esp32/ui/` gzip (flate2 best, miniz_oxide) from the image, with `Cache-Control: no-cache`, a content `ETag`, 304 on match and `Content-Security-Policy: frame-ancestors 'none'`. Lookup is exact path, `/` = `/index.html` | `crates/api/src/ui.rs:7-10,25-34`; `firmware/esp32/src/assets.rs:58-90`; `m1-firmware-integration` design D12 | verified (code) |
| F2 | Size gate before this change: every image kind ≤ 1,074,560 B (`build.sh` default `NOVA_SIZE_GATE`). Measured on 2026-12-14: `release esp32` 948,800 B (headroom 125,760 B), `test esp32s3` 1,002,896 B (headroom 71,664 B). The spec bound is on the **release** image only (1,474,560 B with TLS, 1,074,560 B without); gating the other kinds at 1,074,560 B is a `build.sh` rule (`m1-firmware-integration` D14). The OTA slot is 0x1E0000 = 1,966,080 B, so a 1,474,560 B test image fits it | `AGENTS.md` commands table; `firmware/esp32/build.sh:18-19,66-69`; `m1-firmware-integration` spec `firmware-runtime` "The image fits the 4 MB OTA slot with headroom"; `partitions/min_spiffs.csv` app0/app1 | verified (build record, code, spec) |
| F3 | Access point: 2 HTTP connection tasks; the station has 7. At most 3 long-lived slots today (WebSocket or firmware upload; `ws::MAX_CLIENTS`, the hub's fixed slot array and the `WAKE` signals are sized by it), at most 1 of them through the AP. Keep-alive idle timeout 1 s. **Owner 2026-12-14: 4 slots, D19** | `crates/api/src/ws.rs:51-55,295-325`; `m1-firmware-integration` D12 | verified (code) |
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
| F18 | The `wifi` task is the sole owner of `WifiController`. It holds one event subscriber slot at a time, out of 4. A fresh unit runs AP-only today (D10 changes it to AP+STA with an idle station). A connect attempt is bounded by 20 s. Probe 0.2 adds: `apply_radio(ApAndStation)` returns `InvalidArguments` when no station is stored (`wifi.rs` match arm), so an idle station on a unit with no SSID needs its own configuration (the driver accepts the default one, F19). | `firmware/esp32/src/wifi.rs:1-37,59,186-197`; `crates/config/src/wifi.rs:26-30` | verified (code) |
| F19 | Probe 0.2, **L2 (esp-emu 1.5.0, `test esp32s3` image plus a throwaway scan probe, branch `ui-probe-fw` commit 10c7819 on ffde29e; blank NVS, esp-emu's station joined the AP, the probe ran 10 s later; two full runs agree)**. Emulated Wi-Fi: the 481 ms scan time is esp-emu's constant, not a radio figure. (1) `scan_async` in AP-only: `Err(WifiError::Other)` at 0 ms. (2) `set_config(AccessPointStation(StationConfig::default(), ap))`, an idle station with an empty SSID: accepted, 1 ms; the scan then returns `Ok` with the emulator AP (`myssid`, ch 1, -30 dBm, WPA2), 481 ms, twice in a row. (3) The switch AP-only to AP+STA **dropped the associated AP client**: `AccessPointStationDisconnected {reason 2}` then `AccessPointStop`, and the emulated station re-associated 505 ms later (a phone's behaviour is L3, probe 0.3). Source agrees: `set_config` calls `stop_impl` (`esp_wifi_stop`) whenever the mode changes (`esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3480`). Two `Lost event` warnings came with it (event channel capacity), and the `wifi` task saw none of these events (the blind spot of F18). (4) During a connect attempt (station set to an absent SSID, connect started by the first poll of `connect_async`, future dropped): two scans in a row returned `Err(WifiError::Other)` at 0 ms, a control scan with the same configuration and no connect returned `Ok`, a scan 3.5 s later returned `Ok`. The error is the same variant as in AP-only, so the two cannot be told apart by value. (5) Future dropped after 50 ms: no leak (free heap 80,772 B before and after 10 cycles of drop, 1.5 s, full scan; every full scan `Ok` with 1 network). But a scan started while the dropped one was still running **returns `Ok` with 0 networks at 0 ms**, not an error: gaps of 0, 100, 250 and 400 ms gave that empty result, gaps of 600, 1000, 1500 and 3000 ms gave a normal scan (the dropped scan lasts 481 ms). esp-radio 1.0.0-rc.0 has no public scan stop (`esp_wifi_scan_stop` exists in `esp-wifi-sys`, but `esp_radio::sys` is `pub(crate)`). (6) Heap (sampled every 5 ms, read back with `/debug/stats` over the AP; **emulated ESP32-S3 figures, not comparable with the classic-ESP32 F9 floor**, which only 0.3 and 10.5 measure): free 82,376 B in AP-only with one client, 80,772 B in AP+STA idle (-1,604 B), the scan itself -192 B (80,580 B); lowest `min_free` over the whole probe 77,024 to 77,124 B, against 78,728 B at boot before the probe (the dip is 1.7 KB under the boot low-water mark, 5.4 KB under the free heap at the start of the probe); free 78,712 B at the end, back in AP-only with the client. L3 results: F48. Still unverified: the idle station without an SSID, keep-alive and WebSocket survival during a scan (task 10.7) | `/tmp` probe logs (not kept); `firmware/esp32/src/probe.rs` on `ui-probe-fw`; `esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3421-3480,3744-3790`, `scan.rs:206-222` | verified (L2) / L3 pending |
| F20 | Scan results carry the SSID as bytes up to 32, the RSSI as `i8` and an `Option<AuthenticationMethod>`. SSIDs are untrusted: any bytes, any encoding | `scan.rs:115-140` | verified (source) |
| F21 | The AP address is 192.168.4.1. The AP SSID is the hostname. Default password `openevse` | `firmware/esp32/src/net.rs:45`; `m1-firmware-integration` spec `network` | verified (code, spec) |
| F22 | The installer token must live in memory only, never in Web Storage, IndexedDB or a cookie. The login shows the host when it is an extra name | `m1-api-v1` D9, D11; tasks.md follow-up "Web UI change" | decided |
| F23 | `m1-debug-console` as written (main 087d130) reads the console by polling `GET /api/v1/console?after&boot` every 1 s, so it holds no WebSocket slot; its ring, cursor and writer (D3 there) are not built yet (groups 3–6 open; the branch `console-g2` changes only groups 1–2 and the D1/D5/D6 safety text). **Owner Q3 (2026-12-14): no polling; the console streams over the WebSocket too.** This design moves the transport (D16) and lists the edits that change needs | `openspec/changes/m1-debug-console/design.md` D2–D4, tasks 3.1–6.1; `git diff main...console-g2 --stat` | decided (owner Q3) |
| F24 | Svelte 5 + Vite produce a deterministic, small bundle with no inline script; `css: 'injected'` puts the component CSS in the JS; the output runs under `script-src 'self'`. **Probe 0.1 (2026-12-14, node 24.22.1, svelte 5.61.0, vite 8.4.3, @sveltejs/vite-plugin-svelte 7.3.3):** hello world (one rune component, tokens.css, D11 loader with en/fr JSON, WebSocket) = `index.html` 311 B raw / **237 B** gzip -9, `app.js` 38,005 B raw / **15,027 B** gzip -9 (plus `style.css` 224 B / 194 B, see below); whole output 15,316 B gzip -9. Slice (hello + range slider + segmented control + bottom-sheet `<dialog>`): `app.js` 52.9 KB raw / **20,645 B** gzip -9, so about +5.6 KB gzip for three small components. Rebuilds byte-identical (sha256 of all outputs) after `rm -rf dist`, after touching sources, from another directory path, and under another `TZ`. `index.html` has one `<script type="module" crossorigin src="/app.js">`, no inline script, no `on*=` attribute; no `eval`/`new Function` in `app.js`. **Pass.** Two deviations: (1) `css: 'injected'` covers component `<style>` only; a plain `import './tokens.css'` is still emitted as a separate `style.css` (`<link>`), so the build has 3 assets unless the tokens go in a `:global` block or are injected another way. (2) Vite 8 wants `build.rollupOptions.output.codeSplitting: false` (`inlineDynamicImports` warns as deprecated); with it the two locale JSON files are inlined in `app.js` and the loader still works | probe 0.1 (scratch directory, not kept) | **verified (probe 0.1)** |
| F25 | CSP: `connect-src` falls back to `default-src`. Leaving both unset does not restrict `ws:`. `script-src 'self'` blocks inline and injected scripts. Style injection (CSSOM, `<style>`) is governed by `style-src` only. **Probe 0.1** (playwright 1.66.0: Chromium 160.0.8195.19, Firefox 162.0, WebKit 27.2 = the WPE headless build, not Safari) served the hello page with exactly A9 and a same-port WebSocket echo server: **no `securitypolicyviolation` event and no console error in all three; WebSocket opened and echoed; the injected component CSS applied (`min-height: 44px`)**; a script node injected at runtime did not run. Controls: A9 + `connect-src 'none'` blocks the WebSocket (violation `connect-src`) in all three, so the WebSocket pass is not vacuous; A9 + `style-src 'self'` and A9 + `default-src 'self'` both block the injected `<style>` (violation `style-src-elem`, CSS lost) in all three. **Pass.** Consequence for A9: adding any `default-src` or `style-src` later breaks the injected CSS | none | **verified (probe 0.1)** |
| F26 | `Intl.NumberFormat`, `Intl.DateTimeFormat`, `Intl.PluralRules`, `matchMedia('(prefers-color-scheme)')`, `prefers-reduced-motion` and `visibilitychange` are available in current Chrome, Firefox and Safari. **Probe 0.1**, same three engines: `Intl.NumberFormat('fr')` gives `1 234 567,5` (narrow no-break space), `en` gives `1,234,567.5`; `Intl.DateTimeFormat` UTC `fr` `1 janv. 1970, 00:00`, `en` `Jan 1, 1970, 12:00 AM`; `PluralRules` `en` 1 = one, 2 = other; **`fr` 0 = one, 1 = one, 2 = other** (so `fr` renders "0 fichier", the `<key>.one` text must read right for 0); the D11 `<key>.one`/`.other` lookup rendered `1 fichier / 1 234 fichiers`. `matchMedia('(prefers-color-scheme: dark)')` matched the emulated scheme at load and its `change` listener fired on `emulateMedia` in all three; `prefers-reduced-motion: reduce` read true when emulated. `visibilitychange`: the `<svelte:document onvisibilitychange>` handler ran and read `document.visibilityState` in all three, **but headless Playwright cannot truly hide a page** (`bringToFront` fired no event), so the test dispatched a synthetic event with an overridden `visibilityState`: the handler is proven, the browsers' real firing is not (L3 on a phone). **Pass, with that one limit** | MDN baseline | **verified (probe 0.1), visibilitychange firing on a real hide: L3** |
| F27 | OpenAPI `components.examples` hold states, and `api/check.sh` validates samples against the schemas (Redocly + Python jsonschema) | `api/check.sh:1-20`; `api/openapi.yaml` examples `StateCharging`… | verified |
| F28 | The UI assets are gzipped by `firmware/esp32/build.rs` in Rust (`flate2` 1.1.10, `rust_backend`, `Compression::best()`), with a zero mtime, sorted paths, and an ETag hashed from the gzip bytes. No Node in the firmware build | `firmware/esp32/build.rs:36-76`; `firmware/esp32/Cargo.toml:136-137` | verified (code) |
| F29 | The `zopfli` crate 0.8.4 (pure Rust, Apache-2.0) writes standard gzip: `zopfli::compress(Options, Format::Gzip, …)` or `GzipEncoder`, header with MTIME 0, XFL 2; default 15 iterations; `rust-version` 1.88 (host toolchain 1.100.1, `esp` 1.100.0). **Measured (probe 0.9, L1, tree 0adddcc + scratch `build.rs`, `firmware/esp32/build.sh release esp32`, toolchain `esp` 1.100.0, private target dir; input a Svelte 5.59.2 runtime bundle, esbuild-minified ES module `svelte` + `svelte/store` + `svelte/transition` + `svelte/motion`, 59,430 B raw):** gzip 21,205 B with zopfli (default options, `Format::Gzip`) against 21,938 B with `flate2` `Compression::best()`: **−733 B, 3.34 %**; two more Svelte app bundles give 4.35 % (76,968 B raw: 22,618 → 21,633 B) and 4.22 % (90,101 B raw: 26,464 → 25,348 B), and 4.13 % on 226,499 B (70,074 → 67,181 B), so 3.3–4.4 % (below the owner's 4–8 % figure). `build.sh` builds `--release`; build scripts and their dependencies use the default `build-override` there (opt-level 0, confirmed in the `rustc` command line of `zopfli`). Compression of the 59,430 B file inside `build.rs` (`std::time`, 3 runs each, ms; 4 for no override): opt-level 0 (no override) 767–831; `[profile.release.package.zopfli] opt-level = 3` 206–213; `[profile.release.build-override] opt-level = 3` 127–144. The build-script run (all UI files) is 0.96–1.03 s, 0.25 s and 0.17–0.19 s; the whole `build.sh` after `touch ui/app.js` stays at 19.4–20.7 s whatever the choice (the crate and its fat LTO dominate); changing the profile with `build-override` for every build dependency rebuilt the whole graph (3 min 4 s, image +112 B, cause not looked into), the per-package override costs +1 s (zopfli compiled in 0.97 s, against 2.67 s with `build-override`). Standalone, release with `zopfli` at opt-level 0 (what a `dev` host test would run): 735 ms (59 KB), 1.9 s (90 KB), 2.4 s (226 KB); at opt-level 3: 183, 443 ms (59, 90 KB). The `dev` build-override was not built separately (`build.sh` never uses `dev`; the default is the same opt-level 0). Output is deterministic: the header is `1f 8b 08 00 00000000 02 03` (MTIME 0, XFL 2, OS unix), the SHA-256 of the gzip is `a9e13424…d57445` in all three override configurations and in two further reruns (the `flate2` output is `22e80511…f92870`). `gzip -t` accepts it, `gzip -dc`, Python `gzip` and Node `zlib` give back the input byte for byte, and Chromium 156 (headless, served with `Content-Encoding: gzip` and `Content-Type: text/javascript`) imported and ran the module. Build scripts run unoptimised unless a `build-override` profile says otherwise: not needed, the time is under 1.1 s at opt-level 0 | `~/.cargo/registry/…/zopfli-0.8.4/Cargo.toml:14-56`, `src/gzip.rs:20-28`, `src/lib.rs:88-175`; `rust-toolchain.toml`; `spikes/TOOLCHAIN.md:6` | verified (probe 0.9) |
| F30 | Today the event stream reads client frames only for ping, close and the 125 B bound: text and binary frames are ignored. A message is sent with `tx.send_text(&str)`, rendered whole into the session buffer of `FRAME_BUF` bytes, allocated once at admission (`SESSION_BUFFER` = `FRAME_BUF` + 125) | `firmware/esp32/src/events.rs:66-79,113-118,214-247,262-275`; `crates/api/src/ws.rs:76-98`; `m1-api-v1` design D7 l.160 | verified (code) |
| F31 | Today's `Session::poll` order (this change extends it, D16): a first or resync state, then queued events, then a state that changed (≥ 1000 ms after the last) or is `STATE_MAX_INTERVAL_MS` old. The glue calls it until `None` after every wake and every 500 ms | `crates/api/src/ws.rs:195-233`; `events.rs:214-262` | verified (code) |
| F32 | `settings_rev` is the revision of the **user** settings (mode, limits), not of the installer resources. The state's `installer` object holds only `pin_status` and `commissioned`. Nothing counts changes of `installer/limits` (`max_current_ma`, `saved`, `apply_pending`) or `installer/system` (voltage, hostname, extra host names, SSID, `wifi_psk_set`, SNTP server) | `crates/evse-core/src/charger/types.rs:63-64`; `crates/api/src/state.rs:48-65,121-124`; `render.rs:168-184`; `installer.rs:108-115` | verified (code) |
| F33 | `WifiController::rssi(&self) -> Result<i32, WifiError>`, station mode only (`ESP_FAIL` otherwise). It takes `&self`, so the `wifi` task can read it between its own operations | `~/.cargo/registry/…/esp-radio-1.0.0-rc.0/src/wifi/mod.rs:3329-3337` | verified (source); cost per call unverified (cheap FFI read, not on the control path) |
| F34 | Installer limit PUTs answer within `APPLY_TIMEOUT_MS` = 1000 ms after the verdict (else 504); user commands are bounded the same way (`m1-api-v1` D4). The longest UI request is the scan (≤ 5 s, D10) or the firmware upload | `crates/api/src/installer.rs:75`; `m1-api-v1` D4 | verified (code) |
| F41 | Heap per open stream, measured at L2 (esp32s3 `test`, `/debug/stats`, task 5.8 of `m1-firmware-integration`): about **5,004 B** (86,020 B free idle → 81,016 B with 1 client → 71,008 B with 3), made of the 2,048 B request buffer the connection keeps, the session buffer (then 1,741 B), the 1,136 B boxed upgrade future, the boxed `events::Session` and allocator overhead. The `api::ws::Hub` slot array (one `Option<(Interface, Occupant)>` per slot, holding a queue of 8 events and the last shown state) is one heap box allocated at boot whatever the number of clients; its per-slot size is **856 B** on the host (x86-64, printed by the `a_hub_slot_stays_within_its_budget` test, asserted under 1,024 B; `ws::SLOT_BYTES`), so the 4-slot array is about 3.4 KB, one heap box at boot (the 32-bit target is not larger; unverified on the device until task 3.6) | `m1-firmware-integration` design, "Measured, task 5.8" row; `firmware/esp32/src/events.rs:65,77-88,113-118`; `crates/api/src/ws.rs:51,265-267` | verified (L2 measurement) / slot size unverified |
| F42 | The reserves that guard the heap do not scale with the number of sessions: `HEAP_FLOOR_BYTES` = 32 KiB (every admission refused below it, 503 `busy`); `CACHE_HOT_RESERVE` = floor + `HTTP_BUFFER` + `UPGRADE_PEAK_BYTES` + 512 covers **one** fresh upgrade and one request; `ota::HEAP_RESERVE_BYTES` = `CACHE_HOT_RESERVE` | `firmware/esp32/src/http.rs:220`; `storage.rs:240-256`; `ota.rs:91` | verified (code) |
| F43 | The `http-server` requirement "Commands always find a connection" (`m1-firmware-integration`) promises at least 4 station HTTP connections beside at most 3 WebSocket clients; with 7 station tasks (`net.rs:35`) that is exactly 7. The archived `firmware-update` scenario "Upload with the long-lived slots full" and the `local-api` "Bounded clients" requirement name 3 clients; `api/openapi.yaml` l.99 and l.506 say 3 too | `openspec/changes/m1-firmware-integration/specs/http-server/spec.md:9-14`; `openspec/specs/firmware-update/spec.md:72-81`; `openspec/changes/m1-api-v1/specs/local-api/spec.md:163-168`; `api/openapi.yaml:99,506` | verified (specs) |
| F44 | Core-0 stack as built (`_stack_start_cpu0 - _stack_end_cpu0`): release esp32 **33,584 B** (margin over the 32 KB floor **816 B**), test esp32 **32,864 B** (margin **96 B**). Every core-0 static or task future comes out of that margin; one that exceeds it fails the link ("Main stack is smaller than 32768 bytes"), loudly and at build time. The options when it does are `m1-firmware-integration` D14's, in order (first: `MAIN_BYTES` 52 → 50 KB, +2,048 B of stack for 2 KB of heap) | `openspec/changes/m1-firmware-integration/design.md:239` ("Core-0 stack" and "Core-0 margin, risk and options"), its tasks 7.1/7.2 | verified (link map, measured) |
| F45 | On a Nova stall (snapshot older than `SNAPSHOT_MAX_AGE_MS`) `state_doc` sets `status` unknown and marks the existing measurements stale, but keeps `link`, `requested`, `permitted_ma`, `binding` and the gates of the last snapshot (so `link: up` and a `permitted_ma` that may no longer hold: the controller can have fallen back to 6 A meanwhile). The fields added here (A1–A4) are not in that branch yet | `crates/api/src/state.rs:262-279,307` | verified (code) |
| F46 | `PUT /installer/system`: `wifi_psk` absent keeps the stored password, `""` clears it, a string sets it; the answer never holds it | `api/openapi.yaml:1005-1008,2620-2623` | verified (contract) |
| F47 | Browsers re-send a request, POST included, without telling the page, when a **reused** keep-alive connection fails before any byte of the answer (Chromium `HttpNetworkTransaction::ShouldResendRequest`; Firefox has an equivalent restart on a reused connection). Nova closes an idle keep-alive after 1 s (F3), so a request can meet a connection the server has just closed | Chromium net stack source (not re-read for this design); RFC 9110 §9.2.2 allows automatic retry of idempotent requests only | **assumption, unverified** (harmless as argued in the failure-mode table; probe only if a non-idempotent route appears) |
| F48 | Probe 0.3, **L3 (owner, 4 MB classic ESP32 board, probe image 0ebfbf8, AP+STA from boot, station connected to the home network on channel 6, AP `nova-d9d8e8`, RAPI to the bench simulator)**: 2 control scans without an AP client 514 and 517 ms; with a phone on the AP 13 complete scans of 504–517 ms (10 spaced 20 s, 3 back to back); the station never dropped (no disconnect event); the phone never dropped during a scan (one leave initiated by the phone, reason 8, 8 s after a scan, rejoined in 3.5 s, unnoticed by the owner); the owner's ping to 192.168.4.1 over about 5 min lost 3 packets in all (2 in a row), no Wi-Fi cut; free heap about 102.8 KB, stable, `min_free` 95,128 B; dropped-scan sweep as at L2 (a scan less than about 400 ms after a dropped one returns 0 networks in 5–6 ms, 600 ms or more normal); RAPI link up throughout, `rapi.gap_worst_ms` 1063 and worst round trip 66 ms since boot including every scan (`/debug/stats`; earlier bench figures 1054–1119 ms). ICMP echo (`auto-icmp-echo-reply` of embassy-net) works, +496 B of image. **Not covered:** the idle station without an SSID, keep-alive and WebSocket survival through the AP during a scan, station-side TCP/WebSocket survival during a scan | owner bench report 2026-12-14 (`/debug/stats`, serial log) | **verified L3** for the rows listed; the rest pending (task 10.7) |
| F36 | The `wifi` task reads nothing but radio events inside `wait()`. Elsewhere it awaits without a receive point: a connect attempt (`attempt()`, ≤ 20 s `ATTEMPT_TIMEOUT`, plus a ≤ 2 s `disconnect_async` after a timeout), and `RADIO_RETRY` (5 s) after a refused radio configuration. A request sent to it in those windows waits up to about 22 s | `firmware/esp32/src/wifi.rs:201-223,276-323` | verified (code) |
| F37 | A browser does not expose the HTTP status of a refused WebSocket upgrade: a failed opening handshake fires `error`, then `close` with code 1006 and no reason, whether the answer was 503, the connection was reset, or the host is down | WHATWG WebSockets Standard ("fail the WebSocket connection", close code 1006); RFC 6455 §4.1 (client must fail the connection on a non-101 answer) and §7.1.5 (1006 is never sent, reported locally) | verified (standards); browser wording L1-checked by the Playwright run of task 5.2 |
| F38 | `apply_pending` (`installer/limits`) changes when core 1 runs `Applier::run` (`applied_gen` catches up with `gen`), `saved` when the `config` task's write completes; neither change passes through one core-0 owner | `crates/api/src/installer.rs:25-30,185-200` | verified (code) |
| F39 | The read cache's heap reserve depends on the stream buffers: `UPGRADE_PEAK_BYTES` = `HTTP_BUFFER` + `STATE_BUF` + `SESSION_BUFFER` (`FRAME_BUF` + 125) + the session + 1,280 B; `CACHE_HOT_RESERVE` = heap floor + `HTTP_BUFFER` + `UPGRADE_PEAK_BYTES` + 512, with a compile-time check `≥ 2 × (HTTP_BUFFER + STATE_BUF)`. `STATE_BUF` 1,600 → 2,048 B therefore raises both by about 900 B, and `ota::HEAP_RESERVE_BYTES` with them | `firmware/esp32/src/events.rs:77-82`; `storage.rs:240-256`; `ota.rs:91` | verified (code) |
| F40 | A stream session reads client frames continuously between polls (not only at poll time); each frame ≤ 125 B, read into the session buffer | `firmware/esp32/src/events.rs:214-252` | verified (code) |
| F35 | Vite inlines a CSS file imported with the `?inline` query as a string and emits no CSS asset for it | Vite docs "CSS: Disabling CSS injection into the page" (`?inline`) | unverified on Vite 8.4 (task 4.1 checks that the build writes exactly two files; fallback in D1) |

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
  - `app.js`: one ES module, with the CSS injected (`css: 'injected'`), the locales inlined, and Vite 8's `build.rollupOptions.output.codeSplitting: false` (probe 0.1: `inlineDynamicImports` is deprecated there).
  - No hashed names, no long `max-age`: a reload costs two 304s. This rejects the D12 handoff: hashed names buy nothing at two assets.
  - **Why two:** the AP has 2 connection tasks and resets a third connection (F3, F5). Shell, then script, then GETs, then the WebSocket stay within 2 connections.
  - **Design tokens (probe 0.1 deviation):** a plain `import './tokens.css'` emits a third asset, `style.css`, requested in parallel with `app.js` from the shell: with the shell's keep-alive connection still open, that can be a third concurrent connection on the AP (F5). **Chosen:** `tokens.css` stays a plain CSS file (the contrast script of D12 reads it), imported with `?inline` as a string and injected once at start as a `<style>` element (allowed: A9 sets no `style-src`, F25). If Vite 8 still emits a file for it (F35, task 4.1), the fallback is a `:global { … }` block in the root component that holds the same text, generated from `tokens.css` by the build. Rejected: accepting 3 assets (a parallel request on the AP, one more 304 per reload, for no gain).
- The built assets are **committed**. `build.rs` stays Node-free, and the firmware build and OTA keep UI and firmware as one coherent pair. The CI job `ui` checks:
  - that a clean `npm ci && npm run build` reproduces the committed files byte for byte;
  - the lint, the tests, that exactly two files are written, and the size gate (D13).
- Rejected:
  - building the UI inside `firmware/esp32/build.sh`: it puts Node in every firmware build and in the L2 image;
  - a single inline-everything `index.html`: it needs `script-src 'unsafe-inline'` (D15);
  - a UI copy in the FS partition: plan fallback, deferred to the M3 size decision.

### D2. Data flow and resync (owner decision 1)
- **Boot:**
  1. `GET /api/v1/state` loads the data tree and the first render happens;
  2. the UI opens `ws(s)://<page host>/api/v1/events`. Its first message is a state, the second an `info` message (A11: versions, `build`, hostname, controller, network).
  The steps run in sequence, so the AP's 2 connections are enough. `GET /api/v1/info` stays in the API (HA, scripts) but the UI does not call it: everything it shows of `info` comes from the stream (owner Q4).
- **One HTTP request at a time, page-wide** (I13). Through the AP the open stream holds one of the 2 connections, so two concurrent requests would make a third connection, which smoltcp resets (F3, F5): a command would then end as a network error, "outcome unknown". The API client therefore queues its requests and sends the next only when the previous one has ended. Cost: a click waits behind a request in flight, at most about 1 s for a command (F34) and 5 s behind a scan. Re-reads (D17) are coalesced and go last in the queue. The upload (D8) runs alone after the stream is closed.
- **View model:** the UI keeps one `latest` state (the last received) and its local receive time. **Live** means: the stream is open and its last message arrived ≤ 12 s ago (I1). Before the first stream state, the boot GET state is shown greyed, with every control disabled.
  - Every WebSocket state replaces it whole, with `resync` true or not. The GET result is applied only if no stream state has arrived yet, so a reordered GET never overwrites a newer state.
  - **Events are not used for display** (YAGNI). A state carries everything the screens need, and states are display snapshots (`m1-api-v1` D7). Seq gaps and dropped events therefore need no client handling: the next state (≤ 1000 ms, F6) repairs the view.
- **Silence:** the server sends a state at least every **5 s** (API addition A7, was 30 s). The UI marks the browser ↔ Nova link **lost** after **12 s** without any message (2 keepalives plus margin), or at once on `close`/`error`. It then closes the socket.
- **Reconnect:** at once, then 1, 2, 4, 8 s and every 10 s after that, with ±20 % jitter. An immediate attempt also follows `visibilitychange` → visible and the `online` event. There is no HTTP polling. The stream's first state is the resync, and its first `info` message carries the build:
  - the first `info` message received after the page loaded sets the page's reference `build`. On any later connection, an `info` with another `build` makes the page reload itself (`location.reload()`), so the UI matches the firmware after an OTA or a rollback. Residual: an OTA that restarts Nova between the asset load and the first `info` gives the old page the new build as its reference; it runs until a manual reload. The window is the time from the shell load to the first stream message (well under a second); accepted;
  - the open section re-reads its installer resources once (D17);
  - a console subscription is sent again with the last cursor (D16);
  - the installer token survives a reconnect in memory. A Nova restart invalidates it, and the next installer call gets 401 and returns to the PIN screen.
- **Upload window:** from the page's own close of the stream before a firmware upload (D8) until the upload ends (answer, refusal or network error), the store suspends every reconnect trigger: the `close` handler, `visibilitychange`, `pageshow`, `online` and the backoff timer. It reopens the stream once, after the upload ends. Otherwise a visibility or network event would reopen the stream and take back the AP's only stream slot before the upload is admitted (F4).
- **Hidden tab:** after 60 s hidden, and at once on `freeze` or `pagehide`, the UI closes its stream to free a slot (4 slots shared with HA, D19) and reopens it on `resume`, `pageshow` or when visible again. Mobile browsers freeze background tabs without firing `visibilitychange` reliably, and a frozen tab's timers do not run. Without this, a dead tab holds a slot until the server's write deadline cuts it. The real events are checked on phones at L3 (10.4).
- **Refused stream.** The browser hides the upgrade's status (F37): a 503 `too_many_clients`, a 503 `busy` (no memory) and a Nova that is down all look like `error` + `close` 1006 before `open`. The UI infers the cause from what it knows:
  - the upgrade failed before `open`, and the last HTTP response from Nova (the boot GET, or any request) arrived less than 5 s before the attempt: **"Nova answers, but refused the live connection: too many pages or devices are open (through the access point: another page), or Nova is busy."** This wording stays on later failed attempts until the stream opens or an HTTP request fails;
  - otherwise: **"No connection to the charger. Reconnecting…"** (D3 first row).
  - **Transient case:** right after the page's own close (a firmware upload, D8) or a reload after a build change, the server may not have freed the slot yet. One failed upgrade within 3 s of that is retried at once without a message.
  Either way the behaviour is the same and safe: the view stays at the last state, greyed, every control disabled (I1), retries on the backoff, no polling. Only the wording differs, and it never claims a cause the UI cannot know as certain. The L1 fake (task 4.6) exposes only what a browser exposes: `error` then `close` 1006.
- **No refresh control anywhere (owner Q4).** `info` (open data, network included) is pushed on the stream (A11). Installer resources are not: the state carries their revision numbers, and an open installer page re-reads its resource when its number changes (D17).
- Rejected:
  - HTTP polling as a fallback (owner decision);
  - event-driven partial updates (more states to reconcile, no benefit over full states);
  - a 30 s silence bound (a dead Nova would show as live for 30–40 s);
  - a new `keepalive` message type (a state every 5 s costs about 1.6 KB per client each 5 s and also refreshes the ages).

### D3. Health layers and what each shows (owner decision 2)
Derived in this order. The first match wins for the banner. Values follow the column.

| Layer | Condition | Banner (level, symbol) | Values | Commands |
|---|---|---|---|---|
| Browser ↔ Nova | the stream is not open, or its last message is more than 12 s old, or no stream state has arrived yet (D2) | fault "No connection to the charger. Reconnecting…" + attempt countdown | greyed, with "as of hh:mm:ss" (local receive time) | all disabled |
| Nova internal | `status.kind == unknown` while `link == up` (core 1 stalled, `m1-api-v1` D1) | fault "Nova is not updating charger data" | measurements hidden ("—"); **no current figure**: the allowed maximum "—" (amber block), caps without values, no slider mark, because `permitted_ma`, `link` and the caps are those of the last snapshot (F45) and the controller may have fallen back to 6 A since; settings shown | charge commands disabled; installer actions available (owner S1) |
| Nova ↔ controller | `link` ∈ {`down`, `unsupported`} | fault "Charging controller not responding" / "Controller not supported". Says that Nova can neither measure nor control charging. **No current figure** | measurements greyed with their age (`age_ms`), or "—" if never observed. Allowed maximum shown as "—" (amber block) | charge commands disabled (owner Q2, S1); installer actions available |
| Starting | `link == syncing` | info "Connecting to the controller…" | hidden | charge commands disabled; installer actions available |
| Charger | otherwise | per `status`, `closed_gates`, `binding`, `warnings` (D5) | live unless a measurement is `stale` (then greyed with its age) | per D5 |

- **"Current hidden" = controller link not up OR Nova stalled** (I2, I17): the same hiding applies in both rows, because in both the state's limits no longer describe what the controller does.
- **Which commands (owner S1, 2026-12-14).** The *charge commands* are mode, pause/resume, the permanent and temporary limits and the clear of the temporary limit. On a lost controller link, a Nova stall or while syncing, only they are disabled. The *installer actions* stay available, each under its own server-side guards and refusals: installer login and PIN change, commissioning and the installer limits, Wi-Fi and system settings, AP password, restart, factory reset and firmware update (whose vehicle check is the server's, `m1-ota`). Without a stream (first row, and the refused stream of D2) every control is disabled: no state could confirm anything.
- **Commissioning or a new installer maximum while the link is down or Nova stalls** (available, owner S1). What the UI shows comes from the existing applier (F38, `installer.rs:375-388`):
  - link `down`/`unsupported`, core 1 running: the charger takes the value at once (`apply_pending` turns false), the PUT answers 200, and the page says "Saved. The charging controller is not responding: the charger will use this maximum when it answers again." No current figure is shown on the Charge screen meanwhile (I2); the installer page shows the value as a setting, never as an allowed current;
  - Nova stalled (core 1 not running): the PUT answers 504 `stored_apply_pending` after 1 s, and the page says "Stored. Nova will apply it when it resumes updating"; `apply_pending` stays true in the re-read (D17) until then;
  - the commissioning warning (D7 step 3) is shown as usual; with `vehicle_connected` null it says that vehicle presence is unknown, and charging can start about 60 s after the controller answers again.
- The two link failures read differently in wording, symbol and placement. Browser ↔ Nova is a full-width strip that names the browser connection. Nova ↔ controller is a fault card in the status area that names the controller.
- A `stale` measurement is greyed and dashed with its age, and never enters a "live" figure such as the kW estimate.
- No "updated 1 s ago" text anywhere (Direction B rule 2). Ages appear only on greyed values.

### D4. Commands: pending, confirmation, errors
- One request in flight per control, and one HTTP request in flight page-wide (D2, I13): a command clicked while another request runs waits in the queue and shows "in progress…" at once. The control shows "in progress…" until confirmation, failure or timeout.
- **Confirmation** comes only from a later state:

  | Command | Confirmed when |
  |---|---|
  | mode Normal | `mode` = `normal` and `settings_rev` ≥ the returned rev |
  | mode Off | `mode` = `off`, `settings_rev` ≥ rev **and** `requested.kind == pause` (Nova has stopped asking the controller to charge) |
  | permanent limit | `limits.permanent_ma` = asked and `settings_rev` ≥ rev |
  | temporary limit | `limits.temporary.limit_ma` = asked and rev |
  | clear temporary | `limits.temporary == null` and rev |
  | pause | `requested.kind == pause` and `paused_by == user_pause` |
  | stay paused (during `min_off_time` or `gate`) | `paused_by == user_pause` (`requested.kind` is already `pause` then, so it cannot confirm) |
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
  - amber when the controller link is lost or Nova is stalled (shown as "—") and, in M2, under load shedding.
- **Banner**: one strip with the most severe item and "+N". Levels: info (blue, ⓘ), success (✓), warning (amber, ▲), fault (red, ⨯). "Ready" and "target reached" are not warnings. The strip shows the binding constraint first (`binding`); "Details" lists every cap from `limits.caps` with its value, plus the closed gates.
- **Mode ≠ state**: the mode selector always shows `mode`. A fault is a status, never a mode. The selector is a segmented control sized for 4 modes (Normal, Off now; Solar, Scheduled later).
- **Main button**, from `mode`, `status.kind`, `paused_by`, `requested`:

  | Situation | Action |
  |---|---|
  | mode `off` and `status.kind == charging` | "Stopping…", not clickable, until the status leaves charging |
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
  - the track marks the allowed maximum and the installation maximum (rule 6). While `link ≠ up` the allowed-maximum mark is hidden (I2, I17);
  - Permanent or Temporary (a duration list). Temporary is disabled with an explanation while `clock.state == unset`;
  - "Clear temporary limit" when one is active;
  - a disabled "Session limit" tab labelled "Planned".
- **Details**: a panel on desktop, a bottom sheet on phone, never an `alert()`. While `link ≠ up` it lists the caps by name **without values** and shows the allowed maximum as "—": `caps.comms_loss` is the fallback current, which the owner forbids showing (Q2, I2, I17). Otherwise it shows the chosen limit, the allowed maximum and the list of caps, the measured current, the voltage, the session energy and charging time, the vehicle presence, the fault code, and for each value its source and age.
- **Fixed screen**: the Charge screen never scrolls in portrait on phones from 360×640 to 430×932, nor on desktop from 1280×720, in FR and EN, in every status, with every warning active. Between 900 and 1279 px wide it may scroll (mockup v3 measurement). Under pressure the layout drops lines in a fixed order (the explanation line, then the requested/allowed pair). The banner collapses to one line plus "+N". Phones in landscape are outside the matrix: the screen may scroll there.

### D6. Navigation, Settings, installer session
- Phone: tab bar Charge · History · Settings. Desktop (≥ 900 px): sidebar. History is a "Planned" placeholder (owner decision 3).
- Settings sections:
  - Wi-Fi (D10);
  - Status: live parts from the state (link, clock, temperature, lifetime energy, warnings) and from the latest `info` message (Nova version and build, controller firmware, hostname, device id, network). No request, no refresh control;
  - Installer 🔒: limits, system with the extra host names editor, AP password, PIN change, restart, factory reset, firmware update;
  - Developer: the console view from `m1-debug-console` 6.1, which this change hosts but does not build, fed by the stream's console subscription (D16), plus `info.flash_erases` and the build from the `info` message. Reading is open; the installer controls are locked (owner Q6);
  - placeholders MQTT, Home Assistant, Load shedding, Solar: a title, one "Planned for a later version" line, no controls and no fake data.
- Installer session:
  - PIN form with the host shown when it is an extra name (F22);
  - 429 shows a lockout countdown;
  - `recovery_required` explains the USB erase;
  - the token is kept in a module variable only, never in storage or the URL;
  - **credentials** (PIN, current PIN, new PIN, Wi-Fi password, AP password) are never put in a URL, browser storage or the browser console, and do not stay in the DOM after sending: the field is cleared as soon as the request is sent, whatever the outcome. Forms use `method="post"` and `preventDefault`, so a script failure can never submit them as a GET query;
  - expiry: the idle bound of 600 s is not tracked client-side. The next 401 returns to the PIN form with "Session ended";
  - a "Lock" button calls logout and drops the token;
  - `saved: false` after a limits PUT shows "applied, not saved yet".
- Warnings are discrete badges that open the detail. `ap_password_default` offers the AP password change. `last_update_failed` says the previous version is running.

### D7. First-run setup over the access point
- Entered when `installer.pin_status == unclaimed`. **Resume rule:** a claimed unit that is not commissioned (`installer.commissioned == false`) or has no stored Wi-Fi network (`wifi_ssid` empty in `GET /installer/system`, read after login) shows "Continue setup": installer login, then the first unfinished step (3 if not commissioned, else 4). A claimed, commissioned unit with an SSID shows the normal UI. Steps (owner decision 3):
  1. Welcome: what will happen, and the AP name.
  2. Create the PIN: `POST /auth/pin`, then `POST /auth/login` with the same PIN (token in memory). A 409 `pin_already_set` is first followed by a login with the same PIN: if it succeeds, the claim was this page's own (a lost answer, or a request the browser re-sent, F47) and setup goes on. Otherwise any refused claim (409, or 401 with `pin_status` claimed) is shown as a possible takeover with the USB erase instructions (`m1-api-v1` D12). Then, skippable: change the AP password (`PUT /installer/ap-password`, at the next restart), with no security advice (owner 2026-12-10).
  3. Installer maximum: `PUT /installer/limits`, sent only after an explicit confirmation. Before it, a warning: "a vehicle plugged in starts charging about 60 s after you set this". The warning is emphasised when `vehicle_connected == true`. The controller maximum (`controller_max_ma`) is shown as the hardware bound.
  4. Wi-Fi: scan list or manual SSID, plus password. Then `GET /installer/system` and `PUT /installer/system` with the other fields unchanged. `wifi_psk` is sent only when the user typed a new password (absent keeps the stored one, `""` would clear it, F46); the field is cleared once the request is sent.
  5. Confirmation, shown **before** the restart: the new address `http://<hostname>.local`, and what to do if it does not answer (the AP `<hostname>` comes back 60 s after a failed join, with the AP password in force). Then "Restart now" sends `POST /installer/restart`.
- The steps are idempotent and resumable: the state (`pin_status`, `commissioned`) and `GET /installer/system` (`wifi_ssid`) decide the first unfinished step, so a reload or a reconnect lands on it. The AP password step is optional and not resumed (its state is the `ap_password_default` warning).

### D8. Firmware update page (`m1-ota` D2)
- File picker. The descriptor (project, version) is read in the browser from bytes 32–288. The PIN field is the step-up.
- A non-Nova image opens a dialog. It shows `controller_max_ma` next to `installer_max_ma` and says three things: the other firmware takes over, Nova's settings are not kept, and no vehicle may be connected. Confirming sends `?confirm=foreign-image`.
- **The UI closes its own stream before the upload and reopens it after** (F4). The upload starts only after the stream's `close` event (the server has then ended the session and freed its slot), and no reconnect is attempted until the upload ends (D2 "Upload window"); a 503 `too_many_clients` on the upload itself is retried once after 1 s, then shown. Progress is the upload's own `XMLHttpRequest.upload` progress, not `firmware_update`. Then 202 → "Restarting" → the D2 reconnect. After reconnect, the first `info` message shows a new `build` and the page reloads itself (D2), or the old version plus the warning `last_update_failed` if a rollback happened. There is no polling loop.

### D9. API additions and how they are specified
| # | Addition | Source in the firmware | Size |
|---|---|---|---|
| A1 | `measurements.charge_time_s`: `Measurement \| null` | link `elapsed_s` (`$GS`), stale like `status` | about 81 B worst |
| A2 | `measurements.lifetime_energy_wh`: `Measurement \| null` | link `energy.total_wh` (`$GU`) | about 86 B |
| A3 | `vehicle_connected`: `boolean \| null` | F14 rule on the link's state and vflags, null when unknown | about 26 B |
| A4 | `limits.caps`: `{comms_loss, cable, controller_max, installer, user}`, each `integer \| null` (the value that entered the minimum, null when absent) | `Resolution::caps` (F13), carried in `ChargerState` | about 122 B |
| A5 | `info.controller`: `{firmware, rapi} \| null` | link `version` (`$GV`) | ≤ 90 B |
| A6 | `info.network`: `{station: {ssid, ipv4, rssi_dbm} \| null, access_point: {ssid, clients} \| null}` | `wifi` task and stacks; the `wifi` task reads the RSSI every 10 s while the station is connected (F33) and publishes it | ≤ 300 B |
| A7 | WebSocket keepalive: a state at least every 5000 ms (`STATE_MAX_INTERVAL_MS` 30000 → 5000) | `crates/api/src/ws.rs` | — |
| A8 | `POST /api/v1/installer/wifi-scan` `{}` → 200 `{networks: [{ssid, rssi_dbm, open}]}`; 503 `busy`, 503 `scan_failed` (new code) | D10 | ≤ 1,600 B reply |
| A9 | UI `Content-Security-Policy`: `script-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'` | `api::ui` constant | — |
| A10 | State `installer.limits_rev` and `installer.system_rev`: `integer` (u32), counters in RAM from 0 at boot. Derived in one place on core 0 (F38): a revision observer per resource keeps the digest of the last document it saw and increments its counter when a new digest differs. Every `state_context()` and every `GET installer/limits` or `GET installer/system` feeds it the document's digest. Values only, never the resources (D17) | `api` revision observer; firmware `state_context()` and the two GET handlers | about 44 B |
| A11 | Stream message `{"type":"info","info":<the GET /api/v1/info document>}`: sent right after the first state of every connection, then when the document changed, at most once per 5000 ms. Change detection in the session itself: at most every 5000 ms it renders the document into its buffer, hashes it, and sends it only if the hash differs from the last one sent. No producer has to signal anything | `crates/api::ws` session, the `info` renderer of `GET /info` | ≤ about 700 B per message |

- None adds RAPI traffic or changes a control decision. `STATE_BUF` grows from 1,600 B to **2,048 B** (A1–A4 and A10: worst case about 1,915 B, asserted by the existing worst-case test), and `FRAME_BUF` follows (2,128 B). The extra heap per concurrent reply or stream session is about 450 B; task 3.5 measures it against F9. **Knock-on (F39):** `UPGRADE_PEAK_BYTES` grows by about 900 B (`STATE_BUF` and `FRAME_BUF`), so `CACHE_HOT_RESERVE` and `ota::HEAP_RESERVE_BYTES` grow with it: the read cache turns hot about 900 B later. Task 2.8 re-runs the read-cache and storage tests and records the figures.
- The `info` message rides the existing session buffer (F30): no new heap. Its rate bound keeps an RSSI change every 10 s from costing more than one ≤ 700 B message per 10 s per client.
- A4 carries the resolver's values, stale-safe ones included. The UI therefore never recomputes caps. Invariant: the minimum of the non-null caps equals `permitted_ma`.
- **How the deltas are written.** `local-api`, `network`, `http-server` and `firmware-runtime` are in flight (`m1-api-v1`, `m1-firmware-integration`), not in `openspec/specs/`.
  - **Chosen:** ADDED deltas on those capability paths, with requirement names that are new, plus **three MODIFIED requirements**: `local-api` "Bounded clients" (`m1-api-v1` spec: client text frames are ignored, while the console subscription of D16 is not; and 4 clients instead of 3, D19), `http-server` "Commands always find a connection" (`m1-firmware-integration` spec: 3 station HTTP connections beside 4 streams, D19) and `firmware-update` "Only one update runs at a time" (already in `openspec/specs/`: its scenario names 3 clients, D19). They leave the API contract where HA (M3) will look for it. A7 does not contradict "at least every 30 s": it tightens it.
  - **Archive order:** this change is archived after `m1-api-v1` and after `m1-firmware-integration` (the MODIFIED `local-api` and `http-server` requirements need their base in `openspec/specs/`). `api/openapi.yaml` (the `/api/v1/events` description, "text and binary frames are ignored") changes with it (task 1.2).
  - Rejected: editing `m1-api-v1`'s spec in place. That change is 29/30 done, and the new requirements would have no tasks there.
  - Rejected: putting the API requirements under `web-ui` as `m1-ota` did with `firmware-update`. The scan and the new state fields are API contract for every client, not UI behaviour.

### D10. Wi-Fi scan (rewritten after probe 0.2)
Probe 0.2 contradicted the first version of this decision (F18, F19): esp-radio 1.0.0-rc.0 has no public scan stop; a scan started within about 400 ms of a dropped one returns `Ok` with 0 networks at 0 ms; switching the radio from AP-only to AP+STA restarts the Wi-Fi driver and drops the AP's clients (the setup phone); `apply_radio(ApAndStation)` refuses a unit with no stored station. So a scan must never switch the radio mode, and an empty instant answer is not a result.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. AP+STA whenever the AP is up (idle station without an SSID); a scan never changes the mode (chosen)** | the policy maps "no SSID" to `ApAndStation`; `wifi.rs` configures `StationConfig::default()` as the idle station; +1,604 B heap while the AP is up (F19 (6)); a scan gate (busy, cool-down, minimum duration) | the idle station's effect on the AP and the phone on silicon (probe 0.3); the scan's off-channel time | nothing |
| B. Switch to AP+STA only for a scan, then back | small | drops the setup phone at every scan (F19 (3)): the reply is lost on a dropped association | — |
| C. Scan once at boot before the AP starts, serve the cached list | ~600 B RAM, no radio work while a client is on the AP | the list is as old as the boot; a network that appears later needs a restart or manual entry | kept as the fallback if probe 0.3 fails |

- **Radio policy (A, task 3.3):** whenever the access point is up, the radio runs AP+STA. With a stored SSID this is already the case (the AP comes up beside the retrying station after 60 s, `config::wifi`). With no stored SSID, the station is configured idle (`StationConfig::default()`, empty SSID: accepted by the driver, F19 (2)) and never asked to connect. `Radio::ApOnly` is no longer produced. A mode change still happens on the policy's own transitions (the station connects, so the AP stops; the station is lost for 60 s, so the AP starts), never for a scan. F18's `InvalidArguments` arm is reached only by a real configuration error.
- `POST /api/v1/installer/wifi-scan`, installer session, POST because it acts on the radio. **No request may wait on the `wifi` task** (F36: it can be inside a 20 s connect attempt or a 5 s radio retry, and a waiting scan would hold the AP's only free connection and block the UI's request queue, D2):
  - the `wifi` task publishes its scan-gate state (`idle` or `busy`, an atomic) whenever it changes;
  - the handler answers 503 `busy` at once when that state is not `idle`, or when `try_send` on the depth-1 request channel finds it full; otherwise it has sent one request with a one-shot reply;
  - the task never leaves the channel unread: the connect attempt (pinned) and the `RADIO_RETRY` timer each run in a `select` with the channel's receive, and a request taken there is answered `busy` at once; inside `wait()` a request ends the wait and the scan runs from the main loop (the event subscription borrows the controller, `scan_async` needs it `&mut`);
  - the handler bounds its own wait at the scan bound plus 1 s (6 s) and answers 503 `scan_failed` past it. Each request carries a number (a `u32` counter); the task writes its result, tagged with that number, into a result slot boxed on the heap at boot (D19 memory rule) and signals; a handler reads only a result carrying its own number, so a result that arrives after its handler gave up is never read by the next request (the next request's number differs, and the slot is overwritten by its own result). The reply is rendered from the slot into the handler's per-request heap reply buffer; nothing of the reply is held in a static or across an `.await` in the connection-task future.
  So an answer always comes within 6 s, and `busy` within one executor turn. The task, which owns the controller (F18), decides with a sans-IO **scan gate** (host-tested in `config::wifi`, task 3.2):
  - **refuses at once** with 503 `busy` while a scan or a station connect attempt runs, for **3 s after each completed scan** (spacing, so back-to-back scans cannot keep the radio off-channel), or during the **cool-down** after a timed-out scan. Nothing waits, so the AP's only free connection is not held (F3). The task never calls `scan_async` while a connect runs: the driver answers both that case and AP-only with the same `WifiError::Other` (F19 (4)), so it cannot be told apart afterwards;
  - scans in the mode in force (station-only or AP+STA) with the default active scan, hidden networks off and `max(24)`, bounded at **5 s**;
  - **timeout:** the future is dropped (no leak, F19 (5)) but the driver keeps scanning, and no public call stops it. The answer is 503 `scan_failed`, and every scan request is refused `busy` for **10 s** after the timeout (twice the bound, far above the 481 ms the dropped scan lasted at L2). The policy's next connect attempt also waits for the end of the cool-down if it falls inside it (a delay of at most 10 s, availability only; the timers themselves are not changed);
  - **instant answers:** a result received less than **100 ms** after the scan started, empty or not, is treated as a failure (503 `scan_failed`): an active scan over the channel list at the driver's 10–20 ms per channel cannot end that fast (F17), and the leftover of a dropped scan answers `Ok` with 0 networks at 0 ms (F19 (5)). An empty result after a normal duration is a valid answer (200, no networks);
  - a driver error is 503 `scan_failed`;
  - never stores anything, never starts a connect, never changes the radio mode or the policy's timers.
- **Untrusted SSIDs:** the reply drops hidden networks and SSIDs that are not valid UTF-8 or contain a control character. It removes duplicates by SSID, keeping the strongest, sorts by RSSI and keeps at most 12. So the worst case fits 1,600 B without `\u` escapes. `open` = no authentication. The UI renders SSIDs as text only, never as HTML, and the manual SSID field covers the networks the list drops.
- **Probe 0.3 result (F48): option A is kept.** Scans last 504–517 ms on silicon (the 100 ms floor is under half of that, the 5 s bound over ten times it); the phone and the station stayed associated; 3 pings lost in 5 min; heap `min_free` 95,128 B; RAPI worst gap 1063 ms with every scan included, as without scans. Three rows were not covered and move to task 10.7 (L3); none of them selects a fallback unless it fails.
- **What probe 0.3 had to confirm, and what changes if a row fails:**

  | Check | Pass | If it fails |
  |---|---|---|
  | A phone associated to the AP stays associated from boot on, with the idle station (no reconnect loop, AP still on channel 6) | yes | the idle station disturbs the AP: drop A, take C (boot scan cache, AP-only again) |
  | A phone stays associated during a scan; HTTP keep-alive and the WebSocket survive | yes | the scan cannot be offered through the AP: take C for the AP (cached list with its age), keep A's live scan through the station only |
  | Real scan duration, minimum and maximum over 5 runs | ≥ 200 ms and ≤ 3 s | adjust the 100 ms floor (keep it below half the measured minimum) and the 5 s bound (keep it above twice the maximum), and the cool-down to twice the bound |
  | Ping loss to the phone during a scan | a few packets at most, recovered after the scan | document the pause in the UI ("the connection may pause for a second"); no design change |
  | With the station connected to a home network: the station link and its TCP sessions survive a scan | yes | refuse scans while the station is connected (503 `busy` with a hint); the Wi-Fi section offers the manual SSID only then |
  | Free heap low-water with AP+STA idle, one AP client and the UI stream open | ≥ the F9 floor | take C (AP-only, 1.6 KB back) |

- Failure behaviour: a scan can delay station or AP traffic by its duration (481 ms at L2, emulated; silicon unverified). It never touches RAPI or control (core 1).

### D11. i18n
- One file per locale: `web-ui/src/locales/en.json` and `fr.json`, UTF-8. The format:

  ```json
  {
    "charge.status.charging": "En charge",
    "charge.resumes_in": "Reprise dans {duration}",
    "unit.amps": "{value} A"
  }
  ```

  - flat dotted keys;
  - string values only, with `{name}` placeholders;
  - plurals as `<key>.one` / `<key>.other`, chosen with `Intl.PluralRules`. French puts 0 in `one` (probe 0.1, F26), so a French `.one` text must read right for 0 and 1 ("0 réseau", "1 réseau"); a test renders every plural key at 0, 1 and 2 in both locales.
- Every user-visible text comes from a key: a lint walks the Svelte AST and fails on a literal text node or text attribute (`title`, `aria-label`, `placeholder`, `alt`). Units and numbers go through `Intl.NumberFormat`.
- Language: an explicit choice stored in `localStorage` (`nova.lang`, not a secret), else `navigator.language` starting with `fr`, else `en`.
- Both locales are bundled in `app.js` in v1. A missing key falls back to English, then to the key itself; a test checks that both files hold the same key set.
- **Not in v1 (YAGNI, design review 0.6):** run-time language packs, their validation and a key-schema version (`$meta.keys`). When packs come, they bring their own contract.
- **Size fallback:** if the checkpoint of task 6.6 projects the UI over its budget, the first fallback is to move the locales out of `app.js` and fetch only the active one (`/locales/<code>.json`, through the D2 request queue, after `app.js`). That adds an asset, fetched in sequence, so it stays within the AP's 2 connections.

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

### D13. Size gates (owner Q1, 2026-12-14)
- **UI budget: ≤ 61,440 B (60 KB) gzip for all UI assets together, hard (owner).** Measured as the sum of the gzip sizes of `firmware/esp32/ui/*` as embedded. Checked in two places, both failing the build above it:
  - a host test in the workspace (`cargo test`, the `host` CI job), which compresses `firmware/esp32/ui/*` with **the same function as `build.rs`**: one source file holding the compressor and its options, `include!`d by both, so the CI gate and the firmware cannot disagree;
  - `build.rs`, exact, from the embedded table, which fails every firmware build above the budget.
  The `ui` npm job prints a zlib-9 total as early feedback only; it is not the gate.
  Probe 0.1 puts a hello world at 15.3 KB and three small components at +5.6 KB: the budget holds the Charge screen, Settings, the installer pages and first run if the components stay plain (no library, D1).
- **Compressor: `zopfli` in `build.rs`, decided by probe 0.9** (F28, F29). The `zopfli` crate (0.8.4, `Format::Gzip`, default options, `default-features = false, features = ["gzip", "std"]`) writes standard gzip that every browser reads, with no Node in the firmware build: the committed-bundle approach of D1 is unchanged, only the build-dependency changes (`flate2` → `zopfli`). Deterministic (zero mtime; identical SHA-256 on repeated runs and at every opt-level). Rule of task 0.9: zopfli if the gain is ≥ 2 % and the build-script time ≤ 10 s per firmware build, else `flate2` `Compression::best()`. **Measured (F29): gain 3.34 % on a 59,430 B bundle (21,938 → 21,205 B), 3.3–4.4 % over four inputs; compression 0.8 s at opt-level 0 (about 1 s for the build script), under 1.1 s: both conditions hold, so zopfli is chosen. No `build-override` is needed** (it would rebuild every build dependency at opt-level 3 for no gain that matters); `[profile.release.package.zopfli] opt-level = 3` is an optional 0.2 s version, not adopted. Projected at the 61,440 B budget the saving is about 2.1–2.8 KB over `flate2`: it is below the "about 3 KB (≈ 5 %)" fallback line this bullet carried before the probe, which task 0.9 replaced by the 2 % rule; the owner may overrule it, the cost of keeping `flate2` being those 2–3 KB of the 60 KB budget.
- **Size checkpoint (task 6.6):** after the Charge screen is built, the projected gzip total of the whole v1 UI is compared with 61,440 B. Ordered fallbacks if it does not fit: (1) the active locale fetched instead of bundled (D11); (2) drop the energy-flow mark and any non-essential illustration; (3) the owner decides between a raised budget and fewer v1 screens.
- **Firmware gates:**
  - `release` images keep **1,074,560 B** (spec `firmware-runtime`, TLS reserve kept);
  - `test` and `emu` images, which are never shipped and never carry TLS, are gated at **1,474,560 B** (owner Q1). This is a `build.sh` rule (F2) recorded as an ADDED `firmware-runtime` requirement here; `check-guard.sh` keeps refusing an oversized image of each kind;
  - every kind embeds the same UI, so L2 tests the shipped UI. Rejected: a stub UI in test images.
  - **Probe 0.4 measured (L1, tree ffde29e, `build.sh`, one incompressible file `ui/dummy.txt` of 102,400 B, 102,448 B once gzipped by the firmware's own compressor; not committed):**

    | image | without | with the dummy | change | gate | headroom with |
    |---|---|---|---|---|---|
    | `release esp32` | 949,056 B | 1,051,472 B | +102,416 B | 1,074,560 B | 23,088 B (passes) |
    | `test esp32s3` | 1,003,168 B | 1,103,104 B | +99,936 B | 1,074,560 B | -28,544 B (**`build.sh` refuses it**) |

    - Q1 in numbers (for the earlier 100 KB budget): a 100 KB UI fits `release esp32` with 23,088 B left, about 13 KB once the roughly 10 KB of UI code is added. `test esp32s3` starts at 71,392 B of headroom (272 B below the 71,664 B above) and does not fit a UI over about 71 KB gzip (and no UI code at that size), so the "about 60 KB" estimate is confirmed as a safe bound. The two deltas differ by 2.5 KB for the same file; not investigated.
- **Expected after this change:** release esp32 about 949,000 + 61,500 (UI at the budget) + about 10,000 (this change's firmware code) ≈ 1,020,500 B, about 54,000 B under its gate. **After M1** (`m1-debug-console` D9 adds 8–16 KB of firmware): about 1,030,000–1,038,000 B, so about **36–44 KB** of headroom for M2 and M3 (estimates, not measurements). `test esp32s3` lands near 1,075,000 B, which the old gate would have refused by a few hundred bytes, hence Q1. The M3 size decision recorded in `m1-firmware-integration` D14 (the UI in the FS partition on 4 MB, or a raised bound) is due before the MQTT/HA client (M3), checked again at the end of M2.

### D14. Test levels
- **L1, host:** Vitest with `@testing-library/svelte` (jsdom) against a **fake API**:
  - its fixtures are the OpenAPI examples, extracted by a script, plus derived variants;
  - every fixture is validated with `api/check.sh` as samples, so the fake cannot drift from the contract;
  - it fakes `fetch` and `WebSocket`, including silence, close, 503 `too_many_clients`, 504, network errors, link down and stalled.
  
  Playwright, on the Vite preview against the same fake, runs the no-scroll matrix (D5) in Chromium, Firefox and WebKit, the CSP check and the theme/axe checks. Each spec scenario has one test named after it. Rust additions keep the host suite (`cargo test`) and the worst-case buffer tests.
- **L2, esp-emu:**
  - pytest on the `test esp32s3` image for A1–A11: the fields, the keepalive interval, the `info` message, the revision numbers after an installer PUT, the scan (it returns the emulator's AP, and the AP client stays associated), `busy` during a connect attempt, the CSP header, the asset sizes;
  - a Playwright (Python) smoke against the emulated unit: load, live state, pause round trip, Nova restart → "No connection" → reconnect, RAPI link cut → controller fault, both distinct.
- **L3, owner, 4 MB board:**
  - first run on a phone over the AP, including the scan and the AP-client effect;
  - page load and update through the AP;
  - link loss with a real controller;
  - phone sleep and wake, including a real `visibilitychange` on hide and show (headless browsers cannot hide a page, F26);
  - Safari iOS and Chrome Android in both themes;
  - free heap with the UI open (F9);
  - the image size.

### D15. Content Security Policy
- A9 adds `script-src 'self'; object-src 'none'; base-uri 'none'` to `frame-ancestors 'none'`. It sets no `default-src` and no `connect-src`, so the event stream (`ws:`/`wss:`, any port behind a proxy) is never blocked (F25), and no `style-src`, so the injected CSS works.
- The `m1-firmware-integration` `http-server` requirement pins `frame-ancestors 'none'` (its l.40, 44); this change's requirement is written as "includes" those directives plus the three new ones, so both hold with the one header value.
- **Rule (probe 0.1):** never add `default-src` or `style-src` to this policy. Either one blocks the component CSS and the tokens, which are injected at run time (`style-src-elem` violation in all three engines, F25). The spec states it, and the L1 header test fails on either directive.
- Why: SSIDs from a scan, extra host names, console lines and locale texts are hostile strings. Svelte escapes text, and the CSP makes an escaping slip non-executable.
- The cost is about 80 B per UI response. Probe 0.1 confirms that the build runs under it.

### D16. Developer console over the event stream (owner Q3, 2026-12-14)
The owner refused the console's 1 s polling (F23): the console streams over the WebSocket too. Constraints: the AP allows 1 stream and resets a third connection (F3, F5); 4 long-lived slots are shared with HA and uploads (F3, F4); free heap floor F9; the console must never delay a state message.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Console messages on `/api/v1/events`, per session, after a subscription frame from the client (chosen)** | a total parser of one client message and a pull from the ring in `api::ws`; about 16 B per session; no new slot, no new heap (the session buffer, F30) | console bytes share the client's TCP window with states: bounded below | nothing; TLS uses the same stream |
| B. A second WebSocket `/api/v1/console` | a session kind and its buffer (about 2.2 KB heap per open console) | through the AP the page already holds the only stream slot: the console cannot open, or the state stream must close; on the station a UI and its console take 2 of the 4 slots, and two such pages lock HA out | — |
| C. Subscription by a query parameter at the upgrade (`?console=1`) | no client-frame parsing | opening or leaving the console means a reconnect: a full state, pending commands cleared (D4), and through the AP a refused upgrade (503) if the old session has not freed its slot yet | — |

- **Client → server**, one text frame of ≤ 125 B (the existing bound), exactly one of:
  - `{"console":{"after":<u32>,"boot":"<8 hex>"}}`: send the lines after that cursor (`m1-debug-console` D3 cursor rules: another boot or a cursor outside the ring reads as `restarted` from the oldest line; overwritten lines are counted in `dropped`);
  - `{"console":{}}`: send from the oldest line held;
  - `{"console":null}`: stop.
  Any other client frame is still ignored (`m1-api-v1` D7). The parser is total over any bytes. A subscription is not a command: it changes only what this session is sent, needs no token (console reading is user level, `m1-debug-console` D4/Q4), and writes no log line. A new subscription replaces the previous cursor.
- **Server → client:** `{"type":"console","boot":"<8 hex>","next":<u32>,"dropped":<u32>,"restarted":<bool>,"rapi_console":<bool>,"text":"<whole lines>"}`. `text` holds whole `\n`-terminated lines from the cursor, JSON-escaped. Each `rapi_console` change writes a `console:` line (`m1-debug-console` D4), so a message with the new value follows within one poll period.
- **Never delays a state (F-I6).** `Session::poll` order after this change: (1) the first or a resync state, (2) the first `info` of the connection, (3) queued events, (4) a due state, (5) a due `info` (A11), (6) a console message, at most one per 500 ms per session, and only when the ring holds lines past the cursor. A state that falls due while a console message is being written waits for that one message only. Throughput: up to one message of ≤ 2 KB per 500 ms, against about 250 B/s written to the ring (`m1-debug-console` D3), so a subscriber catches up after the replay of the 4 KiB ring in about 1–1.5 s.
- **Frame bound (F-I8).** A console message is rendered whole in the session buffer: ≤ `FRAME_BUF` = 2,128 B (D9). The envelope is ≤ 140 B, so the escaped text is ≤ 1,988 B. JSON escaping at most doubles a printable-ASCII line, so the ring caps each stored line at `CONSOLE_LINE_MAX` = 960 B including its `\n`, with a compile-time check `2 × CONSOLE_LINE_MAX + 140 ≤ FRAME_BUF`. Log records are ≤ 320 B before the ring's `\xhh` escaping, so only a record with more than about 210 non-ASCII bytes is cut.
- **Reader:** the D3 reader of `m1-debug-console` with the session buffer as its sink: whole lines, one critical section per ≤ 256 B piece, the overtake check. Heap per subscriber 0; at most 4 subscribers (the stream cap, D19), against up to 7 HTTP pollers before.
- **`GET /api/v1/console` is removed (owner, 2026-12-14)** (one transport, one reader to test; about 2–4 KB of flash less; the picoserve chunked-response question of `m1-debug-console` D2 disappears). `GET /debug/log` stays in `test-hooks` images for L2 boot logs. Scripts and agents read the console over the stream (Python `websockets` in L2, `websocat` by hand).
- **UI:** the console view asks the connection store (task 5.2) to subscribe when it mounts and after every (re)connect with its last `next` and `boot`, and to stop when it unmounts. A hidden tab's stream closure (D2) ends it.
- Failure modes: a slow subscriber fills its TCP window and is cut by the stream's write deadline like any client (spec `http-server` "Slow peers are cut off"), then reconnects with `dropped`; a Nova restart gives a new `boot` and `restarted`; hostile log content is escaped in the ring (`m1-debug-console` D3); a client flooding subscription frames costs one parse of ≤ 125 B each; frames are read continuously between polls (F40), so the flood rate is bounded by TCP and the session's read loop, not by the poll period; nothing is logged; a log burst is dropped oldest-first and the control task never waits.

### D17. Settings pages follow changes without a refresh control (owner Q4, 2026-12-14)
Everything a page shows updates over the WebSocket while connected. Open data (state, `info`) is pushed (A11). The installer resources (`installer/limits`, `installer/system`) are installer-only and must never be put on the stream, which anyone on the LAN can open (`m1-api-v1` D10).

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **(a) Revision numbers in the state, then a re-read with the installer session (chosen)** | two `u32` counters bumped by the `config` task (A10); the UI re-reads on change | one extra GET per change; a missed change is repaired at the next state or reconnect | nothing |
| (b) An authenticated stream | browsers cannot set `Authorization` on a WebSocket, and the token may not go in the URL (F22, I4): a token frame, its binding to session expiry, logout, revocation, PIN change and factory reset, and installer documents rendered per message by the network task | one binding mistake puts installer data on a LAN-readable channel; more code on the authorization path | — |
| (c) Installer documents on the open stream | none | forbidden (owner): it publishes installer data to the LAN | — |

- **Server:** `installer.limits_rev` and `installer.system_rev` in the state (A10), counters in RAM from 0 at boot. The documents change on two cores (`apply_pending` on core 1, `saved` and the stored values in the `config` task, F38), so no single task can bump them. Instead one **revision observer** per resource, on core 0 (a pure `api` type: last digest, counter; host-tested), is fed the digest of the current document by every `state_context()` (each stream poll and each `GET /state`) and by every `GET installer/limits` and `GET installer/system`; it increments when the digest differs from the last one it saw. Because the GET handlers feed it too, a document read during a short excursion (A, then B read by the UI, then A again) still bumps the counter when it goes back. Reading the documents in `state_context()` takes the `config` lock, then the applier's (the existing order, `installer.rs:15-20`); the documents are **copied out** of the critical section and hashed outside it, so no lock is held for the hash. The counters are part of what makes a state "changed" (`Shown`), so a change reaches every client within one poll period plus 1000 ms. The numbers reveal only that something changed. Residual: with no stream client and no GET, nothing observes, which is harmless (nobody shows the document).
- **UI:** an open installer page holds the document it read and `rev_seen`, the revision in the latest state **when the GET was sent**. When the latest state shows another revision and no read of that resource is in flight, it queues one re-read (last in the D2 queue). It also re-reads once after every (re)connect, because the counters restart at 0 with Nova. A change during a read therefore causes one more read and the view converges. A 401 returns to the PIN screen. A draft being edited is never overwritten: the field shows "changed on the unit" with the new value and an action to take it (same pattern as D4's clamp notice).
- Not covered, on purpose: the AP password (write-only; its default status is the `ap_password_default` warning in the state) and the session's own expiry (not shown; the next 401 says it).

### D18. Edits that `m1-debug-console` needs (task 11.1, after the branch `console-g2` merges)
Not edited here, because `console-g2` is changing that change's files. Task 11.1 applies these edits to `openspec/changes/m1-debug-console/` (proposal, design, spec delta, tasks), then runs `openspec validate m1-debug-console --strict`. Groups 1–2 (done or in `console-g2`) and every command, guard and safety requirement are unchanged.

- **proposal.md:** the "Reading is open on the local network" bullet: the transport is the event stream subscription (m1-web-ui D16), no `GET /api/v1/console`, no polling; "No WebSocket" removed; Impact: two routes, not three.
- **design.md:**
  - Goals/Non-Goals: drop "push streaming" from the non-goals;
  - D2 rewritten as m1-web-ui D16 option A (polling rejected by the owner 2026-12-14; a second WebSocket rejected for the AP slot and HA lockout; the old option C objection, the queue of 8, does not apply because console text is pulled from the ring per session, not queued);
  - D3: the reader's sink is the stream session buffer; text per message bounded by the frame (≤ 1,988 B escaped), not 2048/4288 B; `more` removed; stored lines capped at `CONSOLE_LINE_MAX` = 960 B instead of `N − 1`; cursor, `dropped`, `restarted`, boot identifier and escaping unchanged;
  - D4: route list without `GET /api/v1/console`; reading = the subscription frame on `/api/v1/events` (Host and Origin checked at the upgrade); `rapi_console` carried in each console message;
  - D9: heap per reader 0 (session buffer), CPU per message instead of per read, one route fewer;
  - D10: `m1-api-v1` D7 gains one accepted client message (the subscription); `m1-web-ui` D16 hosts the transport and the view;
  - Failure modes: "Reader slow, stalled or gone" → the stream's write deadline cuts it, `dropped` on reconnect; "Many LAN readers" → at most 4 stream clients (D19);
  - Risks and Open Questions: the picoserve chunked-response item removed.
- **specs/debug-console/spec.md:**
  - "Console content", scenario "Polls are visible": "a client reads the console" → "a client subscribed to the console";
  - "Console reading is open on the local network": reading is a console subscription on the event stream, without a credential, after the stream's Host and Origin checks; subscribing writes nothing to the console. Scenarios "Read without a token" (subscription on a stream opened without `Authorization`) and "Foreign origin" (the upgrade is refused with 403 `origin_rejected`);
  - "Reading the console by cursor" → "Console messages follow a cursor": a subscription may give a cursor and boot identifier; each console message holds whole lines after the cursor within the stream frame bound, with the next cursor and the boot identifier; the 2048/4288 B bounds and "whether more lines are waiting" removed. Scenario "Reading on from a cursor" reworded for a resubscription after a reconnect;
  - "Console restarts and losses are reported": "a read without a cursor" → "a subscription without a cursor"; scenarios "Replay on first read" → "Replay on subscription", "Client too slow" kept (the session's cursor overtaken), "Nova restarted between two reads" → "… between two connections";
  - "Console readers never slow control": a subscriber holds nothing beyond its stream slot; scenario "Many readers during a charge" → "Four subscribers during a charge";
  - ADDED "Console messages never delay the charger state": a state due on the stream waits for at most one console message, and at most one console message is sent per 500 ms per client;
  - "Console never reveals secrets", scenario "Secrets entered while the console is read": "any console answer" → "any console message".
- **tasks.md:** 3.1 (sink, line cap, no `more`, frame bound; the body-bound test becomes the frame bound with a text of only `"` and `\`); 3.2 (no GET route; the subscription parser, with the F-I12 property test over arbitrary ≤ 125 B frames, and the console step of `Session::poll` in `api::ws`; scenarios renamed as above; the end-to-end test uses the stream); 3.4 (OpenAPI: no GET operation; a `ConsoleMessage` variant of `WsMessage` and the subscription frame in the `/api/v1/events` description); 4.1 (compare `/debug/log` with a stream subscription); 4.2 (no streamed HTTP reader, no chunked question: the session's console source and the boot identifier); 4.3 (budgets: no reader heap); 4.4 (the recipe uses `websocat` or Python); 5.1 (reading at L2 over the stream; "many readers" = 3 subscribers); 5.4 (grep every console message); 6.1 (the view subscribes through the m1-web-ui connection store, no polling; developer zone of m1-web-ui 7.7); 6.2 (review item "streamed reader, route binding" → "the session's console source").
- Order of work: `api::ws` is touched by both changes (m1-web-ui 2.3 keepalive and `info`; m1-debug-console 3.2 console). Whichever lands second rebases on the other; the poll order of D16 is the contract.

### D19. Four long-lived slots (owner, 2026-12-14)
Home Assistant (M3) will hold one event stream permanently, which would leave 2 viewers on the home network with 3 slots. **Owner decision:** `ws::MAX_CLIENTS` 3 → **4** (Home Assistant + 3 viewers), `MAX_AP_CLIENTS` stays 1, and the HTTP connection tasks stay 7 on the station and 2 on the AP.

- **What scales and what does not (F41, F42).** The cost of an open stream is per connection; the guard reserves are per single upgrade and do not move with the count: `UPGRADE_PEAK_BYTES`, `CACHE_HOT_RESERVE` and `ota::HEAP_RESERVE_BYTES` depend on the buffer sizes (D9, F39), not on `MAX_CLIENTS`. The hub's slot array grows by one slot, allocated at boot (size unverified, task 2.9), and `WAKE` by one 12 B signal.
- **Heap arithmetic (estimates; measured by task 3.6):**

  | Item | Before (3 slots, `FRAME_BUF` 1,680) | After (4 slots, `FRAME_BUF` 2,128) |
  |---|---|---|
  | Per open stream | 5,004 B measured | 5,004 + (2,253 − 1,741) ≈ **5,516 B** (session buffer `FRAME_BUF` + 125 = 2,253 B) |
  | All slots open | 3 × 5,004 ≈ 15,012 B | 4 × 5,516 ≈ **22,064 B** (+7,052 B) |
  | Hub slot array (fixed, at boot) | 3 slots | 4 slots: + one slot, unverified (a queue of 8 events plus a `Shown`; expected under 1 KB) |
  | Free heap, esp32s3 L2, station only | 86,020 idle → 71,008 B with 3 | 86,020 − 22,064 − 1 slot ≈ **63,000 B** with 4 (with this change's larger state buffers) |
  | Reserves it must stay above | `HEAP_FLOOR_BYTES` 32,768 B; `CACHE_HOT_RESERVE` = 32,768 + 2,048 + `UPGRADE_PEAK_BYTES` + 512 | `UPGRADE_PEAK_BYTES` ≈ 2,048 + 2,048 + 2,253 + the box (≈ 24 B) + 1,280 ≈ 7,650 B, so `CACHE_HOT_RESERVE` ≈ **42,980 B**: ≈ 20 KB of margin at 4 streams on esp32s3 |
  | Classic ESP32 (F9 bar: ≥ 80 KB with 1 stream) | — | if the bar holds, 4 streams leave about 80,000 − 3 × 5,516 ≈ **63,500 B**, still above the cache reserve; the bar itself is L3 (10.5), and the L2 estimate for that setup was about 76 KB (task 5.8), which gives about 59,500 B |

  An upgrade that would take the heap under the floor is refused with 503 `busy` (F42), never an allocation failure, so the worst case is a refused fifth connection, not a crash.
- **Connection budget.** Four streams on the station leave 3 of the 7 HTTP connection tasks for requests (F43), not 4. The `http-server` requirement "Commands always find a connection" is therefore MODIFIED in this change: at least 3 station HTTP connections beside at most 4 streams; the AP rule (1 stream, 1 connection kept free) is unchanged. Residual: with 4 streams and the 3 remaining connections busy, a further request is reset by smoltcp (F5). A connection can stay busy for up to 1 s when idle after a keep-alive, up to 5 s when a client opened it and sends nothing (the request start timeout, spec `http-server` "Slow peers are cut off"), and up to 6 s for a scan request (D10); in that window a browser command fails before it is sent, shown as a network error (D4: outcome unknown, no retry), and HA retries on its side. The UI's own requests are one at a time (D2, I13), so one page never holds more than its stream and one connection. Rejected: an eighth station task (about 4 KB more static DRAM per task, `m1-firmware-integration` task 5.8 row, against a core-0 stack margin of 816 B on release esp32 and 96 B on test esp32, F44): the owner keeps 7.
- **Core-0 memory rule (F44).** The test esp32 image has 96 B of core-0 stack margin, so this change adds no core-0 static beyond the `WAKE` signal of the fourth slot (12 B): new shared state (the hub's fourth slot, the scan gate's result slot of D10, the revision observers of D17) is **boxed on the heap at boot**, as the hub already is (`events::init`); and no handler holds a buffer across an `.await` in its (static) connection-task future: replies, the scan reply included, are rendered into the per-request heap reply buffer. Tasks 2.9 and 3.2 link `release esp32`, `test esp32` and `emu esp32` and print the core-0 stack; if `test esp32` stops linking, F44's options apply in their order.
- **Specs touched:** `local-api` "Bounded clients" (already MODIFIED for D16, now also 4 clients and a fifth refused), `http-server` "Commands always find a connection" (MODIFIED, from `m1-firmware-integration`), `firmware-update` "Only one update runs at a time" (MODIFIED in `openspec/specs/`: its scenario names 3 clients). `api/openapi.yaml` l.99 and l.506 (task 1.2). The `firmware-runtime` flood scenario ("3 WebSocket sessions") stays true and is re-run with 4 (task 3.6).

## Failure modes (command paths)

Steps that act, from the UI. The server-side guarantees are those of `m1-api-v1` D3/D4 and `m1-ota`. This table covers what the UI does and why the result is safe.

| Step | Error answer | Nova power cut or restart mid-request | Restart requested elsewhere | Concurrent client | Client gone (tab closed, phone asleep) | Stale or reordered input |
|---|---|---|---|---|---|---|
| Mode, pause, resume, limits (user) | D4 mapping. Nothing is re-sent | request lost or 504; the reconnect state shows the truth; no retry (I3) | stream closes → offline; pending cleared on reconnect | the state shows the other client's value; pending times out "not confirmed" | the server applies it or drops it at its deadline (`Slots`, D4 there); nothing client-side is left | the draft is never overwritten by a state; 422 resets it; the GET never overwrites a stream state (I6) |
| Commissioning `PUT limits` | 503 `storage_error`: nothing applied; 504 `stored_apply_pending`: the applier keeps the latest value | the stored value is applied at boot by the charger | as left | the latest PUT wins (applier generations) | the PUT is applied if staged; on resume, the wizard re-reads and shows the value | the warning and the confirmation are shown before sending (I12) |
| `PUT system` (Wi-Fi) | 422 shows the field; 503 retry manual | applied at the next restart, or not stored | same | last writer wins: GET → PUT race between 2 installer sessions, accepted residual | stored or not; the re-read shows it | the PUT sends the fields read on opening; residual as above |
| AP password, restart, factory reset | per code; reset 503 `pause_not_confirmed`: nothing erased | restart and reset are the intent; the reset is safe at every prefix (`m1-config` D8) | — | a reset latch refuses others (503 `busy`) | the held tokens are dropped by the server (restart and erase proceed) | strong confirmation; `current_pin` re-asked |
| Firmware upload | sent after the stream's `close`; one retry after 1 s on 503 `too_many_clients`; refusal closes the connection; the UI shows the code or "connection reset"; the stream reopens | otadata never in doubt (`m1-ota`); a rollback shows `last_update_failed` | the restart cuts the upload; nothing is switched | one update at a time (409 `update_in_progress`) | the upload is aborted, the slot is left unswitched | foreign: explicit dialog; the vehicle check is server-side at switch time |
| Claim and login | 409/401/429 per D6/D7; a 409 is followed by a login with the same PIN, and only a failed one is shown as a possible takeover | claim serialised server-side; a lost reply → the state shows `claimed` → login | — | the second claimer gets 409 → takeover message | the server counts the attempt (lease) | the PIN is never stored |
| PIN change | 401/422/429 per code; the old PIN stays in force on any refusal | a lost answer leaves the PIN in force unknown: the UI says so and asks the user to log in, typing either PIN themselves (the UI keeps no PIN after sending and never sends a login on its own, I19), and warns that failed logins count toward the lockout | the change is serialised server-side; sessions are revoked by the change | a concurrent change by another session: the last one wins, the other's session is revoked (401 → PIN form) | the change completes or not server-side; the next login tells | the new PIN is typed twice and cleared after sending (I19) |
| Lock (logout) | any error: the token is dropped client-side anyway | a lost answer leaves the token valid server-side until its idle expiry (600 s): the UI drops it and says the session ends at the latest then | a restart ends every session | — | the token stays valid until its idle expiry; nothing client-side holds it | — |
| Browser re-send of a request (F47, assumption) | — | — | — | — | — | a re-send happens only when the reused connection failed before any answer byte: on Nova, a connection closed for idleness has read nothing, so the first execution is the re-send. If a handler acted and the connection then died before the answer, a re-send repeats it: every user command is set-to-value (same mode, same limit, pause, resume: the second is a no-op or `too_soon`), restart and reset need a confirmation token or PIN step and are latched, and a repeated claim gets 409, which D7 resolves with a login |
| Wi-Fi scan (D10) | 503 `busy` at once (gate not idle, channel full, or taken by the task during a connect attempt or radio retry; also the 10 s cool-down) or `scan_failed` (driver error, 5 s timeout, an answer under 100 ms, no reply within the handler's 6 s) → "Scan again" (manual); manual entry always possible | no stored effect; the radio comes back in the policy's mode at boot | the scan is cut with the task; nothing stored | one scan at a time; a second is `busy` | the scan completes (or times out, then the cool-down) in the `wifi` task; the reply is dropped | the leftover of a dropped scan (0 networks at 0 ms) is refused as `scan_failed`, never shown as "no network"; results are a snapshot, the user picks and types the password |
| Radio policy, AP up (D10) | a refused radio configuration is retried by the policy (`RADIO_RETRY`) | same configuration at boot; nothing stored | — | — | — | — |
| Installer re-read (D17) | 401 → PIN screen; 503 → the page keeps its document, retried at the next revision change or reconnect | the counters restart at 0; the reconnect re-reads, 401 (the token died with Nova) → PIN screen | same | another installer's PUT bumps the revision → one re-read; a draft is kept with a "changed on the unit" notice | nothing held; the queue dies with the page | `rev_seen` is the revision before the GET was sent, so a change during the read triggers one more read (I15) |
| Console subscription (D16) | a malformed frame is ignored (no console) | new `boot` → `restarted` from the oldest line | the stream closes; the view resubscribes after the reconnect | ≤ 4 subscribers, each with its own cursor, none delays another's states | the session ends with the connection; nothing else held | a cursor of another boot or outside the ring reads as `restarted`; overwritten lines are counted in `dropped` |
| Queued request (D2, one in flight) | — | a queued request not yet sent is dropped when the stream is lost; a queued charge command also on a controller link loss or a stall (I16) | same | — | the queue is page memory | a command is sent only if the health layer still allows it at send time (I16) |

**Invariants** (each is a task with a test):
- **I1** A value is shown as live only if the stream is open, its last message arrived ≤ 12 s ago, at least one stream state has arrived, and the value's `stale` flag is false. Otherwise it is greyed with its age, or hidden; before the first stream state the boot GET state is greyed and every control disabled.
- **I2** While `link ≠ up` or Nova is stalled (`status.kind == unknown` with `link == up`), no current figure from the state's `limits` is shown (no `permitted_ma`, no `caps` value, no fallback), the controller fault (link not up) or the Nova data fault (stall) is shown, and every charge command control is disabled, while the installer actions stay enabled (owner S1).
- **I3** After a 504 or a network error, the UI never re-sends that command, and its control stays disabled until a state received after the error.
- **I4** The installer token never reaches `localStorage`, `sessionStorage`, IndexedDB, a cookie or the URL.
- **I5** Every "allowed maximum" figure equals `limits.permitted_ma` of the latest state, and none is shown while `link ≠ up` or Nova is stalled.
- **I6** A state from the boot GET never replaces a state received on the stream, and no state from a previous connection replaces one from the current connection.
- **I7** No user-visible literal text exists in a component (lint).
- **I8** Every banner level and status carries a symbol and words, never colour alone.
- **I9** No control shows success before a state confirms it.
- **I10** The commissioning PUT, restart, factory reset and upload are sent only after an explicit user confirmation in the same screen.
- **I11** Untrusted strings (SSIDs, host names, console lines, locale values) are rendered as text: no `{@html}` anywhere (lint).
- **I12** The commissioning warning is visible before the confirmation control that sends the PUT.
- **F-I1** The minimum of the non-null `limits.caps` equals `permitted_ma` (proptest, `crates/evse-core`).
- **F-I2** A scan never stores a setting, never starts a connect, never changes the radio mode, and leaves the policy's timers unchanged; every scan request is refused `busy` for 3 s after a completed scan and for 10 s after a timed-out one; a result received under 100 ms after the start is `scan_failed`.
- **F-I3** A scan reply never holds a hidden, non-UTF-8 or control-character SSID, and holds at most 12 entries.
- **F-I4** Every WebSocket client receives a message at least every 5000 ms.
- **F-I5** `vehicle_connected` is `null` whenever the link is not up, the reading is stale, or the snapshot is older than `SNAPSHOT_MAX_AGE_MS`; in that last case `charge_time_s` and `lifetime_energy_wh` are also marked stale (F45).
- **I13** At most one HTTP request of the page is in flight at any time (the fake API fails on an overlap).
- **I14** No stream message (state, event, `info`, console) carries a field of an installer resource: `max_current_ma`, `saved`, `apply_pending`, `nominal_voltage_mv`, `extra_host_names`, `wifi_psk_set`, `sntp_server` (L1 test over every message kind, `crates/api`).
- **I15** An open installer page re-reads its resource after its revision changes and after every reconnect, and a re-read never overwrites a draft.
- **I16** A request that is queued but not yet sent is dropped, never sent, once the health layer no longer allows it: every request when the connection is lost; a charge command when the controller link is down, Nova stalls or the link syncs. A queued installer action survives a controller link loss or a stall.
- **F-I6** A state that falls due on the stream waits for at most one console message, and a session sends at most one console message per 500 ms.
- **F-I7** With the access point up, the radio mode is AP+STA; `ApOnly` is never applied (host test of the policy).
- **F-I8** A console message always fits `FRAME_BUF` and holds whole lines only (property test over arbitrary ring contents, including lines of only `"` and `\`).
- **F-I9** The second message of every connection is `info` (D16 order), and later `info` messages are at least 5000 ms apart.
- **F-I10** A scan request is answered within 6 s, and `busy` without waiting while the `wifi` task is in a connect attempt, a radio retry or a scan (F36, D10).
- **F-I11** A revision counter changes whenever two successive observations of its document differ (property test of the observer over arbitrary digest sequences).
- **I17** While `link ≠ up` or Nova is stalled, no cap value and no allowed-maximum mark is shown anywhere, details and slider included.
- **I18** Mode Off is confirmed only by a state with `mode == off`, the returned revision and `requested.kind == pause`; "stay paused" only by `paused_by == user_pause`.
- **I19** A credential (PIN, current or new PIN, Wi-Fi or AP password) never appears in a URL, browser storage, the browser console, or the DOM after its request was sent; `wifi_psk` is sent only when the user typed a new one.
- **I20** From the page's own close before an upload until the upload ends, no stream upgrade is attempted.
- **F-I12** The console subscription parser is total over any client frame of ≤ 125 B (non-UTF-8, binary, continuation, non-FIN, a huge `after`, a malformed `boot`): it never panics and accepts only the three D16 forms; a 126 B frame closes the connection with 1009 (`events.rs:226-243`).

## Risks / Trade-offs

- [Flash] The UI budget is 61,440 B; release esp32 is expected about 54 KB under its gate after this change (D13). The M3 size decision stays due before M3.
- [UI budget] 60 KB is tight for every screen of v1 → plain components, no library; the CI and `build.rs` gates fail early; probe 0.1 slice figures (+5.6 KB for three components) are the yardstick.
- [Radio] AP+STA from boot is verified at L2 only; the phone, the idle station and the scan on silicon are probe 0.3, with the fallback C of D10 ready; manual SSID entry always available.
- [Slots] 4 long-lived slots (D19) shared by browsers, HA (one permanently) and uploads → the hidden-tab release (60 s), a "too many clients" message, the upload closes its own stream; the console rides the existing stream (D16).
- [Heap] `STATE_BUF` 2,048 B: about +450 B per concurrent reply and stream session → measured at L2 (task 3.5) and L3 (F9). AP+STA idle: +1.6 KB while the AP is up (F19).
- [Latency] One HTTP request at a time (D2): a click can wait up to about 1 s behind a command, 5 s behind a scan.
- [Browsers] iOS Safari background freeze, CSP and `Intl` support → probe 0.1, the L3 phone checks (real `visibilitychange`).
- [Poisoned UI over plain HTTP] (`m1-api-v1` D9 residual) is unchanged. The help text on clearing site data and the host on the login form are kept.
- [Cross-change] `m1-debug-console` must take the D18 edits before its group 3; until task 11.1 lands, its written design still says polling.

## Migration Plan

No data migration. The first OTA carrying this change replaces the placeholder page. A rollback restores the previous image with its own UI: the pair stays coherent.

## Owner answers (2026-12-14)

- **Q1. Size gates.** `test` and `emu` images: 1,474,560 B; `release` keeps 1,074,560 B. UI: ≤ 60 KB (61,440 B) gzip for all assets, a CI check and `build.rs` fail above it; zopfli if the build allows it without Node (D13: yes, through the `zopfli` crate in `build.rs`, confirmed by probe 0.9).
- **Q2. Commands while the controller link is lost:** disabled (default kept, D3, I2); scope narrowed by S1.
- **S1 (2026-12-14):** on a controller link loss (`down`/`unsupported`) or a Nova stall, only the charge commands are disabled (mode, pause/resume, permanent/temporary limit and its clear). Restart, firmware update, factory reset, Wi-Fi/system settings, installer login/PIN and commissioning stay available, each under its own guards (D3).
- **Q3. Console:** no polling; the console streams over the WebSocket (D16, D18).
- **Q4. No refresh button:** everything a page shows updates over the WebSocket while connected: `info` pushed (A11), installer resources by revision and re-read (A10, D17).
- **Q5. Liveness:** a state at least every 5 s, "no connection" after 12 s of silence (default kept, D2).
- **Q6. Developer zone:** visible to all, installer controls locked (default kept, D6).
- **Long-lived slots (2026-12-14):** 4 in total (Home Assistant + 3 viewers), `MAX_AP_CLIENTS` 1, 7 station and 2 AP HTTP tasks unchanged (D19).
- **ICMP echo (2026-12-14):** answer pings on both interfaces (`auto-icmp-echo-reply` of embassy-net, +496 B measured in probe 0.3) as a diagnostic. **Confirmed by the owner on 2026-12-14** (task 3.7).
- **Console route (2026-12-14):** `GET /api/v1/console` is removed; the console is only on the events stream (D16, D18).

## Open questions

- Probe 0.3 (owner, L3) decides between D10 option A and its fallback C; probe 0.9 chose zopfli (D13). Neither blocks the safety review.
