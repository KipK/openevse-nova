## 0. Before any code

- [ ] 0.1 Design review (fresh `architect`) and safety review (`safety-reviewer`) of `design.md` and the delta; findings folded in

## 1. Link (`crates/rapi`, `senior-dev`)

- [ ] 1.1 The seed of the archived `m2-schedule-boost/tasks.md` in `link_voltage_props.proptest-regressions`; it fails before the fix. Verify: the failure shown once [L1]
- [ ] 1.2 D1, with a test per scenario, and one per step (`$GV`, `$GY`, `$SY`, `$GE`, `$GC`, `$GS`) for one refusal and for two. Verify: `cargo test -p rapi` [L1]
- [ ] 1.3 D2, with a test per scenario, the deadline of the next check included. Verify: `cargo test -p rapi`; `scenario_random_voltage_sequences` and the invariant tests with `PROPTEST_CASES=200000` or as many as a minute allows [L1]
- [ ] 1.4 The random voltage test also checks that the heartbeat is available at the end of the healthy minute. Verify: it fails without D1 [L1]
- [ ] 1.5 Code review by another `senior-dev`, and `safety-reviewer`; findings fixed

## 2. End

- [ ] 2.1 `tools/check.sh` on the merged tree, push, CI green [L1, L2]
