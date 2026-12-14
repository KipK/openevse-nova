# Tasks

Agent routing:
- `web-ui-dev`: 0.1 and groups 4 to 8, except 5.2 and 5.5;
- `senior-dev`: 5.2 (connection store) and 5.5 (command runner). These are the UI's safety-relevant state machines;
- `rust-dev`: groups 1 and 2;
- `esp-firmware-dev`: 0.2, 0.4 and group 3;
- `architect`: 0.5, plus a fresh `architect` for 0.6;
- `safety-reviewer`: 0.7 and 9.3;
- the owner: 0.3 and group 10.

Every implemented group gets a read-only code review (`senior-dev` for groups 2, 3 and 5; `rust-dev` or `web-ui-dev` for the others) before its boxes are ticked.

Checks:
- Host tasks end with `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green.
- Firmware tasks end with `firmware/esp32/build.sh release esp32` and `build.sh test esp32s3` green under the gate in force after Q1.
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
- [ ] 0.3 Probe, owner, 4 MB board with a phone associated to the AP, then again with the station connected to the home network. Run the 0.2 branch image and record:
  - whether the switch from AP-only to AP+STA disassociates the phone;
  - the scan duration;
  - ping loss to the phone during a scan;
  - whether an open HTTP keep-alive and a WebSocket survive;
  - whether the station link drops;
  - the heap low-water mark.

  Verify the results are in design D10 and F19; they decide task 3.3 [L3]
- [x] 0.4 Probe, image size: build `release esp32` and `test esp32s3` with a 100 KB incompressible dummy file in `firmware/esp32/ui/` (scratch tree, not committed) and record both sizes against 1,074,560 B in design D13. Verify the figures answer Q1 with numbers [L1] **Done 2026-12-14 (6e9e9e2, design D13): 100 KB incompressible dummy: `release esp32` 1,051,472 B (23,088 B headroom, passes); `test esp32s3` 1,103,104 B, refused 28,544 B over the gate**
- [ ] 0.5 Fold the results of 0.1–0.4 into design (F-table, D10, D13, D15). Where a probe contradicts a decision, rewrite the decision and its tasks. Verify `openspec validate m1-web-ui --strict` passes [review]
- [ ] 0.6 Design review by a fresh `architect`:
  - coherence with `m1-api-v1` D4/D7/D9/D11, `m1-firmware-integration` D10/D12/D14, `m1-ota` D2 and `m1-debug-console` 6.1;
  - feasibility (flash, heap, the AP connection budget);
  - YAGNI;
  - the failure-mode table.

  Verify a recorded verdict, with FIX items folded in [review]
- [ ] 0.7 `safety-reviewer` gate on the design and the deltas. The UI sends current, mode, pause/resume, commissioning, restart, factory-reset and firmware commands. Check:
  - invariants I1–I12 and F-I1–F-I5;
  - the no-fallback-current rule;
  - the no-auto-retry rule;
  - the commissioning warning;
  - that the A1–A4 fields add no RAPI traffic and no control change.

  Verify a recorded verdict OK, or FIX items resolved [review]
- [ ] 0.8 Record the owner answers to Q1–Q6 in design and in the plan (M1 item 8). Verify that specs and tasks match every answer that differs from the default [review]

## 1. API contract first (`api/openapi.yaml`)

- [ ] 1.1 State additions A1–A4. Add `measurements.charge_time_s` and `measurements.lifetime_energy_wh` (`NullableMeasurement`), `vehicle_connected` (`boolean | null`) and `limits.caps` (5 members, `integer | null`) to `State`, with descriptions from design D9 and specs `local-api`. Update every state example (`StateCharging`, `StateFresh`, `StateModeOff`, `StateClaimed`, `StateUnsavedDecrease`, `WsMessage`), including a cable-binding example. Set `info.version` to `1.1`. Verify `api/check.sh` passes [L1]
- [ ] 1.2 Info additions A5–A6 (`controller`, `network`, no password field). Scan route A8, with the installer access precedence, the codes 401/409/429, 503 `busy` and the new `ErrorScanFailed`, and examples (a fresh unit; a hostile SSID filtered out). The events description gets A7 ("at least every 5 s"). Verify `api/check.sh` passes and Redocly lint is clean [L1]

## 2. Domain and API crates

- [ ] 2.1 `crates/evse-core`: `ChargerState` gains:
  - `caps` (the five `CapStatus` of the resolution);
  - `charge_time_s: Option<Value<u32>>` (link `elapsed_s`, stale on the status poll period);
  - `lifetime_energy_wh: Option<Value<u32>>` (link `energy.total_wh`, stale on the energy period);
  - `vehicle_connected: Option<bool>` (the F14 rule, null unless link up and the state and vflags readings are fresh).

  Verify:
  - the tests `scenario_charging_for_1_h_42`, `scenario_link_down` (`charge_time_s` keeps its value, stale), `scenario_paused_with_a_vehicle_plugged`, `scenario_unknown`, `scenario_cable_below_the_user_limit`;
  - a proptest `scenario_caps_agree_with_the_permitted_current` (F-I1) over arbitrary inputs;
  - a test that no new RAPI command is queued [L1]
- [ ] 2.2 `crates/api` state DTO: render A1–A4, `STATE_BUF` → 1920 B, `FRAME_BUF` follows, and `Shown` compares the new values without their observation times. Verify:
  - the worst-case state test (every new field at its widest) fits and a one-byte-short buffer errors;
  - the contract samples validate with `api/check.sh --require-samples` [L1]
- [ ] 2.3 `crates/api::ws`: `STATE_MAX_INTERVAL_MS` = 5000. Verify `scenario_idle_charger` (virtual clock: 20 s idle → at least 4 states per client) and that the existing rate-limit tests still pass [L1]
- [ ] 2.4 `crates/api` info DTO A5–A6 with a worst-case buffer test (a 32-byte SSID with JSON escapes, the longest controller strings). Verify `scenario_station_connected_access_point_down` and a test asserting that no info document contains a stored password [L1]
- [ ] 2.5 `crates/api` scan route and pure reply builder. The builder is total over arbitrary SSID bytes: it drops hidden, non-UTF-8 and control-character SSIDs, removes duplicates keeping the strongest, sorts by RSSI and keeps 12. Add `scan_failed`, with the installer access precedence. Verify:
  - `scenario_hostile_ssid`, `scenario_no_session`;
  - a proptest that the reply fits its buffer and holds no filtered SSID (F-I3) for any input of up to 64 records [L1]
- [ ] 2.6 `crates/api::ui`: CSP constant A9. Verify `scenario_ui_shell_policy` at L1 (the header value) and that `scenario_ui_shell` of `http-server` still passes [L1]

## 3. Firmware (`firmware/esp32`)

- [ ] 3.1 Core 1 publishes the controller version (`$GV` strings) next to the snapshot. The network task exposes the station SSID, IPv4 and RSSI and the AP SSID and client count to the info handler. Nothing is logged with a secret. Verify that both images build under the gate in force, and the L2 test of 3.5 [L2]
- [ ] 3.2 `wifi` task: a depth-1 scan request channel with a one-shot reply. Behaviour:
  - refuses at once (503 `busy`) during a scan or a connect attempt;
  - in AP-only mode, applies AP+STA with an idle station, scans (`max(24)`, 5 s bound, scan stopped on timeout), then restores the policy's mode;
  - never touches the policy's timers;
  - takes one event subscriber slot only for the scan's duration.

  Verify `scenario_scan_on_an_access_point_only_unit`, `scenario_scan_with_a_stored_network`, `scenario_scan_during_a_connection_attempt` and `scenario_two_scans` on esp-emu [L2]
- [ ] 3.3 Only if probe 0.3 shows that the mode switch disassociates AP clients: the policy starts fresh units in AP+STA with an idle station, so a scan needs no mode switch (host test in `crates/config::wifi` plus L2 boot test). Otherwise tick with "not needed: 0.3 result". Verify accordingly [L1/L2]
- [ ] 3.4 `build.rs`: fail the build when the embedded UI gzip total exceeds 102,400 B, printing the size. Add the case to `check-guard.sh`. Apply the Q1 gate answer in `build.sh` and `AGENTS.md`. Verify:
  - `scenario_oversized_ui` (the guard refuses a 110 KB dummy UI);
  - `check-guard.sh` exits 0 [L1]
- [ ] 3.5 L2 tests in `tests/l2`:
  - the new state and info fields on the `test esp32s3` image;
  - `scenario_idle_charger` on the real stream;
  - the scan returning the emulator AP;
  - `busy` during a connect attempt;
  - the CSP header on `/` and on an error under a UI path;
  - heap low-water with 3 WebSocket clients and 4 concurrent state GETs (`/debug/stats`), recorded against the F9 floor.

  Verify `tests/l2/ci-run.sh nova smoke` is green and the heap figure is recorded in design D9 [L2]

## 4. UI foundation (`web-ui/`)

- [ ] 4.1 Scaffold `web-ui/`:
  - Svelte 5, Vite, TypeScript;
  - one runtime dependency, `svelte`. Dev dependencies, each justified in `web-ui/README.md`: `vite`, `@sveltejs/vite-plugin-svelte`, `typescript`, `svelte-check`, `vitest`, `@testing-library/svelte`, `jsdom`, `axe-core`, `@playwright/test`, `yaml`;
  - `npm run build` writes `index.html` and `app.js` into `firmware/esp32/ui/` (D1);
  - lockfile committed; README with commands.

  Verify two clean builds are byte-identical and the size line is printed [L1]
- [ ] 4.2 CI job `ui` in `.github/workflows/ci.yml`: `npm ci`, `npm run check` (svelte-check and the lints), `npm test`, build, `git diff --exit-code firmware/esp32/ui`, size gate (zlib 9 total ≤ 102,400 B). Add the commands row to `AGENTS.md`. Verify the job is green on the branch and the documented command runs as written [L1]
- [ ] 4.3 Lints, run by `npm run check`:
  - no literal user-visible text in components, text nodes or text attributes (Svelte AST walk; `scenario_literal_text_in_a_component`);
  - no `{@html}` anywhere (I11);
  - `localStorage` used only by the preferences module, with the keys `nova.lang` and `nova.theme`;
  - no `sessionStorage`, IndexedDB or `document.cookie` (I4).

  Verify each lint fails on a fixture that breaks it [L1]
- [ ] 4.4 `tokens.css` with light and dark sets, an ink token per text-on-colour pair, and a contrast script over the declared pairs (4.5:1 text, 3:1 large text and graphics). Verify `scenario_token_pair_under_aa` fails on a fixture pair and passes on the real tokens in both themes [L1]
- [ ] 4.5 i18n (D11):
  - the `t(key, params)` module, plural keys through `Intl.PluralRules`, the `loadLocale` loader with pack validation and fallback;
  - `en.json` and `fr.json` with `$meta.keys`;
  - a test that both files hold the same key set.

  Verify `scenario_pack_with_a_wrong_schema`, an oversize pack (> 64 KB) refused, a non-string value refused, and missing-key fallback (fr → en → key) [L1]
- [ ] 4.6 Fake API, as follows:
  - a script extracts the OpenAPI examples into fixtures;
  - derived variants cover link down, stalled, syncing, stale measurements, every `paused_by`, fault, every warning, `unclaimed` and `recovery_required`;
  - the variants are written as samples and validated by `api/check.sh`;
  - the `fetch` and `WebSocket` fakes are scriptable (silence, close, 503 `too_many_clients`, 504, network error, delayed GET).

  Verify that `api/check.sh <samples>` passes on every fixture and that the fake's own tests pass [L1]

## 5. Data and connection layer (D2–D4)

- [ ] 5.1 API client: JSON requests with the exact media type, error decoding to codes, and a bearer header for installer calls from an in-memory token only. Verify `scenario_token_never_persisted` (storage, cookie and URL inspected after a login flow) [L1]
- [ ] 5.2 Connection store (`senior-dev`):
  - boot sequence GET state → GET info → stream on the page scheme;
  - a stream state replaces the view, and a late GET is discarded (I6);
  - 12 s silence or close → lost; backoff ≤ 10 s with jitter; immediate retry on `visibilitychange` and `online`;
  - the stream closes after 60 s hidden;
  - `too_many_clients` handling.

  Verify the tests `scenario_normal_start`, `scenario_page_served_behind_a_tls_proxy`, `scenario_resync_state_after_a_slow_period`, `scenario_late_boot_response`, `scenario_nova_restarts_silently`, `scenario_live_after_a_keepalive`, `scenario_reconnect_after_a_nova_restart`, `scenario_forgotten_tab` and `scenario_fourth_viewer`, on a virtual clock [L1]
- [ ] 5.3 Build check after reconnect: one `GET /info`, and a reload when `build` differs. Verify `scenario_firmware_changed_while_the_page_was_open`, and that an identical build does not reload [L1]
- [ ] 5.4 Health derivation (D3) as a pure function of (connection, latest state), with the display rules. Verify:
  - one test per D3 row;
  - `scenario_rapi_link_cut_during_a_charge`, `scenario_core_stalled`, `scenario_stale_current`, `scenario_unplugged_with_a_16_a_user_limit` (I5);
  - a property test that `link ≠ up` never yields a limits current figure or an enabled command (I2) [L1]
- [ ] 5.5 Command runner (`senior-dev`):
  - one request in flight per control;
  - confirmation predicates (D4 table) and the 5 s timeout;
  - pending commands cleared on reconnect;
  - error mapping, with no automatic re-send and the retry gated on a later state (I3, I9).

  Verify `scenario_pause_confirmed`, `scenario_change_made_by_another_client`, `scenario_pause_times_out`, `scenario_resume_too_soon`, a network error after send, and a test that the fake API never receives a second identical request without a user action [L1]

## 6. Charge screen (D5)

- [ ] 6.1 Layout:
  - status card;
  - banner (levels with symbol and words, binding first, "+N");
  - allowed-maximum block (`permitted_ma`, colour rule);
  - fact tiles (session energy, charging time with its local tick, measured current, the "≈ kW" estimate);
  - the duration formatter.

  Verify `scenario_cable_limit_below_the_user_limit`, `scenario_fault_after_a_session`, `scenario_long_session`, `scenario_fault_in_mode_normal` [L1]
- [ ] 6.2 Main button (D5 table) and the mode selector (sized for 4 modes). Verify `scenario_automatic_resume_pending`, one test per table row, and that no state renders a clickable placeholder [L1]
- [ ] 6.3 Limit control:
  - draft, − / +, slider from 6 A to the installer maximum with the allowed-maximum and installer-maximum marks;
  - permanent or temporary, temporary disabled without the clock;
  - clear temporary;
  - the session-limit tab marked "Planned";
  - the clamp notice.

  Verify `scenario_lower_the_limit_during_a_charge`, `scenario_clock_not_set`, and that a state arriving during an edit leaves the draft unchanged [L1]
- [ ] 6.4 Details panel (desktop) and sheet (phone): focus trap, Esc, the list of every cap and gate, values with source and age. Verify the list renders every cap of a fixture with all five caps, and keyboard close [L1]
- [ ] 6.5 No-scroll matrix (Playwright, Chromium, Firefox, WebKit, against the fake API) and the accessibility checks. Matrix: 360×640, 390×844, 430×932, 1280×720, 1920×1080 × FR/EN × light/dark × every status and health row × all warnings at once. Also run axe in both themes, check symbol and words per level in greyscale, and check reduced motion. Verify `scenario_smallest_phone_french_all_warnings`, `scenario_greyscale_reading` and `scenario_reduced_motion` [L1]

## 7. Settings, installer, Wi-Fi, update, developer zone (D6, D8, D10)

- [ ] 7.1 Navigation (tab bar under 900 px, sidebar above), with History and the MQTT, Home Assistant, Load shedding and Solar placeholders. Verify `scenario_open_a_planned_section` and keyboard navigation [L1]
- [ ] 7.2 Status section: live parts from the state, `info` read on open and on Refresh. Verify `scenario_open_status` (exactly one info request, none periodic) [L1]
- [ ] 7.3 Installer access:
  - login with the host shown for extra names;
  - lockout countdown;
  - `recovery_required` text;
  - Lock (logout);
  - 401 → login with "Session ended";
  - PIN change.

  Verify `scenario_lockout`, `scenario_recovery_required`, `scenario_token_never_persisted` (installer pages) [L1]
- [ ] 7.4 Installer resources:
  - limits, with `saved: false` shown as "applied, not saved yet";
  - system, with the extra host names editor (client check of the `m1-api-v1` D9 rules, the warning about names the owner does not control, the router-name hint, the reverse-proxy note);
  - AP password;
  - restart;
  - factory reset with the PIN and a typed confirmation.

  Verify `scenario_factory_reset`, a 422 `invalid_field` shown on its field, and that nothing is sent before confirmation (I10) [L1]
- [ ] 7.5 Wi-Fi section: status from `info.network`, the scan list (signal, open/secured), manual SSID, password, `GET` + `PUT /installer/system` keeping the other fields, and the "applies at restart" note. Verify `scenario_scan_busy` and `scenario_hostile_ssid` (the SSID rendered as text, no script runs under the CSP in Playwright) [L1]
- [ ] 7.6 Firmware update page:
  - descriptor read from bytes 32–288;
  - PIN step-up;
  - the foreign dialog with both maximums;
  - stream closed before the upload, upload progress, "Restarting";
  - the version after reconnect, or the rollback message.

  Verify `scenario_update_through_the_access_point` (the fake asserts the stream was closed before the upload), `scenario_rolled_back` [L1]
- [ ] 7.7 Developer zone shell: a slot for the console view of `m1-debug-console` 6.1 (built there, not here), `info.flash_erases` and the build. Verify `scenario_developer_zone_without_a_session` with a stub console component [L1]
- [ ] 7.8 Warning badges and their detail, with the `ap_password_default` action. Verify `scenario_default_access_point_password`, and that the Charge screen height is unchanged with every warning (shared with 6.5) [L1]

## 8. First run (D7)

- [ ] 8.1 Setup flow, driven by the state:
  - welcome;
  - PIN creation and login;
  - optional AP password;
  - installer maximum;
  - Wi-Fi;
  - confirmation with the address before "Restart now".

  It resumes after a reload. Verify `scenario_fresh_unit`, `scenario_reload_mid_setup` and `scenario_setup_without_internet` (no request to another host in Playwright) [L1]
- [ ] 8.2 Refused-claim warning and the commissioning warning (I10, I12). Verify `scenario_someone_claimed_first`, `scenario_vehicle_plugged_during_setup` (warning visible, nothing sent before confirmation) [L1]

## 9. Integration

- [ ] 9.1 Playwright (Python) smoke in `tests/l2` against the emulated unit. Steps:
  1. load the UI from the image;
  2. check the live state;
  3. pause round trip;
  4. a Nova restart shows "no connection", then reconnect and resync;
  5. a RAPI link cut shows the controller fault with no current figure;
  6. check that the two faults differ.

  Document the extra L2 dependency in `tests/l2/README.md`. Verify the test is green on `ci-run.sh nova smoke` [L2]
- [ ] 9.2 The final bundle is in `firmware/esp32/ui/`. `release esp32` and `test esp32s3` build under their gates. Record the UI gzip total, the image sizes and the headroom in design D13. Verify both builds and the CI `ui` job are green [L1]
- [ ] 9.3 `safety-reviewer` diff review of groups 2, 3 and 5, and of the command-sending screens of 6–8. Verify a recorded verdict OK, or FIX items resolved [review]

## 10. Hardware (owner, L3)

- [ ] 10.1 First run on a phone over the AP of the 4 MB board:
  - page load with the stream open (2 connections, F5);
  - claim, AP password, installer maximum (vehicle plugged: warning, then charging after about 60 s);
  - scan and pick, restart;
  - the new address answers.

  Verify every step on Safari iOS or Chrome Android [L3]
- [ ] 10.2 Controller link loss with a real controller (RAPI cable cut during a charge): controller fault, no current figure, greyed values with their age, commands disabled; recovery when reconnected. Verify on the phone and on desktop [L3]
- [ ] 10.3 OTA from the UI on the 4 MB board through the station, and once through the AP. Check progress, restart, the new version, and the page reloading itself. Verify every step [L3]
- [ ] 10.4 Phone asleep for 5 min with the UI open, then woken: "no connection" then resync within 15 s; both themes readable in sunlight and at night. Verify on Safari iOS and Chrome Android [L3]
- [ ] 10.5 Free heap 60 s after boot with station, AP, one AP client and the UI open (stream connected) ≥ 80 KB, and the release image size recorded. Verify the figures are in design D13 [L3]
- [ ] 10.6 `charge_time_s` on a v8.x controller, if one is available on the bench: plug, charge, pause, resume, unplug. Record whether the counter holds while paused and resets on plug-in as on v9 (F11). Verify the result is in the F-table [L3]

## Workflow follow-up

- The console view itself is `m1-debug-console` task 6.1. It plugs into the developer zone of 7.7.
- Archive after `m1-api-v1` and `m1-firmware-integration` are archived (ADDED-only deltas on `local-api`, `network`, `http-server`, design D9).
- At M2: the deferred size decision (UI in the FS partition on 4 MB, or a raised bound; `m1-firmware-integration` D14). With this change the release image keeps about 15 KB under the gate.
