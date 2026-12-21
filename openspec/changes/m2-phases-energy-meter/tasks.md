# Tasks

## 0. Probes and review gates

- [x] 0.1 Design review round 1 by a fresh `architect`. Verify: findings B1–B4 and S1–S14 folded into the design, specs and tasks (2026-12-18); owner decisions recorded in the design's Context
- [x] 0.2 Probe A12 (L1 done 2026-12-18: boot readings show 0x00 or 0xFE with the EV flag clear until the first `Update()`; design A12 and D3 updated, spec gets the boot-reading rule and the two-reading unplug; the simulator part moves to 6.3): what the controller reports right after its own boot with a vehicle plugged. Read `../open_evse` (`J1772EVSEController` init and the first `Update`: state, EV-connected vflag, boot lock), then reboot the simulator with a vehicle plugged in the L2 chain. Verify: the finding is recorded in design A12 and D3 with file:line, and a hold is added to the spec if state 0x01 without the EV flag is possible [L1/L2]
- [x] 0.3 Design review round 2 by a fresh `architect`, after 0.2. Verify: B5 and should-fixes 1–7 folded into D1, D3, D5, D7, D9, the failure table, the specs and these tasks (2026-12-18)
- [x] 0.3b Design review round 3, limited to B5. Verify: no blocker; R1, R2 and nits N1–N6 folded into D1, D3, D5, D7, D9 and tasks 1.4, 1.5, 2.1, 2.5a, 2.6 (2026-12-18)
- [x] 0.4 Safety review by `safety-reviewer` of the design (2026-12-18): B1, S1–S3 and N1–N3 folded into A11, A14, A15, D4, D5, D8, D9, the failure table, the specs and these tasks
- [x] 0.5 Safety re-check, limited to B1 and S1–S3 (2026-12-18): B1, S1, S3 and N1–N3 confirmed; S2 (slow-storage skip) and the job-dependent installer version folded into D5, D9, the specs and tasks 2.2, 5.2. Gate passed with these edits, no further round

## 1. `evse-core`: counting (core 1) and the meter

- [x] 1.1 `EnergyCounters` in the `Charger` (D2): wrapping `energy_nj` and `charge_ms`, a 3000 ms cap, a 0–80000 mA range, and link and status freshness conditions. Also `power_w = V × I × phases / 1e6`. Verify: tests for "One hour at 16 A single-phase" (±1 Wh), "Link lost for 60 s", "Current unavailable", "Implausible current", "Paused", "Charge with a pause" and the two power scenarios [L1]
- [x] 1.2 Debounced presence, `pending_unplug_since`, `settled`, `plug_ins` and `at_plug_in` (D3): readings from `$GS` and `$AT`, synced and post-resync only; none for state 0x00 or vflag 0x4000; presence kept across link loss; pending unplug cleared on a generation change. Verify: tests for plug-in, unplug, "One reading without a vehicle", "Boot-locked controller without the EV flag", "Unplugged during a link loss", a fault, and a controller reboot with the vehicle plugged [L1]
- [x] 1.3 `set_installer(max_ma, phases)` replaces `set_installer_max`; the snapshot drops the `$GU` fields. Verify: the existing `evse-core` tests and `charger_host` pass, and a proptest shows the resolver output independent of `phases`, voltage and `EnergyCounters` [L1]
- [x] 1.4 `energy::Meter` (pure, D1): zero baseline at boot, wrapping deltas, nJ and ms remainders, snapshots not later than the previous one ignored, implausible delta discarded and re-baselined, session exact from `at_plug_in`, reconciliation with debounced presence, reset or import applied with the energy counted since staging. Verify: tests for "One hour at 16 A single-phase" through the meter (±1 Wh), the four restart scenarios, "Unplug", "Plug-in after a previous session", plug-in then unplug and unplug then plug-in in one window, an older snapshot, a re-baselined snapshot holding a plug-in, and a plug-in while a session is open (close-save) [L1]
- [x] 1.5 Property test: the total never decreases except by reset or import, the session equals the energy since the last plug-in, and missed or repeated snapshots change nothing. Scoped to plug-ins seen since boot (D3). Verify: proptest with 10,000 cases [L1]

