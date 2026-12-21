# Tasks

## 1. Reproduce (before the fix)

- [x] 1.1 [L1] `charger_run_state.rs`: scenario "Resume cancelled after its `$FE` got no answer" through `ChargerHarness`: external stop, `Resume`, `$FE` with no reply, gate "installer configuration invalid" closing (a) while the `$FE` is in flight, (b) after its timeout and before a re-send, (c) after a bare `$NK`; `$FS` accepted while asleep. Assert status "paused externally" after the next 0xFE reading and no `$FE` after the gate reopens and the dwell passes. Verify: fails on `main` (the status reads `Nova(Gate)` and `$FE` is sent).
- [x] 1.2 [L1] Oracle (design D2): `ChargerHarness` no longer zeroes `pending_stop_resumes` when a `$FE` is taken; update the field docs. Run `charger_invariants` (raising the case count locally if needed) until it finds the gap; keep the seed in `charger_invariants.proptest-regressions`. Verify: the seed fails without the fix.

## 2. Fix

- [x] 2.1 `run_state.rs` (design D1): `wake_sent(true)` keeps `resume_ends_stop`; `resume_answered` clears it before cancelling; update the doc comments of `resume_ends_stop`, `wake_sent` and `cancel_resume`. Verify: 1.1 and the seed of 1.2 pass.
- [x] 2.2 [L1] Unit test `dropped_resume_latches_the_external_stop_again`: "`$FE` taken" now latches on cancel; add "`$FE` answered then cancelled does not" and "active reading after the cancel ends it". Verify: `cargo test -p evse-core`.
- [x] 2.3 [L1] `charger_run_state.rs`: scenario "Lost `$FE` that did wake the controller" (`Override::ReplyLost`): the next active reading clears the stop and the gate's `$FS` is resumed after the dwell. Verify: passes.

- [x] 2.4 [L1] Design D3: `charger_run_state.rs` `resume_during_a_cut_survives_a_lost_reboot_without_a_sleep_read` becomes `resume_during_a_cut_is_cancelled_by_the_gate_the_cut_closes` (no `$SB`, "paused externally", a new `Resume` releases the lock); spec delta for "A sleep reported while the link is down is external" based on the `m2-phases-energy-meter` text; doc of `RunLatches::sleep_reported_while_down`. Verify: passes; `openspec validate --strict`.

## 3. Verify and review

- [x] 3.1 [L1] Workspace host checks: `cargo fmt --all --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace && RUSTDOCFLAGS='-D warnings' cargo doc --workspace --no-deps`. Verify: all green.
- [x] 3.2 `safety-reviewer` on the diff (RAPI resume attribution). Verify: verdict PASS, or findings folded in. Done 2026-12-20: verdict FIX (code safe, no new release path); findings folded in: facts table and failure-mode rows in design.md, D1 note on a late answer to an earlier decision, no-window status assertions in the L1 scenario, oracle limits recorded in D2 (a proptest op for lost `$FE` replies left to a separate change).
- [x] 3.3 `openspec validate m2-cancelled-wake-keeps-external-stop --strict`. Verify: valid.
- [x] 3.4 Archive after `m2-phases-energy-meter` (both modify "A sleep reported while the link is down is external"; this delta carries that change's text), or rebase the delta first. Verify: the main spec after both archives holds this change's scenario text. — 2026-12-21: `m2-phases-energy-meter` archived first (ff1ec8c4); its synced text differed from this delta only by the THEN clause changed here.
