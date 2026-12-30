# Tasks

## 0. Probes and design review

- [x] 0.1 [L1] Probe key 10 and map code 0xC0 (0x22 first) with the collection and damage fixtures, absent keys and old maps. Record page size, tombstone behavior and regression protection in D3. Verify that no completed revoke recovers an older token under the tested failures. Done 2026-12-30: 0xC0, residuals in D3.
- [x] 0.2 [L1] Measure worst-case request and response lengths for all source combinations, mask records, authorization and diagnostic errors. Check the 1024-byte request, record and reply bounds, document any needed buffer change in D1 and D3. Done 2026-12-30: every length fits, no buffer changes.
- [x] 0.3 [L1] Probe the reader of the two flat objects: the text of each number reaches `parse_raw` without floating point, null and omission stay distinct, duplicates are refused. Record its size in the release image in D1. Done 2026-12-30: +1,968 B, one new type for `json::read`.
- [x] 0.4 [L1] Estimate the gzip size of the source choices, the HTTP guidance and the token controls in both languages against the bytes left (D5). If they do not fit, settle with the owner what to cut before group 5. Done 2026-12-30: +2,200 B, 1,807 B left, about 1,550 B once complete; nothing to cut.
- [x] 0.5 Have a fresh architect review the design and deltas against probe results, target budgets, compatibility and source transitions. Resolve high findings in the planning artifacts and rerun `openspec validate m3-http-inputs --strict`. Done 2026-12-30: 4 high, 6 medium and 8 low findings, folded in.
- [x] 0.6 Have the safety reviewer check I1–I5, automatic rollback and reset, a dynamic limit lost at a restart, client cancellation, delayed input and token lifetime. Record the outcome and resolve blocking findings before product code. Done 2026-12-30: none blocking, H1 and M1 to M5 folded in, L1 accepted.

## 1. Configuration and storage

One commit for the group: a key of `RecordKey::ALL` needs its map code, reset order and mark policy to build. Groups 1 to 3 each end with `firmware/esp32/build.sh release esp32`, its size noted here.

- [x] 1.1 [L1] Implement fixed MQTT and Vehicle source masks in `config`. Check 0x80 fixtures, round trips, exact 560-byte fit, excess bytes, overlap rejection, bad bits and independent records.
- [x] 1.2 [L1] Add the verifier record and redaction in `config` and `nova-nvs`. Verify only a digest survives storage and inspection never prints it or a secret.
- [x] 1.3 [L1] Extend `nvs-map` key, cache, collection and regression handling per probe 0.1. Verify torn writes, collection, damaged newest item and tombstone never expose a retired verifier, with a power cut at every write of issue, replacement and revocation (I4).
- [x] 1.4 [L1] Integrate the configuration writer, reset order and image confirmation policy. Check reset prefixes, automatic rollback, an unreadable verifier that does not block the mark, revocation without a record, no boot rewrite and competing or failed stores. Done 2026-12-30, reviewed (code and safety): release esp32 1,373,568 B, headroom 49,296 B.

## 2. Authorization and installer API

- [x] 2.1 [L1] Add separate input and installer access classifications in `api`. Check wrong credentials in both directions, duplicates, recovery, open pages, Host and Origin precedence and unchanged session timers (I1, I4).
- [x] 2.2 [L1] Implement input token generation, verification, PIN checks, status, issue and revoke handlers with synthetic keys. Verify constant-time comparison use, lockout, a revocation on read-only storage and a refused read-back on both paths, a session or a reset that changes during the PIN check, entropy failure, no-store and redacted responses, including lost responses.
- [x] 2.3 [L1] Extend Measurements and Vehicle DTOs and storage validation. Verify omitted lists, topic merges, invalid names, diagnostics and readings under mixed sources. Test that a vehicle-only store preserves meter readings (I5).
- [x] 2.4 [L1] Wire the token routes in the firmware: RNG purpose, durable token operations, initial authorization state. The release image builds; the route tables of `access_tests.rs`, `http_routes.rs` and `test_api_routes.py` have the new rows.
- [x] 2.5 [L1] Update `api/openapi.yaml` for installer routes, input bearer, access rules, errors and examples. Verify response samples and route coverage with the API contract checks.

Done and reviewed (code and safety). L1 only. `release esp32`: 1,381,856 B, 41,008 B under the ceiling. The emulator runs of these routes are in group 4.

## 3. Shared readings and control