## 2. `config` and `nvs-map`: phase count and energy record

- [x] 2.1 Per-kind record versions `current_version(key)`, replacing the global `SCHEMA_VERSION` use in encode, decode and `FormatGate` (D4, A4); `ROLLBACK_SAFE` unchanged, the module doc of `formats.rs` reworded (D9). Verify: existing `config` tests pass, plus one test per kind for "newer version reads as unreadable" [L1]
- [x] 2.2 Installer record v2 `{max_current_ma, phases}`: v1 decodes as `phases = 1`; before the mark the record is written (or created at commissioning) in v1 while `phases = 1`, otherwise the write waits (D9). Verify: golden v1 and v2 records, the write version chosen per job (v1 when `phases = 1` and v2 not allowed yet), a single-phase commissioning before the mark stored at once in v1, a three-phase PUT refused in `stage_installer` when v2 is not allowed (v1, absent or unreadable record), `phases_defaulted` set only for a v1 record, and an unsaved decrease keeping the stored phase count [L1]
- [x] 2.3 `validate_installer(max_ma, phases)` with field `phases`. Verify: tests for "Two phases" and "Commissioning stores the phase count" [L1]
- [x] 2.4 `RecordKey::Energy = 6`, `map_code` 0x0C (with a note that a 7th kind needs a new scheme), `KEY_SLOTS` and `EnergyV1` with `importable`. Verify: `nvs-map` tests with 6 keys through a collection, and decode, CRC-damage and arbitrary-bytes tests; absent and unreadable give 0 and importable, with `energy_meter_unreadable` only when unreadable [L1]
- [x] 2.5a The `ConfigManager` owns the `Meter`; `observe_energy` and its triggers: periodic 300 s after the last attempt, close-now, `flush_energy` and `energy_attempt_ended_since` (an attempt started and ended after `t_req`); `flush_energy` only makes the job due; energy checked in its own `next_op` branch (A15). Verify: tests for "Long charge", "Idle charger", "Failed save", "Installer restart during a charge" (flush) [L1]
- [x] 2.5b Writer order (energy last) and job rules (a reset or import job never replaced by a periodic one). Verify: tests for "Off during a meter save" and the property "a value read before an applied reset or import is never stored after it" [L1]
- [x] 2.6 Reset and import jobs (D7): ticket and completion, `importable` rules, stored `phases`, `session_changing` checked on core 0 once a status reading later than the `$GU` answer was observed, refusal before the mark, `busy`, one more `reports` entry. Verify: tests for "Reset", "Reset not saved", every import scenario including "Import while the vehicle is being unplugged", the invariant "a status reading taken before the `$GU` answer never passes the import check", and a dropped client [L1]
- [x] 2.7 Factory reset: energy observation ignored and jobs dropped from `factory_reset()` on; erase order Off, energy, installer, and so on. Verify: tests for "Factory reset during a charge" and "Meter erased by the reset", and the random power-cut property test extended with key 6 [L1]
- [x] 2.8 Wear: an energy pattern (one store per 300 s with user automation) in `tools/nova-nvs/tests/wear.rs`, and `nova-nvs provision --phases`. Verify: ≤ 0.012 erases per store with the energy record, and a lifetime of at least 20 years in the worst case of design D6 (criterion changed from ≤ 0.01 by the owner, 2026-12-19: the energy record is larger than the median user record), with the figures copied into design D6 [L1] — 2026-12-19: 0.0118 (energy alone), 0.0101 (mix); worst case with automation about 43 years (`scenario_wear_of_energy_stores_is_measured`, dd3c9cc1)

## 3. `rapi`: `$GU` on request only

- [x] 3.1 Remove `Poll::Energy` and the snapshot's energy field. Verify: test for "No periodic read" over 600000 ms synced [L1]
- [x] 3.2 `Link::request_energy_read()`: one slot, served after control commands while synced. Verify: tests for "Read while synced", "Read while the link is down" and a control command overtaking a pending read [L1]

## 4. `api`: state and installer routes

