Base: `main` after `shared-json-codec`.

## 0. Gate

- [x] 0.1 One review of the design by the `safety-reviewer`, functional and technical points included (a bound of a few lines). Check: no open high or medium finding
      Done 2026-12-26, by reading: go with fixes, all applied. The bound can only lower a value; no unsafe path found.

## 1. Link

- [ ] 1.1 Tests first: the scenarios of the spec delta in `crates/rapi/tests`, with and without `$AB`. The oracle of `link_support` also requires every re-sent `$SC` ≤ max(permitted, 6 A) once limits were handed in. In `evse-core`, a cap falling to 0 in the turn of the reboot, no frame lost, with the boot lock on (0x00), off (awake) and with the delay timer (0xFE): `$SC 6 V`, then `$FS`. Check: those with a lower permitted current and `link_invariants` fail on the present code, the others pass [L1]
- [ ] 1.2 The bound in `pick` (D1). Check: 1.1 passes; the present `rapi` tests pass unchanged; sending the target unbounded, and a floor of 0, each fail a test [L1]
- [ ] 1.3 In `charger_support`: the exception for the first `$SC` after a reboot goes away, with `cap_before_rx_ma` and its documentation; the branch for a bound under 6 A stays. `check_resent_corrected` stays and is armed by every reboot that Nova learned of, with `waits_after_a_lost_frame`, and not while a reboot is unread: otherwise nothing would notice a missing retry of a lost `$SC 20 V`. `a_reboot_seen_with_an_overload_is_corrected_in_the_same_resync` and `a_lost_resend_after_an_unseen_reboot_is_corrected_at_the_reply_timeout` expect the bounded value. Check: all `evse-core` tests pass, random ones at default size; the unbounded re-send, and a retry that never comes under a cap of 6 A or more, each fail a random test [L1]

## 2. Reviews and checks

- [ ] 2.1 One code review by a read-only `senior-dev` and the `safety-reviewer` on the diff. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
