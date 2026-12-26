Base: `main` after `shared-json-codec`.

## 0. Gate

- [x] 0.1 One review of the design by the `safety-reviewer`, functional and technical points included (a bound of a few lines). Check: no open high or medium finding
      Done 2026-12-26, by reading: go with fixes, all applied. The bound can only lower a value; no unsafe path found.

## 1. Link

- [x] 1.1 Tests first: the scenarios of the spec delta in `crates/rapi/tests`, with and without `$AB`. The oracle of `link_support` also requires every re-sent `$SC` ≤ max(permitted, 6 A) once limits were handed in. In `evse-core`, a cap falling to 0 in the turn of the reboot, no frame lost, with the boot lock on (0x00), off (awake) and with the delay timer (0xFE): `$SC 6 V`, then `$FS`. Check: those with a lower permitted current and `link_invariants` fail on the present code, the others pass [L1]
      Done 2026-12-26: three scenarios of the new requirement in `link.rs`, each with `$AB` and with a reboot shown by the voltage of a `$GG`; the pause in the turn of a reboot in `charger_shedding.rs` (0x00, awake, 0xFE). On the present code the two with a lower cap, the pause and the random tests of `link_invariants` failed (`SC 32 V re-sent above the 6 A cap`), also `unseen_resets_without_a_boot_lock_start_no_charge_above_the_target`; the cap that rises passed.
- [x] 1.2 The bound in `pick` (D1). Check: 1.1 passes; the present `rapi` tests pass unchanged; sending the target unbounded, and a floor of 0, each fail a test [L1]
      Done 2026-12-26: all `rapi` tests pass, the present ones unchanged. The target unbounded, and a floor of 0, each fail the scenarios and `link_invariants`.
- [x] 1.3 In `charger_support`: the exception for the first `$SC` after a reboot goes away, with `cap_before_rx_ma` and its documentation; the branch for a bound under 6 A stays. `check_resent_corrected` stays and is armed by every reboot that Nova learned of, with `waits_after_a_lost_frame`, and not while a reboot is unread: otherwise nothing would notice a missing retry of a lost `$SC 20 V`. `a_reboot_seen_with_an_overload_is_corrected_in_the_same_resync` and `a_lost_resend_after_an_unseen_reboot_is_corrected_at_the_reply_timeout` expect the bounded value. Check: all `evse-core` tests pass, random ones at default size; the unbounded re-send, and a retry that never comes under a cap of 6 A or more, each fail a random test [L1]
      Done 2026-12-26: all `evse-core` tests pass. "Unread" is the count of controller boots (`boots`, new in the fake controller), not `reboot_unread`: that one compares times and states, so it put off nearly every judgement to the next `$GS`, and took the `$AT 00` of a second reboot for its reading (false alarm in 20,000 cases, at 32 A). With the count: no alarm in 40,000 cases of `charger_invariants` and `charger_solar_properties`, 20,000 of `charger_session_limit_properties` and `charger_vehicle_limit_properties`, 10,000 of `charger_schedule_properties`. The unbounded re-send fails random tests in at least five files. The retry that never comes passed every random test, because the generators forgot the lost answers at each reboot: they no longer do in the solar and session limit files. It now fails `charger_solar_properties` in 4 runs of 8, and always `a_lost_resend_within_a_lower_cap_is_retried_at_the_reply_timeout`, added for that. `charger_schedule_properties` still forgets them: there a `$SC` can be refused without a value, and the stored maximum then stays up to 1 s after `$FS` (known failure mode of the design).

## 2. Reviews and checks

- [x] 2.1 One code review by a read-only `senior-dev` and the `safety-reviewer` on the diff. Check: no open finding
      Done 2026-12-26: go from both, no defect. Their low findings are closed, in the tests and comments only: after a reboot the oracle now judges every cap, user limit and installer maximum included, and `charger_shedding` loses the answer to the re-sent `$SC` in half of its reboots. The retry that never comes now fails its random test in 5 runs of 5.
- [x] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
      Done 2026-12-26: every job passed (1,159 s); `release esp32` 1,256,528 B, 48 B more. No hardware task: a cap that falls in the very turn of a controller reboot cannot be provoked on a charger.