- [x] 4.1 State: `energy {session_wh, session_charge_time_s, session_open, total_wh}` from the meter, and `measurements.power_w`; the three old fields dropped; Nova-stalled staleness. Verify: `crates/api/tests/handlers/state.rs` scenarios [L1]
- [x] 4.2 `installer/limits` with `phases` required (400 when missing, 422 when invalid), `phases_defaulted`, 409 `image_not_confirmed` for a v2-needing PUT before the mark (never queued); installer fields kept off the stream. Verify: handler tests for every modified scenario and the stream-guard test [L1]
- [x] 4.3a `GET installer/energy` with the 5000 ms read bound and null fields on a failed, busy or late read. Verify: handler tests for both scenarios and the busy slot [L1]
- [x] 4.3b `POST installer/energy/import` and `.../reset` with every code of their requirements, including 504 `save_pending`. Verify: handler tests for each scenario and each code [L1]
- [x] 4.4 `api/openapi.yaml`, with `api_version` unchanged. Verify: `api/check.sh` and the contract test pass [L1]

## 5. Firmware glue

- [x] 5.1 Load key 6 at boot, excluded from `records_readable` (D4); the `config` task calls `observe_energy` with each snapshot's counters (core 0). Verify: `NOVA_LINT=1 firmware/esp32/build.sh test esp32s3` and the `release esp32` size gate pass, with the size delta recorded here [L1] — 2026-12-18: `release esp32` 1,133,776 B (gate 1,172,864 B, headroom 39,088 B), +27,568 B vs 4461e9a (1,106,208 B; the delta covers groups 1–5 and 7, the embedded UI grew from 76,336 to 79,345 B gzipped); `test esp32s3` 1,188,624 B
- [x] 5.2 `restart.rs` condition (5) (D5): one energy attempt when dirty, started only with ≥ 1400 ms of the bound left, no user write pending or due, and the last store ≤ 700 ms (store duration recorded by the `config` task); skipped before the mark, on read-only storage and during a factory reset. Verify: the existing restart L2 scenarios still pass; new ones in 6.2 [L2] — 2026-12-18: L1 only (builds with `NOVA_LINT=1`; `api::reset::EnergyFlush` host tests in `crates/api/tests/handlers/reset.rs`); the L2 restart scenarios run in 6.2 — 2026-12-19: L2 PASS (`test_scenario_nova_restart_during_a_charge`, c8257e98, esp32s3 `test` image on 21ed3aec: flush Asked and waited before `settled`; existing restart scenarios pass in the full smoke)
- [x] 5.3 The energy read slot from the API to the link (D8), with `busy` for a second request. Verify: it builds with `NOVA_LINT=1`; L2 in 6.4 [L1]
- [x] 5.4 `ENERGY_RESULT` signal in `deliver()` (`config_task.rs`) and the import and reset handlers' 5000 ms wait. Verify: it builds with `NOVA_LINT=1`; L2 in 6.4 covers a completed import and reset [L1]

## 6. L2 scenarios (emulated chain)

