## 0. Before any code

- [x] 0.1 Design review (fresh `architect`) and safety review (`safety-reviewer`) of the first draft, 2026-12-25: neither passed. Folded in: the wait of 1000 ms, what clears the mark, the refused probe, the failure modes; the check every 30 s dropped
- [x] 0.2 `safety-reviewer` on this version: passed, 2026-12-25

## 1. Link (`crates/rapi`, `senior-dev`)

- [x] 1.1 The sequence found as a test of its own (a seed dies with a change of the generator), and its seed in `link_voltage_props.proptest-regressions`. Verify: both fail before the fix [L1]
- [x] 1.2 D1, with a test per scenario, and for each of the six commands one refusal and two; the next deadline during the wait, and no frame before it (the runtime would spin); the wait delays neither the re-send after `$AB` nor the `$GV` that follows it. Verify: `cargo test -p rapi`; the burst test fails without the wait [L1]
- [x] 1.3 `scenario_random_voltage_sequences` also checks the heartbeat at the end of the healthy minute, and `link_invariants` no longer accepts `Unsupported` at its end unless the controller refuses. Verify: both with as many cases as a minute allows, three seeds [L1]
- [x] 1.4 Code review by another `senior-dev`, and `safety-reviewer`, 2026-12-25: both pass, findings fixed

## 2. End

- [x] 2.1 `tools/check.sh` on the merged tree, push (`47152e27`), CI green, 2026-12-25 [L1, L2]