- [x] 3.1 [L1] Add both bounded report decoders, schemas and examples. Test every boundary and sign, decimals and their truncation, the same number over MQTT and HTTP giving the same reading, exponents, overflow, null versus omission, duplicate and escaped keys, wrong unit, unsupported sources and arbitrary JSON. Check `api/check.sh`.
- [x] 3.2 [L1] Add the single atomic commit in `mqtt/dispatch.rs` and the synchronous function of D4 with its glue in a firmware file of its own. Race snapshots, settings, a vehicle store during a meter report, lost clients, reset, a requested restart and revocation. Check all-or-none visibility and monotonic timestamps (I1, I2). Property test over token, claim, mask, revision and body: any answer but 200 leaves the snapshot identical.
- [x] 3.3 [L1] Keep structural guards for the only reading producer and absence of direct commands, flash writes and RAPI in both paths. `mqtt_never_acts.rs` also scans the decoder and the firmware glue. Verify negative fixtures are caught (I2, I5), that the commit has one call site, in a function that is not `async`, and that no `.await` stands between the token check and the commit.
- [x] 3.4 [L1] Feed the source bits through `configured` and add `PayloadError::Unavailable`, the only change in `evse-core`. Compare HTTP and MQTT traces for voltage, dynamic limit, delayed recovery at 4999 and 5000 ms, staleness and mixed-phase fallback (I3). Property test: the same trace over MQTT, HTTP or both gives the same caps, gates and statuses; null, silence, a source switch or a revocation never raises the cap.
- [x] 3.5 [L1] Compare solar traces with both sources, partial batches and one missing battery input. Verify the 60 s filter, holds, minimum caps and all other gates remain in force (I3).
- [x] 3.6 [L1] Test the vehicle snapshot, unit change, 86400 and 86401 s ages, null, countdown and repeated pre-plug value. Verify identical session-limit behavior in HTTP and MQTT traces, an old SOC repeated after a settings save included.
- [x] 3.7 [L1] Update MQTT subscriptions, state and discovery conditions and `api/mqtt.md`. Check late retained packets, counters, MQTT-only regressions, WebSocket state, stable IDs and removal after disabling the last source.

Done and reviewed (code and safety; the medium finding, battery first with MQTT turned off, is fixed). L1 only. `release esp32`: 1,386,768 B, 36,096 B under the ceiling. The time under the lock of the config manager is not measured on a board.

## 4. Firmware integration

- [x] 4.1 [L2] Token scenarios. Verify issue, rotation, revocation, power cycle, lost client and fresh claim after reset through real HTTP requests (I4).
- [x] 4.2 [L2] Report scenarios. Verify mixed reports, wrong headers, slow bodies during source changes, stale revisions, reports until a requested restart and MQTT disabled from boot (I1, I2).
- [x] 4.3 [L2] Exercise HTTP-only and mixed meter traces, removal and reconnection of a required phase, solar hold and broker loss. With battery first, grid power over HTTP and battery power over MQTT, disable MQTT at run time: solar gives 0 A while the grid still exports. Compare fallback timings and cap limits with the existing shedding and solar suites (I3).
- [x] 4.4 [L2] Exercise vehicle input with and without MQTT, plug-in, pause, countdown, limits and a vehicle-only store during shedding. Verify public state, stream, discovery and meter continuity (I5).
- [x] 4.5 [L2] Report each second for 60 s on an idle unit, then run bounded concurrent valid and rejected requests alongside MQTT and user commands, with 4 streams, 2 idle clients and a keep-alive sender. A client that keeps connections alive and sends once per second reads every 200 although the server closes, and its next POST works. Verify no report-driven storage, no missed heartbeat, control remains responsive and Off still works. The 600 s run is manual (`NOVA_L2_SOAK`), never in CI.

Done at L2 only: `test` esp32s3 on esp-emu, relay and simulator, 52 passed (`test_api_routes`, `test_input_token`, `test_http_inputs`, `test_vehicle_http`, `test_http_inputs_load`). One defect found and fixed: an answer that closes its connection now says `Connection: close`. `release esp32`: 1,386,352 B, 36,512 B under the ceiling.

- Idle feed: 62 of 62 answers read in 60 s and 603 of 603 in 600 s (by hand), 47 ms at worst, no flash operation. Off under load reaches the controller in 243 ms; no missed heartbeat.
- Lowest free heap under load: 33,252 B, for a bound of 32,768 B. Look at it again in 6.2.
- With 4 streams and 2 idle clients one connection is free: a command took up to 11 tries (1.2 s). A pause beside 2 fast senders took about 1.0 s, cause not established: look at it in 6.2.
- MQTT is disabled during a solar pause, not during a solar charge (the L1 scenario covers the cap).
- `test_ota_refusals` and `test_assets` run again in 6.2, for the new header.

## 5. UI and user documentation