- [x] 6.1 `tests/l2/test_scenarios.py` and `tests/l2/test_web_ui_api.py` read `energy.*`; a three-phase fixture checks `power_w` ≈ 3 × V × I and the energy rate. Verify: `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke` passes [L2] — 2026-12-19: L2 PASS, `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke` on c9e908f8 (esp32s3 `test` image from 21ed3aec, firmware unchanged since): 281 passed, 10 skipped (manual soaks and wear, SNTP full schedule, esp32 emu-only), 0 failed, 2 h 05 min; `test_console_load` dual gap did not recur; heap table re-baselined in design A16 (`test_stream_heap.py`: 2 streams + upload admitted, 3 streams + upload a measured 503 `busy`)
- [x] 6.2 Nova restart during a charge: the session continues from the last save, and an installer restart saves first. Verify: new L2 test passes [L2] — 2026-12-18: `test_energy_meter.py::test_scenario_nova_restart_during_a_charge` passes on 21ed3aec (`restart: energy flush Asked (waited for it true)` before `settled`; a chip reset restores the save, not the energy since)
- [x] 6.3 Controller reboot (`$FR` through the relay) with the vehicle plugged: the session stays open. Verify: new L2 test passes [L2] — 2026-12-18: `test_scenario_controller_reboot_keeps_the_session` passes; simulator states seen: `$AT 00 00 16 4000` (boot reading, no presence), then `$GS` state 02 with vflags 0x4100 until `$SB`, then 0x0100; the simulator never reports state 0x00 itself, and keeps the relay-closed flag in its sleeping state (so the console `$FR` needs the vehicle to stop asking, not a pause)
- [x] 6.4 Import and reset through the API with the relay's `--augment`: the import sets `$GU` × phases + session, a second import gets 409, a reset makes the import allowed again. Verify: new L2 test passes [L2] — 2026-12-18: `test_scenario_energy_import_and_reset` passes (also `controller_total_changed`, `busy` for a read and an import during a pending read, `link_not_ready` with the link cut, and no `$GU` polling)
- [x] 6.5 Off behind a collecting energy store: flood the map until an energy store collects, then set Off during it. Verify: the Off is stored within the `config` Off bound (assert ≤ 1000 ms) [L2] — 2026-12-18: `test_off_behind_a_collecting_energy_store` passes with `nova-nvs --aged-for-energy` (the map aged by user stores instead of flooded at run time; six keys): the energy store collected (21 calls, 1 erase, 441 ms) and the Off was stored 500 ms after it began (450 ms after the request); installer-store variant with six keys (`six-keys`): 441 ms store, Off 500 ms; esp-emu guest time, indicative only

## 7. Web UI

- [x] 7.1 Phase control (single-phase preselected) at commissioning and on the limits page, with the assumption text, the voltage-per-phase label and the confirmation prompt when `phases_defaulted`, in EN and FR. Verify: `npm test` for every scenario of "The installer chooses the phase count" [L1]
- [x] 7.2 Power from `measurements.power_w`; details, session figures shown after unplug, and the Status total from `energy.*`. Verify: `npm test` for the modified web-ui scenarios [L1]
- [x] 7.3 Installer "Energy meter" page: total, import preview with confirmation, unavailable when not allowed, re-read on 409 `controller_total_changed`, reset with confirmation. Verify: `npm test` for the import and reset scenarios [L1]
- [x] 7.4 UI checks and build. Verify: `cd web-ui && npm run check && npm test && npm run build`, `firmware/esp32/ui/` regenerated, gzip size under 92,160 B [L1]

## R. Run-state fixes found by the `charger_invariants` proptest (pre-existing on main)

- [x] R.1 Seed 61026e16: an `$AT` showing the boot lock again after it was seen released is reboot evidence; the run command of the previous boot is cleared (rapi fe7c1c9b; spec deltas `rapi-link` "Reboot during a link cut" and `charge-control` "A sleep reported while the link is down is external"). Verify: `link_start::at_showing_the_boot_lock_again_ends_the_run_command_of_the_previous_boot` and `charger_invariants::regression_relocked_sleep_reported_while_down_is_external` fail without the fix; safety review 2026-12-18 OK [L1]
- [x] R.2 Seed 1e01bd9d: the 0x00 of `Enable()` read after Nova's `$FE` is not a boot marker, so a reboot right after it keeps the minimum off time (evse-core bedd2d8b). Verify: `regression_enable_0x00_read_after_the_wake_is_not_a_boot_marker` fails without the fix; safety review 2026-12-18 OK [L1]
- [x] R.3 Synced-link test of the `$AT` relock rule (safety review): synced, lock released, `$AT` with 0x4000 → no `$SB`, run command cleared, exactly one `ControllerRebooted { lost_notice: true }` after the next `$GS`. Verify: `link_start::scenario_boot_lock_shown_again_by_an_at_while_synced` passes, and fails without the rule of fe7c1c9b [L1]
- [x] R.4 Seed 09586d7e ("SB at 91000 ends an external stop of 1 without a resume"): diagnose and fix. Oracle bug, not the charger: the resync's closing gate dropped a press's pending `stop_resumes` entry and the hold's `ResumeCancelled` then removed one more, the `Resume` command's whose `$FE` was taken; the harness counts the press's entries still in `stop_resumes` apart. Verify: seed passes, `charger_invariants::regression_cancelled_press_after_a_gate_drop_keeps_the_command_resume` fails without the fix [L1]

