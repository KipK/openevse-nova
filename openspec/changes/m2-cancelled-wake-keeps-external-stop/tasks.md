# Tasks

## 1. Reproduce (before the fix)

- [ ] 1.1 [L1] `charger_run_state.rs`: scenario "Resume cancelled after its `$FE` got no answer" through `ChargerHarness`: external stop, `Resume`, `$FE` with no reply, gate "installer configuration invalid" closing (a) while the `$FE` is in flight, (b) after its timeout and before a re-send, (c) after a bare `$NK`; `$FS` accepted while asleep. Assert status "paused externally" after the next 0xFE reading and no `$FE` after the gate reopens and the dwell passes. Verify: fails on `main` (the status reads `Nova(Gate)` and `$FE` is sent).
- [ ] 1.2 [L1] Oracle (design D2): `ChargerHarness` no longer zeroes `pending_stop_resumes` when a `$FE` is taken; update the field docs. Run `charger_invariants` (raising the case count locally if needed) until it finds the gap; keep the seed in `charger_invariants.proptest-regressions`. Verify: the seed fails without the fix.

## 2. Fix

- [ ] 2.1 `run_state.rs` (design D1): `wake_sent(true)` keeps `resume_ends_stop`; `resume_answered` clears it before cancelling; update the doc comments of `resume_ends_stop`, `wake_sent` and `cancel_resume`. Verify: 1.1 and the seed of 1.2 pass.
- [ ] 2.2 [L1] Unit test `dropped_resume_latches_the_external_stop_again`: "`$FE` taken" now latches on cancel; add "`$FE` answered then cancelled does not" and "active reading after the cancel ends it". Verify: `cargo test -p evse-core`.
- [ ] 2.3 [L1] `charger_run_state.rs`: scenario "Lost `$FE` that did wake the controller" (`Override::ReplyLost`): the next active reading clears the stop and the gate's `$FS` is resumed after the dwell. Verify: passes.

## 3. Verify and review

- [ ] 3.1 [L1] Workspace host checks: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`. Verify: all green.
- [ ] 3.2 `safety-reviewer` on the diff (RAPI resume attribution). Verify: verdict PASS, or findings folded in.
- [ ] 3.3 `openspec validate m2-cancelled-wake-keeps-external-stop --strict`. Verify: valid.
