# Tasks

Agent routing:
- `web-ui-dev`: 0.1 and groups 4 to 8, except 5.2 and 5.5;
- `senior-dev`: 5.2 (connection store) and 5.5 (command runner). These are the UI's safety-relevant state machines;
- `rust-dev`: groups 1 and 2;
- `esp-firmware-dev`: 0.2, 0.4, 0.9, 2.8 and group 3; `rust-dev` 2.9 with `esp-firmware-dev` for its L2 part;
- `architect`: 0.5 and 11.1, plus a fresh `architect` for 0.6;
- `safety-reviewer`: 0.7 and 9.3;
- the owner: 0.3 and group 10.

Every implemented group gets a read-only code review (`senior-dev` for groups 2, 3 and 5; `rust-dev` or `web-ui-dev` for the others) before its boxes are ticked.

Checks:
- Host tasks end with `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green.
- Firmware tasks end with `firmware/esp32/build.sh release esp32` (gate 1,172,864 B since 6.6) and `build.sh test esp32s3` (gate 1,572,864 B since 6.6) green.
- UI tasks end with `cd web-ui && npm ci && npm run check && npm test && npm run build` green, the size line printed, and the built files identical to the committed `firmware/esp32/ui/`.

Tests are named after the spec scenario they check, e.g. `scenario_rapi_link_cut_during_a_charge`. Levels:
- [L1] host;
- [L2] esp-emu chain;
- [L3] hardware, run by the owner only; agents never tick L3;
- [review] a gate with no behaviour level.

## 0. Probes and gates before implementation

- [x] 0.1 Probe, Svelte 5 + Vite hello world in a scratch directory (not committed). Build one component with a rune, a token CSS file, `css: 'injected'`, the D11 loader with two JSON locales, and a WebSocket to the page host. Record in design F24–F26:
  - the gzip sizes of `index.html` and `app.js` at zlib level 9;
  - that two clean builds are byte-identical;
  - that the output has no inline script;
  - that it runs under the A9 policy in Chromium, Firefox and WebKit (Playwright) with no CSP violation, the WebSocket included;
  - that `Intl.PluralRules`, `Intl.NumberFormat`, `matchMedia` and `visibilitychange` behave as used.

  Verify the numbers and pass/fail lines are in the design [L1] **Done 2026-12-14 (e57359a, design F24–F26): svelte 5.61.0 + vite 8.4.3; hello world 15,316 B gz in all (app.js 15,027 B), + slider, segmented control and sheet 20,645 B gz; rebuilds byte-identical; no inline script; A9 passes in Chromium, Firefox, WebKit (WPE) with negative controls. Deviations for 0.5: a plain CSS import emits a third asset (`style.css`); any later `default-src`/`style-src` breaks injected CSS; fr plural `one` covers 0; Vite 8 `output.codeSplitting: false`; real `visibilitychange` on a phone is L3**
- [x] 0.2 Probe, scan on esp-emu with the `test esp32s3` image and a throwaway branch (not merged). Record in F17–F19:
  - `scan_async` in `AccessPointStation` with an idle station on a unit with no SSID (expected: returns the emulator AP);
  - the error in AP-only mode;
  - the error when called during a connect attempt;
  - whether dropping the future after 50 ms leaves the next scan working;
  - the heap low-water mark around a scan (`/debug/stats`).

  Verify the results table is in the design [L2] **Done 2026-12-14 at L2 (6e9e9e2, design F18, F19): AP-only scan refused; AP+STA with an idle station returns the emulator AP; refused during a connect; a dropped scan leaks no heap but a new scan within 400 ms returns 0 networks (no public stop in esp-radio 1.0.0-rc.0); switching AP-only to AP+STA drops the AP client (`set_config` stops the radio); heap min_free 77,024 B. Contradicts D10 (stop, mode switch): for 0.5**
- [x] 0.3 Probe, owner, 4 MB board, with an image that runs **AP+STA from boot** (idle station, no SSID stored; the probe image being prepared for this), a phone associated to the AP, then again with the station connected to the home network. Record, for design D10 ("What probe 0.3 must confirm"):
  - that the phone stays associated from boot on with the idle station, and the AP stays on channel 6;
  - that the phone stays associated during a scan, and an open HTTP keep-alive and a WebSocket survive it;
  - the scan duration, minimum and maximum over 5 runs (sets the 100 ms floor, the 5 s bound and the 10 s cool-down);
  - ping loss to the phone during a scan;
  - with the station connected: whether the station link and its TCP sessions survive a scan;
  - the heap low-water mark with AP+STA idle, one AP client and the stream open.

  Verify the results are in design D10 and F19, and that D10 says which column applies (option A kept, or a named fallback with its tasks rewritten) **Ready to tick (results 2026-12-14, F48, D10): option A kept; scans 504–517 ms, phone and station stayed associated, 3 pings lost in 5 min, `min_free` 95,128 B, RAPI worst gap 1063 ms with all scans; rows not covered (idle station without SSID, AP-side keep-alive/WebSocket and station-side TCP/WebSocket survival during a scan) moved to task 10.7.** [L3]
- [x] 0.4 Probe, image size: build `release esp32` and `test esp32s3` with a 100 KB incompressible dummy file in `firmware/esp32/ui/` (scratch tree, not committed) and record both sizes against 1,074,560 B in design D13. Verify the figures answer Q1 with numbers [L1] **Done 2026-12-14 (6e9e9e2, design D13): 100 KB incompressible dummy: `release esp32` 1,051,472 B (23,088 B headroom, passes); `test esp32s3` 1,103,104 B, refused 28,544 B over the gate**
- [x] 0.5 Fold the results of 0.1–0.4 into design (F-table, D10, D13, D15). Where a probe contradicts a decision, rewrite the decision and its tasks. Verify `openspec validate m1-web-ui --strict` passes [review] **Done 2026-12-14 (9c693b5): probes 0.1, 0.2, 0.4 and owner answers Q1–Q6 folded (D10 rewritten: AP+STA whenever the AP is up; D16 console on the events stream; D18 changes for m1-debug-console via task 11.1)**
- [x] 0.6 Design review by a fresh `architect`:
  - coherence with `m1-api-v1` D4/D7/D9/D11, `m1-firmware-integration` D10/D12/D14, `m1-ota` D2 and `m1-debug-console` D2–D4 and 6.1 (the D16/D18 transport move);
  - feasibility (flash, heap, the AP connection budget);
  - YAGNI;
  - the failure-mode table.

  Verify a recorded verdict, with FIX items folded in [review] **Done 2026-12-14: first pass FIX (B1–B5, S1–S9, nits) folded in 66828db; owner S1 in ddd11e0; 4 slots in f5e5875; re-review OK on f5e5875, its should-fixes folded in d36c577**
- [x] 0.7 `safety-reviewer` gate on the design and the deltas. The UI sends current, mode, pause/resume, commissioning, restart, factory-reset and firmware commands. Check:
  - invariants I1–I20 and F-I1–F-I12;
  - the no-fallback-current rule;
  - the no-auto-retry rule;
  - the commissioning warning;
  - that the A1–A4 fields add no RAPI traffic and no control change;
  - that no installer data reaches the open stream (A10, D17, I14), and the dropped queued command (I16).

  Verify a recorded verdict OK, or FIX items resolved [review] **Done 2026-12-14: first pass FIX (11 findings) folded in c7aa35a; re-pass PASS on 6873b55; its low items A (stall fault named in I2) and B (PIN-change row: the user types each login) folded with this tick; C (the ping requirement is binding before the owner confirmed task 3.7) closed by the owner's confirmation on 2026-12-14**
- [x] 0.8 Record the owner answers to Q1–Q6 in design and in the plan (M1 item 8). Verify that specs and tasks match every answer that differs from the default [review] (Design "Owner answers (2026-12-14)", specs and tasks done in 0.5; the plan line is left.) **Done 2026-12-14: plan M1 item 8 line added (plans/ is unversioned); design "Owner answers" carries Q1–Q6, S1, the console route removal and the 4 slots**
- [x] 0.9 Probe, zopfli in `build.rs` (scratch branch, not merged): compress the probe 0.1 slice output (or any 50–60 KB minified ES module) with the `zopfli` crate 0.8.4 (`Format::Gzip`, default options) inside `firmware/esp32/build.rs` and with the current `flate2` `Compression::best()`. Record in design F29 and D13: both sizes and the gain in %, the build-script time in the profile `build.sh` uses, with and without `[profile.release.build-override]` (and `dev`) `opt-level = 3` for `zopfli`, that two runs give identical bytes, and that `gzip -t` and a browser accept the output. Verify D13 names the chosen compressor (zopfli if the gain is ≥ 2 % and the time ≤ 10 s per firmware build, else `flate2`) [L1] **Done 2026-12-14 at L1 (tree 0adddcc + scratch `build.rs`, not merged): zopfli 21,205 B against `flate2` 21,938 B on a 59,430 B Svelte 5.59.2 bundle, −3.34 % (3.3–4.4 % over four inputs); compression 0.8 s at opt-level 0, 0.2 s with a per-package override, so no `build-override`; SHA-256 identical across runs and opt-levels; `gzip -t` OK; Chromium 156 loaded it. D13 names zopfli; F29 carries the numbers**

## 1. API contract first (`api/openapi.yaml`)

- [x] 1.1 State additions A1–A4. Add `measurements.charge_time_s` and `measurements.lifetime_energy_wh` (`NullableMeasurement`), `vehicle_connected` (`boolean | null`), `limits.caps` (5 members, `integer | null`) and `installer.limits_rev`, `installer.system_rev` (A10, `integer`) to `State`, with descriptions from design D9 and specs `local-api`. Update every state example (`StateCharging`, `StateFresh`, `StateModeOff`, `StateClaimed`, `StateUnsavedDecrease`, `WsMessage`), including a cable-binding example. Set `info.version` to `1.1`. Verify `api/check.sh` passes [L1]
- [x] 1.2 Info additions A5–A6 (`controller`, `network`, no password field). Scan route A8, with the installer access precedence, the codes 401/409/429, 503 `busy` (also during the 10 s cool-down after a timed-out scan) and the new `ErrorScanFailed` (driver error, timeout, an answer under 100 ms), and examples (a fresh unit; a hostile SSID filtered out). The events description gets A7 ("at least every 5 s") and the `info` message A11 (a `WsInfo` variant of `WsMessage`, second message of every connection, then on change at most once per 5 s). The `/api/v1/events` client-frame line (`api/openapi.yaml` about l.503, "text and binary frames are ignored") follows the MODIFIED "Bounded clients": text frames other than the console subscription messages are ignored. The slot count follows D19: l.99 ("At most 4 concurrent HTTP connections and 3 WebSocket clients" → at least 3 HTTP connections beside at most 4 long-lived clients, WebSocket or upload), l.506 ("At most 4 clients; a fifth upgrade gets 503"), and the `fourth_client` example (l.537) renamed `fifth_client`. Verify `api/check.sh` passes and Redocly lint is clean [L1]

## 2. Domain and API crates

- [x] 2.1 `crates/evse-core`: `ChargerState` gains:
  - `caps` (the five `CapStatus` of the resolution);
  - `charge_time_s: Option<Value<u32>>` (link `elapsed_s`, stale on the status poll period);
  - `lifetime_energy_wh: Option<Value<u32>>` (link `energy.total_wh`, stale on the energy period);
  - `vehicle_connected: Option<bool>` (the F14 rule, null unless link up and the state and vflags readings are fresh).

  Verify:
  - the tests `scenario_charging_for_1_h_42`, `scenario_link_down` (`charge_time_s` keeps its value, stale), `scenario_paused_with_a_vehicle_plugged`, `scenario_unknown`, `scenario_cable_below_the_user_limit`;
  - a proptest `scenario_caps_agree_with_the_permitted_current` (F-I1) over arbitrary inputs;
  - a test that no new RAPI command is queued; the stall case (snapshot too old) is rendered by the API, task 2.2 [L1]
- [x] 2.2 `crates/api` state DTO: render A1–A4 and A10, `STATE_BUF` → 2048 B, `FRAME_BUF` follows (2128 B), and `Shown` compares the new values (the two revisions included) without their observation times. Verify:
  - the worst-case state test (every new field at its widest) fits and a one-byte-short buffer errors;
  - the contract samples validate with `api/check.sh --require-samples`;
  - `scenario_installer_data_stays_off_the_stream` (I14): every message kind rendered with the installer resources at their widest contains none of their fields;
  - `scenario_nova_stalled` (F45, F-I5): with a snapshot older than `SNAPSHOT_MAX_AGE_MS`, `vehicle_connected` is null and `charge_time_s` and `lifetime_energy_wh` are marked stale, in `GET /state` and on the stream [L1]
- [x] 2.3 `crates/api::ws`: `STATE_MAX_INTERVAL_MS` = 5000, and the `info` message (A11): second message of every connection; then, at most every 5000 ms, the session renders the document into its buffer with the `GET /info` renderer, hashes it and sends it only if the hash differs from the last one sent (no producer signal). Poll order (D16, S3 of review 0.6): first or resync state, first `info`, queued events, due state, due `info`, then the console step of `m1-debug-console`. Verify `scenario_idle_charger` (virtual clock: 20 s idle → at least 4 states per client), `scenario_information_after_connecting`, `scenario_station_signal_changes` (F-I9), a test of the poll order with a state and an `info` both due, and that the existing rate-limit tests still pass [L1]
- [x] 2.4 `crates/api` info DTO A5–A6 with a worst-case buffer test (a 32-byte SSID with JSON escapes, the longest controller strings). Verify `scenario_station_connected_access_point_down` and a test asserting that no info document contains a stored password [L1]
- [x] 2.5 `crates/api` scan route and pure reply builder. The builder is total over arbitrary SSID bytes: it drops hidden, non-UTF-8 and control-character SSIDs, removes duplicates keeping the strongest, sorts by RSSI and keeps 12. Add `scan_failed`, with the installer access precedence. Verify:
  - `scenario_hostile_ssid`, `scenario_no_session`;
  - a proptest that the reply fits its buffer and holds no filtered SSID (F-I3) for any input of up to 64 records [L1]
- [x] 2.6 `crates/api::ui`: CSP constant A9. Verify `scenario_ui_shell_policy` at L1 (the header value, and a test that fails if it contains `default-src`, `connect-src` or `style-src`) and that `scenario_ui_shell` of `http-server` still passes [L1]
- [x] 2.7 Installer revisions (A10, D17): a pure `api` revision observer (last digest, `u32` counter; increments when a new digest differs), one per resource, held on core 0. The firmware feeds it from `state_context()` (digest of `LimitsView` and of the system document, locks taken config → applier) and from the `GET installer/limits` and `GET installer/system` handlers; nothing else bumps it (`apply_pending` moves on core 1, F38). Verify the property `scenario_revision_follows_every_change` (F-I11, arbitrary digest sequences), `scenario_limits_stored_by_another_client` at L1 through the handlers (a PUT, then the staged, applied and saved steps each seen by a later `state_context` raise `limits_rev`; a system PUT raises `system_rev`; a refused PUT raises nothing), and the A → B (read by a GET) → A excursion raising the counter; the documents are copied out of the critical section and hashed outside it (a test or review note that no hash runs under `critical_section::with`) [L1]
- [x] 2.8 Read-cache reserve after `STATE_BUF` 2048 (F39): `UPGRADE_PEAK_BYTES`, `CACHE_HOT_RESERVE` and `ota::HEAP_RESERVE_BYTES` grow by about 900 B. Re-run the storage and read-cache tests (`tests/l2/test_config_storage.py`, `tests/l2/test_flash_churn.py`, the host tests of `nvs-map` and the `storage.rs` const assertions) and the OTA heap-reserve tests; record the new constants and any changed figure in design D9. Verify all green, or the failing figure explained and the reserve rule adjusted with a review [L1/L2]
- [x] 2.9 Four long-lived slots (D19, owner 2026-12-14): `api::ws::MAX_CLIENTS` 3 → 4 (`MAX_AP_CLIENTS` stays 1; the hub's slot array, `Hub::new` and the firmware `WAKE` signals follow the constant); update every test that encodes 3: `crates/api/tests/handlers/ws.rs`, `crates/api/tests/end_to_end.rs`, `crates/api/tests/handlers/contract.rs`, the hub and upload-admission tests in `ws.rs` and `firmware_update.rs`, and in `tests/l2` `test_scenario_fourth_client` → `test_scenario_fifth_client` and `test_scenario_three_websocket_clients_and_a_pause` → `four…` with 2 idle HTTP holders (`test_events.py`), plus the slots-full upload test. Print `size_of::<Option<(Interface, Occupant)>>()` once (a host test asserting an upper bound) and record it in design F41. Verify `scenario_fifth_client`, `scenario_four_websocket_clients_and_a_pause`, `scenario_upload_with_the_long_lived_slots_full` (4 streams) and the AP cap tests unchanged; add a compile-time assert `ws::MAX_CLIENTS + 3 <= STA_HTTP_TASKS` beside the AP one (`http.rs:185`); keep new shared state boxed on the heap at boot (D19 memory rule); link `release esp32`, `test esp32` and `emu esp32` and print `_stack_start_cpu0 - _stack_end_cpu0` for each (F44: 816 B and 96 B of margin before), and if `test esp32` stops linking, apply `m1-firmware-integration` D14's options in order and record the choice in design D19 [L1/L2] **Groups 1–2 done 2026-12-14: code review FIX → OK (senior-dev, two passes), safety review FIX → PASS (two passes; serve-time vehicle bound fails closed); host gate and `api/check.sh` green on a clean tree; L2 esp32s3 `smoke-pr`, events, http, installer, storage and churn tests, `api_guard.sh` 37/37; stack high-water esp32s3 20,080 B with 4 streams (classic esp32: L3, 10.5). Interim until 3.1/3.2: `info.controller` null, empty network view, scan route 404 after authorization [L1/L2]**

## 3. Firmware (`firmware/esp32`)

- [x] 3.1 Core 1 publishes the controller version (`$GV` strings) next to the snapshot. The network task exposes the station SSID, IPv4 and RSSI (read with `WifiController::rssi` every 10 s while connected, F33) and the AP SSID and client count to the info handler. Nothing is logged with a secret. Verify that both images build under the gate in force, and the L2 test of 3.5 [L2]
- [x] 3.2 Scan (design D10). A sans-IO `ScanGate` in `crates/config::wifi` decides: `busy` during a scan, a connect attempt or the 10 s cool-down after a timeout; `scan_failed` for a driver error, the 5 s timeout or a result under 100 ms; and holds a due connect attempt until a scan or the cool-down ends. The `wifi` task publishes the gate state (`idle`/`busy`, an atomic); the handler answers `busy` at once when it is not `idle` or `try_send` on the depth-1 channel fails, and bounds its wait for the one-shot reply at 6 s (then `scan_failed`). The task never leaves the channel unread (F36): the pinned connect attempt and the `RADIO_RETRY` timer each run in a `select` with the channel's receive and answer `busy` from there; inside `wait()` a request ends the wait and the scan runs from the main loop. The task never calls `scan_async` while a connect runs; scans in the mode in force (`max(24)`, 5 s bound, the future dropped on timeout); never changes the mode or the policy's timers; takes one event subscriber slot only for the scan's duration. Verify at L1 `scenario_scan_after_a_timed_out_scan`, `scenario_instant_empty_result`, `scenario_two_scans` and a retry falling due during a scan (it starts when the scan ends); a host model of the handler and task (`scenario_scan_during_a_connection_attempt` answered `busy` within one turn while a 20 s attempt runs, F-I10; a reply later than 6 s dropped after `scan_failed`); at L2 on esp-emu `scenario_scan_on_a_unit_with_no_stored_ssid` (the emulator AP returned, the emulated AP client stays associated: no `AccessPointStationDisconnected` in the console), `scenario_scan_with_a_stored_network`, `scenario_scan_during_a_connection_attempt`; also verify the request numbering: a result arriving after its handler's 6 s timeout is never returned to the next request (host model), the result slot is boxed on the heap at boot and the reply rendered into the per-request heap reply buffer (no static, no buffer held across an `.await`); link `release esp32`, `test esp32` and `emu esp32` and print `_stack_start_cpu0 - _stack_end_cpu0` for each (F44), applying `m1-firmware-integration` D14's options in order if `test esp32` stops linking; `scenario_scans_back_to_back` (L1: `busy` for 3 s after a completed scan, F-I2) [L1/L2]
- [x] 3.3 Radio policy (design D10 option A, F-I7): `config::wifi::WifiPolicy` asks for `ApAndStation` whenever the access point is up, including with no stored SSID (idle station, never `Connect`); `Radio::ApOnly` is no longer produced. `wifi.rs` `apply_radio` configures `StationConfig::default()` as the idle station when no SSID is stored (F18, F19 (2)). Update the module docs of `config::wifi` and `wifi.rs` ("no SSID: access point only") and add a cross-reference line in `m1-firmware-integration` design D10. Verify host tests `scenario_fresh_unit` (policy: AP+STA, no `Connect` ever) and that no transition applies `ApOnly`; the existing policy tests updated; an L2 boot test on a blank NVS: the emulated AP client associates and stays associated, and the radio log shows AP+STA. If probe 0.3 selects a fallback of D10, this task is rewritten first [L1/L2]
- [x] 3.4 Size gates (design D13, owner Q1): `build.rs` fails the build when the embedded UI gzip total exceeds 61,440 B, printing the size; the compressor chosen by probe 0.9 (`zopfli` build-dependency, no `build-override` needed, D13) lives in one source file `include!`d by `build.rs` and by a workspace host test `scenario_ui_over_the_size_budget` over `firmware/esp32/ui/*` (the CI gate, D13). `build.sh`: `test` and `emu` images gated at 1,474,560 B, `release` kept at 1,074,560 B, `NOVA_SIZE_GATE` still lowering either. Update `AGENTS.md` (commands row), `firmware/esp32/README.md` and the `build.sh` header comment. Verify:
  - `scenario_oversized_ui` (the guard refuses a 70 KB incompressible dummy UI);
  - `scenario_test_image_with_the_full_ui` (a `test esp32s3` image above 1,074,560 B builds and prints the 1,474,560 B gate);
  - `check-guard.sh` exits 0, with an oversized image of each kind still refused [L1]
- [x] 3.5 L2 tests in `tests/l2`:
  - the new state and info fields on the `test esp32s3` image, the `info` message as the second stream message, and `installer.limits_rev` rising after an installer PUT;
  - `scenario_idle_charger` on the real stream;
  - the scan returning the emulator AP;
  - 12 consecutive scans (each as soon as the 3 s spacing allows) during a simulated charge: RAPI worst gap and heartbeat pulse spacing from the relay timestamps and `/debug/stats`, within the no-scan figures plus 100 ms;
  - `busy` during a connect attempt;
  - the CSP header on `/` and on an error under a UI path;
  - heap low-water with 4 WebSocket clients and 3 concurrent state GETs (`/debug/stats`), recorded against the F9 floor (task 3.6 does the full D19 measurement).

  Verify `tests/l2/ci-run.sh nova smoke` is green and the heap figure is recorded in design D9 [L2]
- [x] 3.6 Heap with four long-lived slots (D19), L2 on the `test esp32s3` image, station only, then AP + 1 AP client: `/debug/stats` free heap and `min_free` idle, with 1, 2, 3 and 4 open streams (each figure 6 s after the last change), then with 4 streams and an installer upload refused 503 `too_many_clients`, then with 3 streams and an upload running (one slot each); also the `firmware-runtime` flood scenario re-run with 4 WebSocket sessions (worst RAPI gap and heartbeat). Record the table in design D19 against the arithmetic there, `HEAP_FLOOR_BYTES` and `CACHE_HOT_RESERVE`; classic ESP32 at L3 is task 10.5. Verify the figures are recorded and every refusal was a 503, never a reset or a panic [L2]
- [x] 3.7 ICMP echo reply (owner confirmed 2026-12-14): enable embassy-net's `auto-icmp-echo-reply` for both stacks (+496 B measured in probe 0.3). Verify `scenario_ping_through_the_access_point` at L2 if esp-emu routes ICMP (else L3, task 10.7), both images build under their gates, and the size delta is recorded in design D13 [L1/L2] **Group 3 done 2026-12-14: code review senior-dev (3.1–3.3) and rust-dev (3.4–3.7) FIX → OK, safety review FIX → PASS; owner chose no idle-station fallback (10.7(a) blocking); host gate, `api/check.sh` and both gate builds green on a clean tree; L2 esp32s3 `smoke-pr` and targeted files green, single-core twelve-scans green; full suite left to the nightly (owner); the 4-session flood soak and every silicon row stay with 10.5/10.7 [L1/L2]**
- [x] 3.8 AP connections refused beside an open stream (L3 2026-12-15, design F48 (b)): with one events stream open through the AP, most new HTTP connections through the AP are refused at once (RST), with none open all succeed; the stream holds one of the 2 `AP_HTTP_TASKS` and a connection just closed is not listening again in time. Raise `AP_HTTP_TASKS` (and its `StackResources`) or re-listen at once on close, measure the heap cost against D19, and add an L2 scenario: one stream through the AP plus 10 sequential short connections, none refused. Verify at L3 by re-running 10.7(b) [L1/L2/L3] **Fix 2026-12-15 (93b3ac9): `AP_HTTP_TASKS` 2 → 3, classic `MAIN_BYTES` −4 KB (4 tasks fail the 32 KB core-0 stack floor; one task ≈ 3.8–4.0 KB of statics); core-0 stack release 33,280 B (margin 512 B), test 32,928 B (margin 160 B); `release esp32`, `test esp32`, `test esp32s3` link; L3: 10/10 requests with a stream open through the AP (was 0–4/10). L2: `test_scenario_websocket_clients_over_the_access_point_and_a_pause` sends 10 short requests 0.3 s apart beside the session; it fails on the 2-connection image (first request reset) and passes with 3 (esp-emu re-listens slower than silicon: back to back, even 3 connections refuse there)**

## 4. UI foundation (`web-ui/`)

- [x] 4.1 Scaffold `web-ui/`:
  - Svelte 5, Vite, TypeScript;
  - one runtime dependency, `svelte`. Dev dependencies, each justified in `web-ui/README.md`: `vite`, `@sveltejs/vite-plugin-svelte`, `typescript`, `svelte-check`, `vitest`, `@testing-library/svelte`, `jsdom`, `axe-core`, `@playwright/test`, `yaml`;
  - `npm run build` writes exactly `index.html` and `app.js` into `firmware/esp32/ui/` (D1): Vite 8 `build.rollupOptions.output.codeSplitting: false`, `css: 'injected'`, `tokens.css` imported with `?inline` and injected once at start (fallback: a generated `:global` block in the root component, if Vite emits a CSS file, F35);
  - lockfile committed; README with commands.

  Verify two clean builds are byte-identical, `scenario_design_tokens_add_no_asset` (exactly two files, a token applied in a Playwright check) and the size line is printed [L1]
- [x] 4.2 CI job `ui` in `.github/workflows/ci.yml`: `npm ci`, `npm run check` (svelte-check and the lints), `npm test`, build, `git diff --exit-code firmware/esp32/ui`, exactly two files, and a zlib-9 size line for early feedback (not the gate: the gate is the host test of 3.4, which uses the firmware's compressor, D13). Add the commands row to `AGENTS.md`. Verify the job is green on the branch and the documented command runs as written [L1]
- [x] 4.3 Lints, run by `npm run check`:
  - no literal user-visible text in components, text nodes or text attributes (Svelte AST walk; `scenario_literal_text_in_a_component`);
  - no `{@html}` anywhere (I11);
  - `localStorage` used only by the preferences module, with the keys `nova.lang` and `nova.theme`;
  - no `sessionStorage`, IndexedDB or `document.cookie` (I4).

  Verify each lint fails on a fixture that breaks it [L1]
- [x] 4.4 `tokens.css` with light and dark sets, an ink token per text-on-colour pair, and a contrast script over the declared pairs (4.5:1 text, 3:1 large text and graphics). Verify `scenario_token_pair_under_aa` fails on a fixture pair and passes on the real tokens in both themes [L1]
- [x] 4.5 i18n (D11):
  - the `t(key, params)` module, plural keys through `Intl.PluralRules`, missing-key fallback;
  - `en.json` and `fr.json` (no `$meta`, no language-pack loader or validation in v1);
  - a test that both files hold the same key set.

  Verify `scenario_missing_french_key` (fr → en → key) and every plural key rendered at 0, 1 and 2 in both locales (French puts 0 in `one`, F26) [L1]
- [x] 4.6 Fake API, as follows:
  - a script extracts the OpenAPI examples into fixtures;
  - derived variants cover link down, stalled, syncing, stale measurements, every `paused_by`, fault, every warning, `unclaimed` and `recovery_required`;
  - the variants are written as samples and validated by `api/check.sh`;
  - the `fetch` and `WebSocket` fakes are scriptable (silence, close, 503 `too_many_clients`, 504, network error, delayed GET), send `info` messages and console messages, record the client's subscription frames, and fail a test on two overlapping HTTP requests (I13). A refused or failed upgrade is exposed exactly as a browser exposes it (F37): an `error` event then `close` 1006, no status; the fake has no way to pass a 503 to the page.

  Verify that `api/check.sh <samples>` passes on every fixture and that the fake's own tests pass [L1] **Group 4 done 2026-12-14: code review (web-ui-dev, sonnet) FIX → OK after two passes (lints on syntax trees, browser-faithful WebSocket fake, hex and placeholder checks, `<noscript>`); `npm ci`, check, 77 tests, two byte-identical builds, `fixtures:check` 43 samples and local Playwright green; UI 14,171 B gzip [L1]**

## 5. Data and connection layer (D2–D4)

- [x] 5.1 API client: JSON requests with the exact media type, error decoding to codes, a bearer header for installer calls from an in-memory token only, and one request in flight page-wide (a queue; re-reads coalesced and last; a queued command dropped when the health layer stops allowing commands, I13, I16). Verify `scenario_token_never_persisted` (storage, cookie and URL inspected after a login flow), `scenario_two_actions_through_the_access_point` and `scenario_queued_command_after_a_connection_loss`, `scenario_login_fields_after_sending` and a credentials test (I19): after a login, a PIN change, a system PUT with a password and an AP-password PUT, no URL, storage area, cookie, console line or DOM field holds any of the values [L1] **Done 2026-12-15 (web-ui-dev, reviewed by the coordinator): `web-ui/src/lib/api.ts`, `ApiClient({ allows(kind) })` with kinds read/command/installer and `revalidate()` for 5.4/5.5 to plug in (5.4 maps each health state to the kinds it allows); installer POST/PUT default to a `{}` JSON body (Nova answers 415 without the media type); 11 tests in `web-ui/test/api.test.ts` named after the scenarios, UI gate green, bundle unchanged (not imported yet) [L1]**
- [x] 5.2 Connection store (`senior-dev`): **Done 2026-12-15 (GPT agents: implemented by Sol, reviewed by Astra; coordinator spot check and UI gate): `createConnection()` in `web-ui/src/lib/connection.svelte.ts` handles boot, health, stream resync, refusal, page lifecycle, exclusive uploads (`ApiClient.whenIdle()`) and console cursors. All 14 scenarios covered by 39 connection tests, 141 UI tests green, bundle unchanged (not imported yet) [L1]**
  - boot sequence GET state → stream on the page scheme; the GET state greyed with every control disabled until the first stream state (I1); `info` taken from the stream (no `GET /info`);
  - a stream state replaces the view, and a late GET is discarded (I6);
  - 12 s silence or close → lost; backoff ≤ 10 s with jitter; immediate retry on `visibilitychange` and `online`;
  - the upload window (D2, I20): from the page's own close before an upload until it ends, no reconnect trigger acts (close, visibility, `pageshow`, `online`, backoff); one reopen after it;
  - the stream closes after 60 s hidden and at once on `freeze` or `pagehide`, and reopens on `resume`, `pageshow` or visible;
  - the refused-stream inference (D2, F37): an upgrade failure within 5 s of an HTTP response reads as refused by a reachable Nova, else as no connection; one failure within 3 s of the page's own close retried at once without a message;
  - the console subscription API for the developer zone (D16): `subscribe(cursor | null)`, `unsubscribe()`, the subscription frame re-sent after every (re)connect with the last `next` and `boot`.

  Verify the tests `scenario_normal_start`, `scenario_page_served_behind_a_tls_proxy`, `scenario_resync_state_after_a_slow_period`, `scenario_late_boot_response`, `scenario_nova_restarts_silently`, `scenario_live_after_a_keepalive`, `scenario_reconnect_after_a_nova_restart`, `scenario_forgotten_tab` (with a `freeze` variant), `scenario_fifth_viewer`, `scenario_unit_down_at_reconnect`, `scenario_reopen_after_an_upload_refusal`, and `scenario_console_without_polling` (store side: the frame re-sent after a reconnect), on a virtual clock, `scenario_before_the_first_stream_state` and `scenario_phone_back_online_during_an_upload` [L1]
- [x] 5.3 Build check: the first `info` message after the page load sets the reference `build`; a later `info` with another `build` reloads the page. Verify `scenario_firmware_changed_while_the_page_was_open`, that an identical build does not reload, and that no `GET /info` is sent [L1] **Done 2026-12-15: `web-ui/src/lib/build-check.ts` (`createBuildCheck(reload)`, `onInfo` for every stream `info`, one reload at most; 5.2 feeds it), 3 tests in `web-ui/test/build-check.test.ts`, UI gate green, bundle unchanged (not imported yet) [L1]**
- [x] 5.4 Health derivation (D3) as a pure function of (connection, latest state), with the display rules. Verify: **Done 2026-12-15: `web-ui/src/lib/health.ts`: `deriveHealth(connection, state, now)` (layer, banner i18n key, `currentHidden`, `allowedMaxMa`, its tone, greyed-as-of time, charge commands, installer actions), `measurementView`, and `allowsRequest(health, kind)` for 5.1's `allows` hook (no stream: nothing; link loss, stall or syncing: reads and installer only). 11 tests in `web-ui/test/health.test.ts` on the contract fixtures; the property test enumerates all 168 link × status × mode × stream combinations (no property library in the tree). Banner strings land with the screens (group 6) [L1]**
  - one test per D3 row;
  - `scenario_rapi_link_cut_during_a_charge`, `scenario_core_stalled` (no ampere value from the limits, F45), `scenario_stale_current`, `scenario_unplugged_with_a_16_a_user_limit` (I5);
  - a property test that `link ≠ up`, a stall or `syncing` never yields a limits current figure or an enabled charge command, and always leaves the installer actions enabled when connected (I2, owner S1);
  - `scenario_installer_actions_during_a_link_loss` [L1]
- [x] 5.5 Command runner (`senior-dev`): **Done 2026-12-15 (GPT agents, implemented by Sol and reviewed by Astra). `createCommandRunner(connection)` in `web-ui/src/lib/commands.svelte.ts` tracks one command per control, confirms from later stream states within 5 s, clears pending work on reconnect and gates manual retries after uncertain outcomes. All 38 command tests and 179 UI tests pass, bundle unchanged (not imported yet) [L1]**
  - one request in flight per control;
  - confirmation predicates (D4 table) and the 5 s timeout;
  - pending commands cleared on reconnect;
  - error mapping, with no automatic re-send and the retry gated on a later state (I3, I9).

  Verify `scenario_pause_confirmed`, `scenario_change_made_by_another_client`, `scenario_pause_times_out`, `scenario_resume_too_soon`, a network error after send, and a test that the fake API never receives a second identical request without a user action, `scenario_off_while_charging` and `scenario_stay_paused_during_the_minimum_off_time` (I18) [L1]

## 6. Charge screen (D5)

- [x] 6.1 Layout: **Done 2026-12-15 (3e9d9ed, implemented by Sol and reviewed by Astra). The Charge screen shows health, binding constraint, permitted current, estimated power and session facts with a local charging clock. The five named scenarios across 6.1 and 6.2 pass [L1].**
  - status card;
  - banner (levels with symbol and words, binding first, "+N");
  - allowed-maximum block (`permitted_ma`, colour rule);
  - fact tiles (session energy, charging time with its local tick, measured current, the "≈ kW" estimate);
  - the duration formatter.

  Verify `scenario_cable_limit_below_the_user_limit`, `scenario_fault_after_a_session`, `scenario_long_session`, `scenario_fault_in_mode_normal` [L1]
- [x] 6.2 Main button (D5 table) and the mode selector (sized for 4 modes). Verify `scenario_automatic_resume_pending`, one test per table row, and that no state renders a clickable placeholder; the "Stopping…" row (mode `off`, status charging) is not clickable [L1] **Done 2026-12-15 (3e9d9ed, implemented by Sol and reviewed by Astra). All D5 rows use the command runner or show no action. The four-mode layout and noninteractive stopping state pass review. 210 UI tests pass and two builds match at 32,534 B gzip (zlib-9) [L1].**
- [x] 6.3 Limit control: **Done 2026-12-16 (8c660d7, Sol and Astra). The draft, permanent and timed limits, clear, clamp, clock and link checks pass [L1].**
  - draft, − / +, slider from 6 A to the installer maximum with the allowed-maximum and installer-maximum marks;
  - permanent or temporary, temporary disabled without the clock;
  - clear temporary;
  - the session-limit tab marked "Planned";
  - the clamp notice.

  Verify `scenario_lower_the_limit_during_a_charge`, `scenario_clock_not_set`, that a state arriving during an edit leaves the draft unchanged, and that the allowed-maximum mark is absent while `link ≠ up` (I17) [L1]
- [x] 6.4 Details panel (desktop) and sheet (phone): focus trap, Esc, the list of every cap and gate, values with source and age. Verify the list renders every cap of a fixture with all five caps, keyboard close, and `scenario_details_during_a_link_loss` (caps by name without values, allowed maximum "—", no ampere value from the limits on screen: I2, I17) [L1] **Done 2026-12-16 (8c660d7, Sol and Astra). All caps and gates, lost-link masking and keyboard behaviour pass. 221 UI tests pass. Two builds match at 39,829 B gzip with zlib-9 and 38,342 B with the firmware compressor [L1].**
- [x] 6.5 No-scroll matrix (Playwright, Chromium, Firefox, WebKit, against the fake API) and the accessibility checks. Matrix: 360×640, 390×844, 430×932, 1280×720, 1920×1080 × FR/EN × light/dark × every status and health row × all warnings at once. Also run axe in both themes, check symbol and words per level in greyscale, and check reduced motion. Verify `scenario_smallest_phone_french_all_warnings`, `scenario_greyscale_reading` and `scenario_reduced_motion` [L1] **Done 2026-12-16 (Sol and Astra). All 105 Playwright tests pass in Chromium, Firefox and WebKit across seven sizes, including 390×740 and 1366×768. The suite covers all eleven warnings, axe, keyboard focus, greyscale and reduced motion [L1].**
- [x] 6.6 Size checkpoint (D13): with the Charge screen done, project the gzip total of the whole v1 UI (the built Charge screen plus an estimate per remaining screen from its component count, using the probe 0.1 figure of about 1.9 KB gzip per small component) against 61,440 B. If over, apply the ordered fallbacks of D13 (first: the active locale fetched through the request queue instead of bundled) or take the third to the owner. Verify the projection and the decision are recorded in design D13 [review] **Done 2026-12-16: measurement and projection by Astra and Sol (cfb9974, 0a9c31f); 49,904 B measured after 7.3; owner decision option A: UI kept in the image, UI gate 92,160 B, image bound 80 % of the slot (release 1,172,864 B, test and emu 1,572,864 B), recorded in D13 and in `m1-firmware-integration` Q3a [review]**

## 7. Settings, installer, Wi-Fi, update, developer zone (D6, D8, D10)

- [x] 7.1 Navigation (tab bar under 900 px, sidebar above), with History and the MQTT, Home Assistant, Load shedding and Solar placeholders. Verify `scenario_open_a_planned_section` and keyboard navigation [L1] **Done 2026-12-16 (e26a59a, owner-approved preview). The bottom bar becomes a sidebar at 900 px. Keyboard navigation, planned pages, preferences and the Charge fit matrix with navigation pass across eight sizes and three browser engines. [L1].**
- [x] 7.2 Status section: live parts from the state and from the latest `info` message; no request, no refresh control. Verify `scenario_open_status` (no request at all) and `scenario_network_changes_while_status_is_open` [L1] **Done 2026-12-16 (e26a59a, owner-approved preview). Status uses the existing stream, including live RSSI changes, without another request. Stale values, missing data and warnings are covered. 227 UI tests and 123 browser tests pass. Two builds match at 45,765 B zlib-9 and the host gate reports 43,890 B of 61,440 B. [L1].**
- [x] 7.3 Installer access: **Done 2026-12-16 (5ae4e86). PIN login, lockout, recovery, change and logout cover lost replies and session expiry. Auth requests time out after 15 s. 243 UI tests and 126 browser tests pass. Two builds match at 49,388 B zlib-9 and the host gate reports 47,273 B of 61,440 B [L1].**
  - login with the host shown for extra names;
  - lockout countdown;
  - `recovery_required` text;
  - Lock (logout);
  - 401 → login with "Session ended";
  - PIN change: a lost answer says the PIN in force is unknown, asks the user to log in with either PIN, typed by the user (no stored PIN, no automatic login), and warns about the lockout count; fields cleared after sending;
  - Lock: the token is dropped even when logout fails, with "the session ends within 10 min at the latest".

  Verify `scenario_lockout`, `scenario_recovery_required`, `scenario_token_never_persisted` (installer pages), and the two lost-answer cases above (failure-mode rows "PIN change" and "Lock") [L1]
- [x] 7.4 Installer resources: **Done 2026-12-16 (7a0d17a, c2078a4). Sol implemented installer resources and confirmations, reviewed by Astra. 280 UI tests and 4 installer Chromium checks pass. Two builds match at 59,767 B zlib-9 [L1].**
  - limits, with `saved: false` shown as "applied, not saved yet";
  - system, with the extra host names editor (client check of the `m1-api-v1` D9 rules, the warning about names the owner does not control, the router-name hint, the reverse-proxy note);
  - AP password;
  - restart;
  - factory reset with the PIN and a typed confirmation.

  - live updates (D17): re-read on a revision change and once after every reconnect, never over a draft ("changed on the unit" notice); no refresh control.

  Verify `scenario_factory_reset`, a 422 `invalid_field` shown on its field, that nothing is sent before confirmation (I10), `scenario_limits_changed_by_another_installer`, `scenario_value_edited_while_it_changes_on_the_unit` and `scenario_reconnect_with_an_installer_page_open` (I15), `scenario_commissioning_during_a_link_loss` and `scenario_installer_maximum_stored_during_a_stall` (D3 texts; the actions stay enabled with `link: down` and during a stall, owner S1); the AP password and factory-reset PIN fields cleared after sending (I19) [L1]
- [x] 7.5 Wi-Fi section: status from the latest `info.network`, the scan list (signal, open/secured), manual SSID, password, `GET` + `PUT /installer/system` keeping the other fields, and the "applies at restart" note. Verify `scenario_scan_busy`, `scenario_scan_failed` (never "no network found") `scenario_hostile_ssid` (the SSID rendered as text, no script runs under the CSP in Playwright), and the section usable with `link: down` (owner S1); `scenario_wi_fi_network_changed_without_a_new_password` (no `wifi_psk` member unless a new one was typed; the field cleared after sending, I19) [L1] **Done 2026-12-16 (33a76bf). Sol implemented Wi-Fi and the shared system resource, reviewed by Astra. 264 UI tests and 13 Chromium checks pass, including hostile SSIDs under CSP. Two builds match at 53,278 B zlib-9 [L1].**
- [x] 7.6 Firmware update page: **Done 2026-12-16 (6936639, a9116fd). Sol implemented the update page, Astra reviewed it and corrected refusal feedback. 294 UI tests and the Chromium update scenario pass. Two builds match at 64,548 B zlib-9 [L1].**
  - descriptor read from bytes 32–288;
  - PIN step-up;
  - the foreign dialog with both maximums;
  - stream closed and its `close` event awaited before the upload, one retry after 1 s on 503 `too_many_clients`, upload progress, "Restarting";
  - the version after reconnect, or the rollback message.

  Verify `scenario_update_through_the_access_point` (the fake asserts the stream was closed before the upload), `scenario_rolled_back`; the page stays enabled with `link: down` and during a stall, and a server refusal (e.g. the vehicle check) is shown from its code (owner S1); the fake asserts no upgrade attempt between the page's close and the end of the upload, with `online` and `visibilitychange` fired during it (I20) [L1]
- [x] 7.7 Developer zone shell: a slot for the console view of `m1-debug-console` 6.1 (built there, not here) that receives the store's console subscription (5.2), `info.flash_erases` and the build from the `info` message. Verify `scenario_developer_zone_without_a_session` and `scenario_console_without_polling` (no HTTP console request in 60 s; resubscription with the last cursor after a reconnect) with a stub console component [L1] **Done 2026-12-16 (cf810c2, 70a6296). Sol implemented the developer shell and console subscription, reviewed by Astra. 296 UI tests pass including the sessionless and reconnect scenarios. Two builds match at 65,392 B zlib-9 [L1].**
- [x] 7.8 Warning badges and their detail, with the `ap_password_default` action. Verify `scenario_default_access_point_password`, and that the Charge screen height is unchanged with every warning (shared with 6.5) [L1] **Done 2026-12-16 (67fb0bd, d59ed16). Sol implemented warning badges and the shared AP password action, reviewed by Astra. 300 UI tests and 96 Charge matrix cases pass across Chromium, Firefox and WebKit. Two builds match at 66,718 B zlib-9 [L1].**

## 8. First run (D7)

- [x] 8.1 Setup flow, driven by the state:
  - welcome;
  - PIN creation and login;
  - optional AP password;
  - installer maximum;
  - Wi-Fi;
  - confirmation with the address before "Restart now".

  It resumes after a reload: on a claimed unit, not commissioned → the installer maximum step, commissioned without a stored SSID (`GET /installer/system` after login) → the Wi-Fi step (D7). Verify `scenario_fresh_unit`, `scenario_reload_mid_setup`, a claimed and commissioned unit with an SSID showing the normal UI and `scenario_setup_without_internet` (no request to another host in Playwright) [L1] **Done 2026-12-16 (c2599ff). Sol implemented first-run setup and server-driven resume, reviewed by Astra. 303 UI tests and 5 Chromium cases pass, including offline setup. Two builds match at 69,982 B zlib-9 [L1].**
- [x] 8.2 Refused-claim warning and the commissioning warning (I10, I12). Verify `scenario_someone_claimed_first`, `scenario_vehicle_plugged_during_setup` (warning visible, nothing sent before confirmation), and the commissioning step with `link: down` (vehicle presence unknown in the warning, the D3 "saved, used when the controller answers" text); a 409 `pin_already_set` followed by a successful login with the same PIN continues setup without the takeover warning (a lost answer or a browser re-send, F47) [L1] **Done 2026-12-16 (314559c). Sol implemented refused-claim recovery and commissioning warnings, reviewed by Astra. 311 UI tests, 5 Chromium setup cases and 96 Charge matrix cases across three engines pass. Two builds match at 70,613 B zlib-9 [L1].**

## 9. Integration

- [x] 9.1 Playwright (Python) smoke in `tests/l2` against the emulated unit. Steps: **Done 2026-12-16, 66c05ad: `tests/l2/test_ui_smoke.py` (Python Playwright 1.66.0, Chromium headless, host-resolver mapping so Host and Origin are a LAN client's; the 7 steps, no request to another host, no `/api/v1/console` request, `{"console":null}` on close); 4 of 4 runs green (≈ 115 s each), `ci-run.sh nova smoke-pr` 7 of 7; `ci-run.sh` installs Playwright and Chromium for the whole esp32s3 suite, so the nightly `nova smoke` runs it (first nightly to confirm); a step-4 flake fixed in the test (the strip shown for less than a poll) [L2]**
  1. load the UI from the image;
  2. check the live state;
  3. pause round trip;
  4. a Nova restart shows "no connection", then reconnect and resync;
  5. a RAPI link cut shows the controller fault with no current figure;
  6. check that the two faults differ;
  7. open the developer zone: console lines arrive over the stream, and no `/api/v1/console` request is made (after `m1-debug-console` group 4; skipped with a reason before).

  Document the extra L2 dependency in `tests/l2/README.md`. Verify the test is green on `ci-run.sh nova smoke` [L2]
- [x] 9.2 The final bundle is in `firmware/esp32/ui/`. `release esp32` and `test esp32s3` build under their gates. Record the UI gzip total, the image sizes and the headroom in design D13. Verify both builds and the CI `ui` job are green [L1] **Done 2026-12-16, 273b521 (tree 446b80c): bundle stable; UI 74,813 B zlib-9 (71,694 B embedded) of 92,160 B; release esp32 1,076,304 B (headroom 96,560 B), test esp32s3 1,129,152 B (headroom 443,712 B); recorded in design D13 "Measured, task 9.2" [L1]**
- [x] 9.3 `safety-reviewer` diff review of groups 2, 3 and 5, and of the command-sending screens of 6–8. Verify a recorded verdict OK, or FIX items resolved [review] **Done 2026-12-16: safety-reviewer FIX at a9f5330 (medium: no timeout on command and read requests, so a command clicked after a reconnect could go out minutes later behind a dead request; medium: the takeover warning cleared by a later 429 or network error; nits: commissioning tick kept after the warning changed, an unanswered factory reset re-enabled at once), fixed in a25be80 and 38ebc41 (abort per request kind, command 10 s, read and installer 15 s, factory reset 25 s; both claim refusals latched until a successful login or a real `pin_status` change); re-passes FIX (401 refusal not latched) then OK at 38ebc41; 342 UI tests green [review, L1]**

## 10. Hardware (owner, L3)

- [ ] 10.1 First run on a phone over the AP of the 4 MB board:
  - page load with the stream open (2 connections, F5);
  - claim, AP password, installer maximum (vehicle plugged: warning, then charging after about 60 s);
  - scan and pick (the phone stays associated, D10), restart;
  - the new address answers.

  Verify every step on Safari iOS or Chrome Android [L3] **Triage 2026-12-16:** open, run on the 4 MB board with the simulator through `nova-rapi-relay` (the plugged vehicle is simulated). **Moved to `v1-real-charger-validation` task 3.1 (owner decision 2026-12-16).** Part moved: the warning then charging after about 60 s with a real vehicle.
- [x] 10.2 Controller link loss with a real controller (RAPI cable cut during a charge): controller fault, no current figure, greyed values with their age, charge commands disabled while the installer pages stay usable; recovery when reconnected. Verify on the phone and on desktop [L3] **Triage 2026-12-16:** open part, no vehicle: the UI checks on the 4 MB board with a relay `cut` during a simulated charge. **Moved to `v1-real-charger-validation` task 1.2 (owner decision 2026-12-16).** Part moved: the RAPI cable cut during a real charge on a real controller. **UI part done 2026-12-17 (owner, desktop browser, 4 MB board on image `201d38b.uiota1`, relay `cut 60` at 11:58:05 during a simulated 16 A charge):** banner "Le contrôleur de charge ne répond pas", no current figure, energy and charge time greyed with their age, charge limit "unavailable", installer pages usable; the API showed `link: down`, status `unknown`, gates `controller_fault` and `heartbeat_unavailable` from about 15 s; the relay's heartbeat fallback fired (6 A, trigger 2). After the cut: link up, charging, fresh current, gates clear, `$SC 16 V` restored; the owner saw everything come back. Owner finding: the empty hero figures in that state ("maximum autorisé", "limite choisie", "puissance estimée" with dashes) look untidy; follow-up 10.9.
- [x] 10.3 OTA from the UI on the 4 MB board through the station, and once through the AP. Check progress, restart, the new version, and the page reloading itself. Verify every step [L3] **Triage 2026-12-16:** open, no vehicle needed (4 MB board). **Done 2026-12-17 (owner, Android Chrome, 4 MB board, test images built from 201d38b with suffixes `uiota1`/`uiota2`):** through the station, 7348bfe → `uiota1`: progress, restart, page reloaded by itself, version `0.0.0 · 201d38b.uiota1`. Through the AP (station SSID set to an absent network): `uiota2` installed, then the Wi-Fi set back and Nova restarted from the UI. The board came back on `uiota1` with no `last_update_failed` warning; not reproduced: the agent re-ran the station path with the full log (`uiota2` marked valid 32.5 s after boot, still `uiota2` after a restart), then the owner re-ran the AP path (`uiota2` → `uiota1` through the AP, Wi-Fi set back, restart): the board stayed on `uiota1`, no warning. The first AP run is put down to a wrong file or step on the phone (the owner first picked a bad copy of the image, which the UI refused with "no valid ESP32 app descriptor"). During the run the owner asked for a restart button beside "applies at the next restart" (10.8) and for Wi-Fi changes without a restart (`m1-setup-network` 0.7).
- [ ] 10.4 Phone asleep for 5 min with the UI open, then woken: "no connection" then resync within 15 s; the tab hidden for 60 s closes its stream (a real `visibilitychange`, F26), a frozen or back-forward-cached tab closes it at once (`freeze`, `pagehide`), and both reopen when shown; both themes readable in sunlight and at night. Verify on Safari iOS and Chrome Android [L3] **Triage 2026-12-16:** open, no vehicle needed (any board on the LAN, the test charger included). **Partial, L3 2026-12-17 (owner, Chrome Android, test charger, image 7a0cda4):** woken after sleep with the UI open, the page reconnects by itself, but only after a countdown ("retry in 8, 7, 6…"): the immediate attempt failed while the phone's Wi-Fi came back and the next wait kept the rung of the outage. Fixed in 2e5a399 (visible, pageshow, resume and online restart the ladder at its 1 s rung; L1 test `restarts the retry ladder at 1 s …`). Safari iOS moved to `v1-real-charger-validation` 5.1 (owner 2026-12-17: no iPhone on the bench). Re-run on image 8e09896 (owner, same day): a tab woken from sleep reconnects at once, no countdown. Still open: the 60 s hidden close, and both themes in sunlight and at night.
- [x] 10.5 Free heap 60 s after boot with station, AP, one AP client and the UI open (stream connected) ≥ 80 KB; then with 4 open streams (D19), free heap and `min_free` recorded; and the release image size recorded. Verify the figures are in design D13 and D19 [L3] **Done 2026-12-15 (design D13, D19): station only 1 stream ≥ 102 KB free, 4 streams `min_free` 85,288 B; AP only 1 stream `min_free` 88,920 B; release esp32 996,096 B. The AP never runs beside a connected station, so the two halves were measured apart**
- [x] 10.6 `charge_time_s` on a v8.x controller, if one is available on the bench: plug, charge, pause, resume, unplug. Record whether the counter holds while paused and resets on plug-in as on v9 (F11). Verify the result is in the F-table [L3] **Moved to `v1-real-charger-validation` task 3.2 (owner decision 2026-12-16).**
- [x] 10.7 Scan rows not covered by probe 0.3 (owner, 4 MB board): (a) **blocking before release** (owner 2026-12-14): a unit with no SSID stored, AP+STA with the idle station: the phone stays associated from boot and the AP stays on its channel; (b) a scan with the UI open through the AP: the HTTP keep-alive and the WebSocket survive; (c) a scan with the UI open through the station: station-side TCP and WebSocket survive; (d) 10 or more consecutive scans during a charge on the bench controller: RAPI worst gap and heartbeat pulse spacing from `/debug/stats`; (e) ping through the AP and the station (task 3.7, if confirmed); (f) a phone joins or leaves the AP during a scan: `info.network.access_point.clients` is right after it (the scan window of D10's known residual). Verify the results are in design F48 and D10, and that a failed row applies the D10 table's fallback [L3] **Done 2026-12-15 (design F48): (a) no SSID from boot, the client stayed associated across a restart; (b) after task 3.8, 10/10 scans, stream kept, no refused connection (before 3.8 the AP refused most connections beside a stream); (c) station, stream kept; (d) 10 scans charging, RAPI worst gap 1105 ms, `$SY` every 10.0 s; (e) ping through the AP (about one lost per scan, the scan's off-channel time) and the station; (f) count right after a join and a leave during a scan. D10 option A kept, no fallback applied**

- [x] 10.8 "Restart now" beside the "applies at the next restart" notice (owner request 2026-12-17, after the 10.3 run through the AP: the Wi-Fi change waited for a restart and the restart action was in another section). Where `InstallerSystem` and `WifiEditor` show `system.saved_restart` or `system.applies_restart`, offer the existing restart action (`InstallerActions only="restart"`: same confirmation, same `POST /api/v1/installer/restart`, same "restarting" follow). No new route, no new API field. Interim: change `m1-setup-network` makes a Wi-Fi change apply without a restart. Verify: an L1 test per form that the button appears with the notice and sends the restart after its confirmation, `npm run check && npm test && npm run build` pass and the gzipped UI stays under the 92,160 B gate [L1]
  Result: restart button shown after save under both forms (not nested in the form; hidden in setup wizard), 2 L1 tests, check+test+build pass [L1]

- [ ] 10.9 Hero without figures (owner finding 2026-12-17, 10.2 run): when the health layer has no figure to show (controller link `down` or `unsupported`, Nova stalled, syncing: `currentHidden` and no `allowedMaxMa`), the hero shows only the status block (symbol, title, explanation) across its width; the "allowed maximum", "chosen limit" and "estimated power" labels with dashes are not rendered. Phone and desktop layouts; both themes; the other states unchanged. Verify: an L1 test that link `down` renders none of those three labels and the healthy state still renders them; `npm run check && npm test && npm run build` pass, gzipped UI under 92,160 B [L1], then the owner looks at a relay `cut` on the 4 MB board [L3]

## 11. Cross-change follow-up

- [x] 11.1 After the branch `console-g2` is merged into main: apply design D18 to `openspec/changes/m1-debug-console/` (proposal, design D2–D4, D9, D10, failure modes, risks, open questions; the spec requirements and scenarios listed there; tasks 3.1, 3.2, 3.4, 4.1–4.4, 5.1, 5.4, 6.1, 6.2), without touching its groups 1–2 or any command, guard or safety text. Verify `openspec validate m1-debug-console --strict` and `openspec validate m1-web-ui --strict` pass, and that `grep -n "GET /api/v1/console\|polls\|polling" openspec/changes/m1-debug-console` finds only the rejected-option lines; the edited `m1-debug-console` task 3.2 carries the F-I12 property test of the subscription parser (arbitrary ≤ 125 B frames: non-UTF-8, binary, continuation, non-FIN, huge `after`, malformed `boot`; no panic, only the three forms accepted; 126 B closes with 1009) [review] **Done 2026-12-16 (Sonnet agent, reviewed by the coordinator): D18 applied to the four `m1-debug-console` files (transport = console subscription on `/api/v1/events`, ADDED "Console messages never delay the charger state", F-I12 parser property test in its task 3.2); both changes validate strictly; the grep finds only the rejected option B line, the kept scenario name `scenario_polls_are_visible` and RAPI link polls [review]**

## Workflow follow-up

- The console view itself is `m1-debug-console` task 6.1. It plugs into the developer zone of 7.7 and streams through the store of 5.2 (D16); its transport edits are task 11.1.
- Archive after `m1-api-v1` and `m1-firmware-integration` (required: the MODIFIED `local-api` "Bounded clients" and `http-server` "Commands always find a connection" need their base specs; the MODIFIED `firmware-update` requirement is already in `openspec/specs/`); and after `m1-debug-console` group 3 is merged, since the MODIFIED "Bounded clients" lets its console subscription frames through; design D9 and D19.
- Before M3: the deferred size decision (UI in the FS partition on 4 MB, or a raised bound; `m1-firmware-integration` D14), checked again at the end of M2. With this change the release image keeps about 54 KB under its gate (D13).
