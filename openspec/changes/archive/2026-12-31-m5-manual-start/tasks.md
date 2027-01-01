Starts from `main` at 451b08e3 or later, with `m5-round-figures` (design F18, F22). I1 to I9 and R1 to R8 are in the design.

## 0. Before the code

- [x] 0.1 Probe, `web-ui-dev`: the texts, the switch, the Start action and the cuts of D9 without the reserve in a throwaway tree, then the UI build. Check: `tools/ui-size.sh origin/main` gives the real figure; if it is over the budget, the reserve is taken and D9 is corrected. The figure goes to `m5-overrun-signal` too [L1]. Result (2026-12-30): the page adds 164 B and several planned cuts gain nothing; D9 rewritten with seven shortened texts. After the change: -107 B against `origin/main`, 158 B left
- [x] 0.2 Probe, `rust-dev`: the longest user record with entry 3, in a throwaway test on `config/tests/records.rs` ("Every optional entry at its longest"). Check: the length is written in the design, at most 560 B [L1]
- [x] 0.3 Probe, `esp-firmware-dev`: the reset cause logged by the `test` image when the emulator process is started again beside a controller that keeps running. Check: the code is written in F31; if it is neither 1 nor 15, the L2 case of D11 needs a test hook [L2]. Result (2026-12-30): 1, also after `en low` then `en high`; no hook needed
- [x] 0.4 Owner's answers to Q1 and Q2 (design, 8) written in D5 and in the requirement "Normal chosen with a car connected". Result (2026-12-30): yes to both
- [x] 0.5 Design review by the `architect` and safety gate by the `safety-reviewer`. Check: no open high or medium finding. Result (2026-12-30): GO with the last corrections N1 to N3 applied (what "car seen" means, a stored start without the 60 s, the exceptions named). The probes 0.1 to 0.3 were not run yet: a result that changes D9 or D11 is reviewed again

## 1. Core (`evse-core`, `senior-dev`)

- [x] 1.1 `tests/charger_manual_start.rs` on the present harness (`charger_rfid.rs` as the model), with the scenarios of the first requirement of `manual-start`. Each task below begins with the tests of its own scenarios. Check: they fail without the gate [L1]
- [x] 1.2 `constraints.rs`: `Gate::ManualStart` and its input; `keeps_the_lock` lists it among the gates that release the lock. Check: the resolver tests and `only_the_ordinary_gates_release_the_boot_lock` pass [L1]
- [x] 1.3 `user.rs`, `mod.rs`: `start_given`, the gate input (D1, D3), its end once the car is known absent (D4), the restored value beside the session limit. Check: tests I3 and I7; every scenario of "A start without a car seen lasts 60 s" (`vehicle_seen()` for a command or a press, the kept presence for D5 and D6, no 60 s for a restored start), its end being one of the deadlines of `next_deadline_ms`; `m4-rfid` tests unchanged [L1]
- [x] 1.4 `mod.rs`: `Resume` and the short press give the start through `badge_check` (D2, D8). Check: tests I2 and I5, every scenario of "A start waits for what ends by itself", the three scenarios under the boot lock [L1]
- [x] 1.5 `set_wake_options` and `observe_rfid`: the rule of D6, armed and the badge gate read before each change. Check: I9 and one test per scenario of "The option does not stop an authorised charge", the boot order of F25 included; reading the badge gate after the change makes a test fail [L1]
- [x] 1.6 `SetMode` to Normal (D5). Check: "Waiting for sun or a slot", "Charging from the sun, in a slot or by Boost", "Pause, then Normal at once" [L1]
- [x] 1.7 Off to Normal, a test of its own: never started, started, badge required, option off. Check: `$FE` or none as in the scenarios [L1]
- [x] 1.8 The hint after a dip (D11): a `&mut self` setter, after the restores and before the first input. Check: the scenarios of "A dip that restarts only Nova…"; timer flag set, controller reboot before, or a reading after 15000 ms give a user pause; lock shown with the timer off gives Nova's own pause; the tests of the note unchanged [L1]
- [x] 1.9 The state gives `vehicle_connected` as unknown under the boot lock while armed. Check: "Asleep under the boot lock", "Under the boot lock without the option"; the updates and the installer commands judge as before [L1]
- [x] 1.10 `hold_local_resume` takes back an unsent start. Check: "Press during a factory reset", and a Resume after the latch gives no start [L1]
- [x] 1.11 Random test: the option, the start, plug and unplug, the badge requirement, link cuts, controller reboots with the lock, Nova restarts with and without a hint added to the random inputs; the judge checks I1, I2, I3, I6, I8 and I9 at each frame. Check: one run at default size passes; removing each condition of D1, D6 and "known absent" in turn makes a test fail [L1]
- [x] 1.12 `screen.rs`: the state "Press Start" / "Attend Demarrer", at the place given by `controller-display`. Check: the table test, 16 columns at most, "No car", "Started without room" [L1]

