## 0. Gate

- [ ] 0.1 One design review by a fresh `architect` and one by the `safety-reviewer`. Check: no open high or medium finding.

## 1. Implementation

- [ ] 1.1 Judge of the tests (`charger_support`: `unlock.rs`, `mod.rs`, `crash.rs`) set to the invariant of the design: an unlock is allowed during any stop, never with a gate that keeps the lock or a foreign button, and the external stop, the user pause and the mode are the same after it. Models of `charger_health` and `charger_voltage_differential` corrected. Check: the suite passes on the present code [L1]
- [ ] 1.2 Tests first, one per new or changed scenario: `charger_wait_unlock.rs` (external stop, Off, user pause, load shedding, pause right before the release, gates that keep the lock, the owner's sequence with both restarts), `charger_schedule.rs` (car swapped), `charger_local_resume_hold.rs`, `charger_shedding.rs`, `charger_solar_resume.rs`, `charger_commands.rs`, `end_to_end.rs`. Check: the new ones fail on the present code [L1]
- [ ] 1.3 `Charger::pause_unlocks()` as D1. Check: `cargo test -p evse-core -p rapi`; each condition of D1 taken out in turn makes a test fail [L1]
- [ ] 1.4 A setting is written after both restarts, without a vehicle, and refused before the release. Check: L2 test in `test_controller_settings.py`; the same sequence with a resume sends one `$FE` [L2]

## 2. End

- [ ] 2.1 One code review by a read-only `senior-dev` and one by the `safety-reviewer`. Check: no open high or medium finding.
- [ ] 2.2 `tools/check.sh` on the final tree, `release esp32` size reported. Check: every job passes [L1, L2]

## 3. Hardware

- [ ] 3.1 Test charger, no vehicle: in Off, restart the controller, then Nova; choose Normal. Within a minute the console shows `$GS` without the lock flag 0x4000, the status is unchanged, no `$FE` was sent, and the controller maximum can be saved [L3, owner]
