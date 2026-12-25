## 0. Before any code

- [x] 0.1 Design review (fresh `architect`) and safety review (`safety-reviewer`), 2026-12-25: D1 sound, findings folded in (order in `observe`, reboot scenario with its `$AT 00`, late `$AT`, residuals named)

## 1. Charger (`crates/evse-core`, `senior-dev`)

- [x] 1.1 D1, with a test per scenario, and one for: the stop during the 1 s after a refused probe, a resync that fails and goes down again, `$AB` with its `$AT 00` lost. Comments that become wrong: `run_state.rs` (module header, `sleep_reported_while_down`), `charger_support/mod.rs` l.1317. Verify: the first scenario fails before the change; the link flap fails if the reading is tested before the health clears the flag; `cargo test -p evse-core` [L1]
  - The fake controller (`crates/rapi/tests/link_support`) lowered its current to the heartbeat fallback while asleep, so a resync after a cut of 30 s brought an `$AT FE` that no controller sends (A4): corrected, in a commit of its own.
- [x] 1.2 The random charger test (`charger_invariants`) stops the charge in the middle of a resync after a cut (a property of its own, 2,000 cases, with a coverage counter and a minimum share), and its oracle counts a 0xFE read during that resync like one read while down (`charger_support/mod.rs` l.766-771). The one case left out, by name: a stop while Nova's `$FS` is unsettled. Verify: a fixed sequence fails without D1; the random test passes at its default size [L1]
- [x] 1.3 Code review by another `senior-dev`, and `safety-reviewer`: both pass, 2026-12-25, findings fixed

## 2. End

- [x] 2.1 `tools/check.sh` on the merged tree, push (`47bb73be`), CI green, 2026-12-25 [L1, L2]
- [x] 2.2 Archive with `README.md`

## Safety self-check (1.1, 1.2)

1. Check then use: the flag and the reading are judged in the same synchronous `observe` call.
2. Await points: none in this path.
3. Cancellation and drop: the flag is plain state owned by `Charger`; the link synced or a reboot handled ends it.
4. Partial failure: nothing is written; after a restart of Nova no cut is known and the first reading decides.
5. Time and ordering: no clock is compared, only the order of the lines and of the link events (D1).
6. Invariants: each way to end the cut has a test that fails without it, and the random test judges every stop in the resync but the one of the unsettled `$FS`, which it checks to be that one.