## 2. Storage (`rust-dev`)

- [x] 2.1 `schema.rs`: system entry 9 `manual_start`, user entry 3 `start_given`, the rules at the top of the file ("Five may be entries"), the pinned lists of numbers. Check: reference records of 0x80 still read; a record without the entries gives the defaults; an older schema ignores them [L1]
- [x] 2.2 `record.rs`, `manager.rs`: `WakeOptions.manual_start`; `observe_user` takes the start; it is part of the comparison and is written at once, past the 30 s delay and the 10 s floor (D7). Check: "Power cut after a start", "Restart right after a start", "Start right after a change of mode", "Write failure", "Off right after a start"; no write while it does not change [L1]
- [x] 2.3 The random power-cut test of the manager covers the start. Check: I4 at default size [L1]

## 3. API and MQTT (`rust-dev`)

- [x] 3.1 `render.rs`, `route.rs`, `dto.rs`, `installer.rs`, `api/openapi.yaml`: the gate name, the third field of `installer/wake`. Check: contract tests, "Field missing", "No car" [L1]
- [x] 3.2 The worst-case state (D10): the fixture lists the gates that can be closed together, a second fixture has `manual_start`, and a test on the core proves I8. The error test names the two possible sets. Check: `STATE_BUF`, `ERROR_BUF` and `HEAP_RESERVE_HELD_BYTES` are unchanged [L1]
- [x] 3.3 `mqtt/publish.rs`, `api/mqtt.md`: `charge_enabled` reads `OFF` during the wait; `closed_gates` stays within 255 bytes. Check: the scenarios of `mqtt`, the retained `ON` included [L1]

## 4. Firmware (`esp-firmware-dev`)

- [x] 4.1 `control.rs`, `shared.rs`, `config_task.rs`, `schedule_path.rs`, and the caller in `api/src/reset.rs`: the start travels with the session limit in both directions; restored before the options and the first input. Check: `cargo clippy -D warnings` for `esp32` and `esp32s3`, firmware `cargo fmt`; no new task or `.await` before an input call
- [x] 4.2 The hint of D11 from the reset cause, in `control::build` after the restores. Check: a host test of the decision (cause, option, badges, stored start): only causes 1 and 15 give it [L1]. Boot stack not higher than before (`stack` line of the log) [L2]. Result (2026-12-30): the decision is `api::handover::boot_hint`, the host test in that crate; boot main stack 18268 B before and after (L2, `test esp32s3`)
- [x] 4.3 Size of `release esp32`. Check: under the gate of 1,422,864 B, the difference reported. Result (2026-12-30): 1,402,800 B, 3,744 B more than `main` at 01ebae94, 20,064 B under the gate

## 5. Web page and guides (`web-ui-dev`)