## S. Pre-archive safety review (2026-12-18, verdict fix-before-archive)

- [x] S.1 Close-save spacing (≤ 1 per 60 s) against a flapping pilot; spec scenario "Flapping vehicle", design D5. Verify: host tests pass [L1]
- [x] S.2 Phase provenance from one source (the manager) in `GET installer/limits`; spec requirement "A phase count not chosen by the installer is marked defaulted". Verify: a single-phase PUT stored in v1 before the mark reads `phases_defaulted` true in the same boot [L1]
- [x] S.3 Failure-mode row for the installer `phases` write (design), the provenance requirement (specs/config, specs/local-api) and the six-item self-checks recorded below [L1]

Safety self-checks of the safety-path diffs (from the implementers' reports, checked by the group reviews):
- Link energy slot and "status soon" (rapi, 3.2, 5.3): synchronous, no await; checked in `pick_synced` when the frame is taken; slot freed on link down, reboot, unsupported; never ahead of a control op (tested); one reply timeout worst case.
- `ENERGY_READ` cross-core slot (firmware 5.3): each transition owned by one core inside one critical section; handlers take only their own id; answer stamped on core 1 after the bytes, strict `>` against the reading time; a dropped handler's read is freed by the answer, link loss or its deadline.
- Restart flush (5.2): decided under the manager lock once the other conditions are clear; never extends the bound beyond one attempt; released by a factory reset; a failed store ends it (≤ 5 min lost).
- Manager energy jobs (2.5–2.7): sans-IO under the manager lock; energy last in `next_op`; staged values never stored by a periodic save; one completion per ticket; factory reset drops or refuses jobs and never reschedules a store in flight.

## 8. Hardware (owner only; agents never tick these)

- [ ] 8.1 Bench unit, no vehicle: OTA onto a unit holding an installer v1 record. Pass: it reads as single-phase; the meter is at 0 and importable with no warning; three-phase is stored after the mark and survives a restart; import from the bench controller's `$GU`; `flash_erases` recorded after 24 h [L3]
  - 2026-12-19, owner report on test charger .147 (16 MB WiFi v1 board, controller 8.2.3.EU, release esp32 image e57b5df by OTA): import from `$GU` done and OK (owner). Read by the coordinator after it: `total_wh` 534,720, session 0, installer `phases` 1 with `phases_defaulted` false, no warning, `flash_erases` all 0 at t0. Owner then set three phases and restarted: the setting was kept; set back to one phase (read after it: `phases` 1, not defaulted, `total_wh` 534,720 kept over the restarts). Still open: `flash_erases` after 24 h. Not ticked (owner ticks group 8)
- [x] 8.2 Real charger with a vehicle (alongside `v1-real-charger-validation` group 2): a charge of at least 30 min. Pass: session energy within 5 % of an independent meter; unplug and replug resets the session; a Nova restart mid-charge continues it [L3] **Moved to `v1-real-charger-validation` task 2.8 (owner decision 2026-12-20).**
- [x] 8.3 Controller reboot with a vehicle plugged on the real controller (probe A12 on hardware): reboot from the console while not charging. Pass: Nova's session stays open; the states seen are recorded [L3] **Moved to `v1-real-charger-validation` task 2.9 (owner decision 2026-12-20).**

## Workflow follow-up

- Update plan M2 item 6, bullet 2, in `plans/2026-12-08-plan-openevse-nova.md`: energy is now computed and saved by Nova, every 5 min.
- Mark `v1-real-charger-validation` task 3.2 as superseded by this change.
- Code review per group (read-only `rust-dev`; `senior-dev` for groups 1.4, 2.5 and 5.2), then `safety-reviewer` on the diff before archive.
- Archive with `/openspec-archive-change` once the L3 tasks are reported.
