Base: `main` after `shared-json-codec`.

## 0. Gate

- [ ] 0.1 Design review by a fresh `architect`, and safety review of the design. Check: no open high or medium finding

## 1. Link

- [ ] 1.1 Tests first: the scenarios of the spec delta in `crates/rapi/tests`, with and without `$AB`. Check: the two with a lower permitted current fail on the present code, the others pass [L1]
- [ ] 1.2 The bound in `pick` (D1). Check: 1.1 passes; the present `rapi` tests pass unchanged; sending the target unbounded, and a floor of 0, each fail a test [L1]
- [ ] 1.3 The exception for the first `$SC` after a reboot goes away in `charger_support` and in its documentation, with the oracle that waited for its correction (`check_resent_corrected`, `waits_after_a_lost_frame`), unless another check needs a part of it; `a_reboot_seen_with_an_overload_is_corrected_in_the_same_resync` and `a_lost_resend_after_an_unseen_reboot_is_corrected_at_the_reply_timeout` expect the bounded value. Check: all `evse-core` tests pass, random ones at default size; the unbounded re-send fails a random test [L1]

## 2. Reviews and checks

- [ ] 2.1 One code review by a read-only `senior-dev` and the `safety-reviewer` on the diff. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]