- [x] 5.1 The switch on the Vehicle page, its two texts, `lib/system.svelte.ts`; the settings file. Check: page tests; a file without `manual_start` keeps the charger's value [L1]
- [x] 5.2 Charge screen: the Start action, no Start or Resume without a car, the text of the gate, out of the "other items" and of the warning colour. Check: page tests of the scenarios of `web-ui`, `npm run check` [L1]
- [x] 5.3 The cuts kept after 0.1. Check: every removed key has no reader left, "Light settings" still passes, both languages have the same keys, `tools/ui-size.sh origin/main` reported, budget unchanged [L1]
- [x] 5.4 Guides in English and French: user guide ("Charge your car", "Pause and resume"), vehicle, badges (a badge is asked again after a power cut, a start is not), troubleshooting; the help `wake` gets the third option and a title that covers it. The guides say that the option is no protection against other users. Check: `tools/check.sh help`

## 6. Emulated chain (`esp-firmware-dev`)

- [x] 6.1 New `tests/l2/test_manual_start.py` on `chain_unit`: plugged in and waiting with no `$FE`; start over HTTP; unplug, next car waits; start by `$AN 0`. Check: passes on `esp32s3` [L2]
- [x] 6.2 Same file, power: cut during a started charge, cut while waiting, unplugged during the cut, Nova restarted alone right after a start, Nova restarted alone while load shedding holds a started charge (by request, then by a new emulator process, 0.3), also after a cut with the lock still shown. Check: `$FE` or none as in the scenarios, read at the relay [L2]
- [x] 6.3 MQTT: a live `ON` starts, a retained one does not, `charge_enabled` before and after. Check: passes in the MQTT file [L2]
- [x] 6.4 Files that depend on what changed: `test_vehicle_wake.py`, `test_api_routes.py`, `test_auth.py` (body of `installer/wake`), `test_rfid*.py`, `test_session_limit.py`, `test_display.py`, `test_shedding.py`, `test_ota_handover.py`. Check: they pass, those of the badge and those that read `vehicle_connected` without an edit [L2]

## 7. End

- [x] 7.1 Code review by a read-only `senior-dev` and by the `safety-reviewer`. Check: no open high or medium finding
- [x] 7.2 `tools/check.sh` once on the final tree. Check: every job passes [L1, L2]

## 8. Hardware (owner)

- [x] 8.1 Test charger, real car, option on, mode Normal: plug in (relay stays open), Start from the page, unplug, plug in again (waits), Start from Home Assistant [L3, owner]

  Owner decision, 2026-12-31: accepted on the emulated chain, not tried on a charger. `test_manual_start.py::test_scenario_plugged_in_car_waits_until_started` passes the same day on the branch `m5-plug-visible`; the start by MQTT, which Home Assistant uses, is covered by 6.3. Then seen on the production charger, 2026-12-31 about 16:48, Nova `9046623`, controller 9.4.3.core.lcd, Hyundai Ioniq 5 (2022): the car plugged in waited, and charged at 31.7 A after Start on the page, with a limit of 1 kWh set (owner).

- [x] 8.2 Same charger: cut the power at the breaker during a started charge (it goes on by itself), then while a car waits (it still waits, Start works) [L3, owner]

  Owner decision, 2026-12-31: accepted on the emulated chain, not tried on a charger. `test_scenario_power_cut_during_a_started_charge`, `test_scenario_power_cut_while_waiting` and `test_scenario_unplugged_during_the_cut` pass the same day. What a real supply gives as a reset cause stays with 8.4.

- [x] 8.3 A charger with a front button, if one is available: a short press starts, pauses, resumes [L3, owner]

  Owner decision, 2026-12-31: accepted without a real front button; `$AN 0` is covered by the emulated chain (6.1). A problem would come back as an issue.

- [x] 8.4 A development board on the bench, away from the mains: the reset cause logged after a full cut of its supply, after short dips (as short as still restarts it) and after a press on its reset button. Check: 1 or 15 each time, the codes written in F31; any other code goes back to D11 [L3, owner]

  Owner decision, 2026-12-31: accepted without the bench check. The reset cause that a short dip gives on a real board stays unverified; if it is neither 1 nor 15, a started charge held by load shedding at the moment of the dip would stay paused, as by the user, until Resume (D11).
