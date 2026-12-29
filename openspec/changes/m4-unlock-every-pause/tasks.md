## 0. Gate

- [ ] 0.1 One design review by a fresh `architect` and one by the `safety-reviewer`. Check: no open high or medium finding. Round of 2026-12-29: both found F3b (high), corrected by D1b; the contradictions of the specs, R1, the hand-over and the emulated tests corrected here
- [ ] 0.2 The `safety-reviewer` reads D1b and R1 as corrected. Check: no open high or medium finding.

## 1. Implementation

- [ ] 1.1 Judge of the tests (`charger_support`: `unlock.rs`, `mod.rs`, `crash.rs`) set to the invariant of the design: an unlock is allowed during any stop, never with a gate that keeps the lock or a foreign button, and the external stop, the user pause and the mode are the same after it, but after an unseen reset (`crossed_a_reset`, R1). Models of `charger_health` and `charger_voltage_differential` corrected. A `$SB` that is no unlock keeps every present rule. Check: the suite passes on the present code [L1]
- [ ] 1.2 Tests first, one per new or changed scenario: `charger_wait_unlock.rs` (external stop, Off, user pause, load shedding, pause right before the release, gates that keep the lock, the owner's sequence with both restarts, an external stop with every gate open from 0xFE and from 0x00), `charger_hand_over.rs` (load shedding stop after a controller restart, then a crash: handed over; external stop, user pause and Off: not), `charger_run_state.rs`, `charger_invariants.rs`, `charger_schedule.rs` (car swapped), `charger_local_resume_hold.rs`, `charger_shedding.rs`, `charger_solar_resume.rs`, `charger_commands.rs`, `end_to_end.rs`. Each test that changes is judged one by one, and none loses its check of the `$FE`. Check: the new ones fail on the present code [L1]
- [ ] 1.3 `Charger::pause_unlocks()` as D1 and `evaluate()` as D1b. Check: `cargo test -p evse-core -p rapi`; each condition of D1 and D1b taken out in turn makes a test fail [L1]
- [ ] 1.4 A setting is written after both restarts, without a vehicle, and refused before the release. Check: L2 test in `test_controller_settings.py`; the same sequence with a resume sends one `$FE` [L2]
- [ ] 1.5 The emulated tests that assert the old rule: `test_shedding.py` (lock kept under a shedding stop), `test_controller_faults.py` (`test_scenario_boot_lock`, which needs the lock still shown), `test_smoke_chain.py` (no `$SB` under a pause), and any other found by a search for `SB` and `locked`. Check: these files pass on `esp32s3` [L2]

## 2. End

- [ ] 2.1 One code review by a read-only `senior-dev` and one by the `safety-reviewer`. Check: no open high or medium finding.
- [ ] 2.2 `tools/check.sh` on the final tree, `release esp32` size reported. Check: every job passes [L1, L2]

## 3. Hardware

- [ ] 3.1 Test charger, no vehicle: in Off, restart the controller, then Nova, and stay in Off. Within a minute the console shows `$GS` without the lock flag 0x4000, no `$FE` was sent, and the controller maximum can be saved. The same in Normal after a pause: "paused externally" until Resume [L3, owner]