- [x] 5.1 [L1] Add source choices and HTTP diagnostics in Measurements and Vehicle. Test existing topics, unsaved edits, HTTP-only setup, missing source warnings, range units, the line of a power limit over HTTP and null in French and English.
- [x] 5.2 [L1] Add Access controls and confirmation messages for issue, replacement and revocation. Verify one-time display, copy, dismissal, tab lock and navigation, no secret in storage or URL and no protected status request from open pages.
- [x] 5.3 [L1] Update bilingual guides and help with minimal authenticated requests, a Home Assistant example that sends a sensor value unchanged, checks `last_reported`, turns `unavailable` and `unknown` into `null`, has a short timeout and never overlaps itself, the values of the car sent on change only, the check of the value shown on the page, the configured limit that applies after a restart until a power limit is sent again, signs, source selection, refresh cadence, loss, a report refused during an upload to send again with a fresh value, token scope, plaintext exposure and no replay. Validate examples against the contract, the rendered Home Assistant one with `unavailable` included, and run help checks.
- [x] 5.4 [L1] Rebuild the embedded UI. Verify UI checks, tests, Chromium flows, reproducibility and the 131072-byte gzip gate. Report `tools/ui-size.sh origin/main`.

Done and reviewed (two medium findings fixed: Home Assistant line for a sensor in kW with the sign reversed, focus and announcement of the token). L1: the Home Assistant templates were rendered with plain Jinja2 and validated against the contract, not run in Home Assistant. UI 129,784 B, 1,288 B free, +2,719 B.

## 6. Integration gates

- [x] 6.1 [L1] Run the affected host and API checks and release ESP32 and test ESP32-S3 builds. Record flash and stack margins against existing gates, including the 1422864-byte release ceiling.
- [x] 6.2 [L2] Check stream and upload coexistence under reporting, heap floors and storage across upgrade and automatic rollback. Record results with the chip and image used, including the MQTT-only regression suite.
- [x] 6.3 Review I1–I5 against the code, test evidence and residual risks. Verify required group code and safety reviews are recorded and high findings are closed.

6.2, at L2 only (`test` esp32s3 on esp-emu, images of the UI commit before the rebase):

- Reports during an upload: 43 of 43 accepted, no missed heartbeat, fallback when the meter stops, same token after the restart (`test_scenario_reports_during_an_update`).
- Upgrade and automatic rollback against the image of `29dc73aa`, by hand: settings identical, records still 0x80, then the new formats once this image is marked.
- Heap: same lowest free heap with reports, without them and with MQTT instead. It depends on how many requests overlap, not on this change.
- The pause of about 1 s is older than this change: three connections opened within 5 ms overflow the Wi-Fi receive queue (5 frames) and a lost frame is sent again after 1 s. A queue of 16 removes it, for 1.6 KB of heap per queued frame. Not measured on a board. Not changed here.
- MQTT regression run once, green: `test_mqtt`, `test_mqtt_state`, `test_mqtt_discovery`, `test_vehicle`, `test_events`, `test_stream_heap`, `test_ota_hold`, `test_ota_refusals`, `test_assets`, `test_auth`, `test_installer`, `test_config_storage`. `test_shedding`, `test_solar` and `test_vehicle_wake` were left to the nightly run: green on `4509412e` (run 52769762218, 2026-12-30). `test_mqtt_flood` is a manual soak and was not run.

6.1: `tools/check.sh` passes on the merged tree (the UI and API areas ran before a rename of one variable in `restart.rs`, which they do not cover). `release esp32`: 1,389,056 B, 33,808 B under the ceiling; `test esp32s3`: 1,439,104 B. The main stack stays under its bound in the load test of 4.5 (emulator).

6.3: each group had its code review, and groups 2 and 3 their safety review; the design had both. No high finding is open. The findings on the code are fixed, the one on I3 (battery first with MQTT turned off) included.

| | Enforced by | Evidence |
|---|---|---|
| I1 | `input_report::accept`: token, reset, revision, body, commit in one synchronous call | L1 order and property tests, L2 slow bodies |
| I2 | one critical section, one receive time, one call site (`mqtt_never_acts.rs`) | L1 all-or-none race and structural tests |
| I3 | the unchanged rules of `evse-core`, `configured_bits` | L1 traces over MQTT, HTTP and both, L2 shedding and solar timings |
| I4 | verifier dropped in RAM before its store, borrowed witness | L1 power cuts at every step, L2 power cuts |
| I5 | separate revisions, no command and no flash path | L1 structural tests, L2 600 s feed without a flash operation |

Residual risks: plain HTTP on the local network with no replay protection, and an unwiped heap copy of a token (D3); the time under the lock and the Wi-Fi queue of 5 frames are not measured on a board.

## 7. Owner hardware checks

- [x] 7.1 [L3] On the owner's test charger, verify real meter signs, voltage, regular HTTP reports with MQTT disabled, sender loss and recovery at the configured fallback. Record the observed limits, timings and heap with MQTT re-enabled.
- [x] 7.2 [L3] Verify car data, SOC target, repeated pre-plug sample and reconnect with the owner's vehicle. Confirm token replacement and reboot with the owner's automation, recording no secret.

  2026-12-30: the owner reports 7.1 and 7.2 tested and fine. They gave no figures, so the timings and the heap are not recorded here.

## Workflow follow-up

- At archive, update the README roadmap, API description and image figures in the same commit.
