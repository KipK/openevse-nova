# Tasks

Each checkbox targets at most two hours. L1 covers host work and source review, L2 emulation, L3 owner-reported hardware. All checks below are future work.

## 0. Feasibility and review before implementation

- [ ] 0.1 [L1] Model the existing flash owner on both layouts, including arrival during a hold, timeout, 20 ms spacing and a larger NVS write. Document when each call can finish without delaying control. Block persistence where the proof fails.
- [ ] 0.2 [L1] Estimate the 52 B Energy record's wear using the existing `tools/nova-nvs/tests/wear.rs` workloads. Record the mixed and meter-only collection estimates and combined 20-year projection.
- [ ] 0.3 [L1] Record probe results including 5.1 and owner choices on threshold, visibility, reset, storage and timing. Have a fresh architect check D1–D5 and all deltas against them. Resolve high findings before proceeding.
- [ ] 0.4 [L1] Obtain independent safety review of observation boundaries, replay, reset, flash admission and control independence. Verify no open high findings or implicit relaxation of control timing.

## 1. Meter and retention

- [ ] 1.1 [L1] Extend `evse-core` observations with attributable close values and plug-edge UTC. In `energy_meter.rs` assert two closes in one observation, implausible and stale boundaries, reboot exclusions and unchanged meter totals.
- [ ] 1.2 [L1] Implement the fixed RAM list and eligibility in `config`. Check 0, 99999 and 100000 mWh, 51 closes, late sync, clock rollback, pauses and two qualifying closes inside 60 s.
- [ ] 1.3 [L1] Add optional Energy metadata, keeping the fixed part and existing version. Round-trip legacy, unknown entry and maximum records within 52 B. Verify encoding failure cannot veto a meter save.
- [ ] 1.4 [L1] Bind eligible prefixes to successful meter snapshots. Extend `energy_jobs.rs` with save failure, late completion, equal values, restart and rapid replug. Compare the save timeline with history absent.
- [ ] 1.5 [L1] Cover saved open, offline departure, import and staged reset races across a new plug. Assert exact row dates, Wh and seconds on success and failure.
- [ ] 1.6 [L1] Re-run the NVS wear model with encoded records and aged mixed writes. Report extra bytes, calls and collections per day, confirm the normal 20-year target and check that all affected domain crates remain `no_std`.

## 2. Storage and isolation

- [ ] 2.1 [L1] Validate the reserved range in `nvs-map` on both CSV layouts. Check overlap, overflow, unknown format, churn and foreign data fixtures. Assert no access outside the two sectors.
- [ ] 2.2 [L1] Implement the 32 B slot codec. Cut each body and commit program at every word, include partial words and checksum edge values. Verify that only complete rows decode.
- [ ] 2.3 [L1] Implement scan, merge and rotation. Inject interrupted erases, corruption, stale checkpoints and generation collisions across multiple wraps. Compare recovered rows with a reference list and ensure no live sector is erased.
- [ ] 2.4 [L1] Exercise paced persistence, uncertain outcomes, rate limiting, overflow and sustained flapping. Verify zero idle or sub-threshold appends, 60 s minimum spacing, 32 attempts per rolling uptime day, visible gaps and the 2048 B RAM target.
- [ ] 2.5 [L1] Integrate the sole firmware storage owner behind the admission rule. Check scheduling traces for each call including timeout, priority inversion, arrivals during pacing, stale state, OTA and restart. No unproven operation starts.
- [ ] 2.6 [L1] Freeze capture on factory reset and invalidate the generation with Energy. Inject cuts and persistent journal failure. Verify Off first, credentials last, late results fenced and no resurrection after recommissioning.

## 3. API, UI and guides

- [ ] 3.1 [L1] Add `GET /api/v1/history`, query forwarding and bounded page encoding. Update `api/openapi.yaml`, samples and route access tables. Verify anonymous read, no mutation, Host/Origin checks, 400/409 errors, 59 B target and ≤1024 B page.
- [ ] 3.2 [L1] Wire `history_rev` into state, WebSocket change detection and fixtures. Verify the widest state and frame fit their buffers. Read ten pages at one revision with null and repeated dates and assert exactly 50 numeric observations.
- [ ] 3.3 [L1] Replace the History placeholder and add EN/FR keys. Test navigation, empty, pending, degraded, error, reconnect and obsolete replies. Verify no polling or background reads.
- [ ] 3.4 [L1] Check both languages in the browser at 320 CSS px, including 25:00:00 and dates across midnight. Confirm accessible labels, no horizontal overflow and unchanged Charge layout.
- [ ] 3.5 [L1] Update `docs/en/user-guide.md` and `docs/fr/user-guide.md`. Check both explain threshold, estimated energy, browser zone, charging time, offline gaps, LAN visibility, volatile rows, compatible updates and the difference between meter reset and logical factory clear.
- [ ] 3.6 [L1] Run UI checks and report the signed `tools/ui-size.sh origin/main` delta. Verify compressed UI ≤131072 B, release ESP32 ≤1422864 B and test ESP32-S3 ≤1572864 B. Report static RAM, stack and per-request memory growth.

## 4. Emulated integration

- [ ] 4.1 [L2] Extend `tests/l2/test_energy_meter.py` for bursts, flapping, reboot while connected and absent, reset and import. Verify query pagination, exact rows, deferred recovery and unchanged meter cadence.
- [ ] 4.2 [L2] Exercise persisted fixtures over OTA, rollback, bad CRC and factory reset. Verify revisions, retention, no stale rows after reset and intact unrelated data.
- [ ] 4.3 [L2] Update `tests/l2/test_api_routes.py` and exercise slow readers, malformed queries and concurrent revision changes. Verify access, timeout cleanup, no flash reads from GET and an available command connection.
- [ ] 4.4 [L2] Compare both layouts with and without history under full queues, aged NVS, flash failures and immediate replug. Assert unchanged control turns, pause and limit handling, no missed heartbeat, RAPI gaps below 2000 ms and stored Off within 1000 ms or 5000 ms under the existing low-heap exception.
- [ ] 4.5 [L1] Complete scoped format, lint, test and API contract checks and independent reviews per implementation group. Include safety review on energy, access and storage. Confirm every high finding closed and evidence linked to scenarios.
- [ ] 4.6 [L2] Feed a full day of simulated idle time and sub-threshold closes, then qualifying charges. Check zero journal writes for the first phase and the expected slot program and sector counts afterwards.

## 5. Hardware only, owner reports required

- [ ] 5.1 [L3] Before 0.3, use isolated boards without a vehicle to characterize read, program and erase holds and arrivals during flash on both layouts. Record part endurance, worst observed values and applicable upper bounds. Leave persistence disabled without proof of control isolation.
- [ ] 5.2 [L3] On an isolated board verify cut recovery, churn separation and measured memory after integration. Require at least 73728 B free on classic ESP32 after startup with MQTT connected and compare observed calls with the wear model.

## Workflow follow-up

- [L3] Real vehicle checks belong only to `v1-real-charger-validation` alongside 2.7 and 2.8. Compare a plug, scheduled wait, charge, pause, lower limit, resume, unplug and rapid replug with baseline behavior. Require unchanged control timing and one matching summary per qualifying session.
- [L3] In `v1-real-charger-validation` also cover restart with a vehicle still present and removal while Nova is off. Require a human report of saved Wh, charging seconds, known or unknown date, no duplicates and no invented downtime. Do not mark those checks complete here.
- [L1] At archive, update the README roadmap and affected size or feature statements in the archive commit.
