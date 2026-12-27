## 0. Gate

- [x] 0.1 On the test charger, after a sync: the answer to `$FF B 0`. Result (2026-12-27): `$NK` with the sequence id (F9); there is no button to press (F8) [L3]
- [x] 0.2 One review of the design by the `safety-reviewer`, functional and technical points included. Check: no open high or medium finding. Result (2026-12-27): no way found to undo a person's stop; F1 to F3 and F5 confirmed in the source; four medium and seven low findings, all corrected in the deltas, the design and the tasks

## 1. Implementation

- [x] 1.0 `rapi`: "D" prefix in `Variant::parse` (D7). Tests first: `D9.0.0.legacy`, `D9.0.0`, `X9.0.0`, `D`, `DD9.0.0`, `D8.5.0` (unknown, flag 0x2000 still reported), and the cable detection active with flag 0x0040. Check: `cargo test -p rapi` [L1]
- [x] 1.1 Controller model (D6): no button when the letter is missing; a second model that accepts the command and keeps its flag; a third, of an old version, that refuses it and has a live button. Move the "local button" tests to the second. `charger_support/crash.rs`: an absent button cannot be pressed. Check: the `rapi`, `evse-core` and `api` tests pass on the present code. Result (2026-12-27): 2638 tests of the three crates pass, no source file changed [L1]
- [x] 1.2 `rapi`: outcome of a refused write (F6), and silence ends as failed (D8). Tests first. Check: `cargo test -p rapi`. Result (2026-12-27): 6 tests failed before the code, 553 pass after [L1]
- [x] 1.3 `evse-core`: the three states and `no_local_press()` (D1 to D4). Tests first, one per scenario; the table of `charger_hand_over.rs` gets the absent button. Check: they fail on the present code, then pass; taking a timeout, or a version 7, as absent each fail a test. Result (2026-12-27): 11 tests failed before the code; 2111 tests of `evse-core` and `api` pass after; the first change fails 3 tests, the second 2, and not comparing the sync generation 2 [L1]
- [x] 1.4 Random tests: `charger_invariants` with the four kinds of button (owned, absent, kept by the controller, old version) and restarts of Nova. Invariant: no `$FE` without a user after a stop made at the charger. Check: pass at default size, plus one long run by hand. Result (2026-12-27): default size passes (1134 tests of `evse-core`), then `PROPTEST_CASES=120000` in 7.5 min; 16,840 of those crash cases hand a pause over without a button; version 7 taken as absent fails six properties [L1]
- [x] 1.5 `nova-rapi-relay`: an option that refuses `$FF B`. Scenario: load shedding stop, restart of Nova, charge resumed alone; the same with a user pause, which stays; an update during a pause by the update only. Check: all three pass in the emulated chain. Result (2026-12-27): `test_restart_without_button.py` 4 passed (one `$FE`, 38 s after the restart, then 30 s after the update), `test_ota_handover.py` 9 passed, relay tests 42 passed [L2]

## 2. End

- [x] 2.1 One code review by a read-only `senior-dev` and the `safety-reviewer` on the diff. Check: no open finding. Round of 2026-12-27: no high finding. Applied: a single refusal, or one next to an `$OK`, no longer counts (D9); the oracle of a held user pause keeps what Nova knew at each wake; step 3.1 (d). The `safety-reviewer` then read the fixes: GO
- [x] 2.2 `tools/check.sh` on the final tree. The sentence on updates and restarts in the guides, if any, is still right. Check: every job passes [L1, L2]. Result (2026-12-27): all six jobs concerned pass (1,023 s), `release esp32` 1,240,848 B; the guides stay right

## 3. Hardware

- [x] 3.1 Test charger on 9.x, no vehicle, as in task 8.1 of `m2-pause-across-restart`: (a) load shedding stop, installer restart, limit raised: "paused by Nova" at the first reading, one `$FE`, no Resume; (b) the same with a user pause: "paused externally", no `$FE` for 5 min, then a Resume works; (c) an update during a stop, from an image that already contains this change; (d) a restart of the controller during a wait for a schedule slot: `$FS`, then `$SB` after the minimum off time, the controller still asleep, no `$FE` before the slot [L3]
      Result (2026-12-27, controller `D9.0.0.legacy`, no vehicle, build `bfd5036`): `$FF B 0` refused twice after a sync, no warning.
      - (a) and (c): "paused by gate" at the first reading, no `$FE` before the limit was raised, then one `$FE` and no Resume.
      - (b): "paused externally" for 5 min without `$FE`, then a Resume works.
      - (d): the controller, restarted with `$FR` from the console, was paused again at once and woken once, 30 s after the slot opened. No `$SB`: the boot lock is disabled on this controller (`$GE` flag 0x2000), so the release without a button is verified at L1 only.
      - The update that installed this change left "paused externally", as expected, and needed one Resume.
