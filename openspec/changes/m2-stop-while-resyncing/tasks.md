## 0. Before any code

- [x] 0.1 Design review (fresh `architect`) and safety review (`safety-reviewer`), 2026-12-25: D1 sound, findings folded in (order in `observe`, reboot scenario with its `$AT 00`, late `$AT`, residuals named)

## 1. Charger (`crates/evse-core`, `senior-dev`)

- [ ] 1.1 D1, with a test per scenario, and one for: the stop during the 1 s after a refused probe, a resync that fails and goes down again, `$AB` with its `$AT 00` lost. Comments that become wrong: `run_state.rs` (module header, `sleep_reported_while_down`), `charger_support/mod.rs` l.1317. Verify: the first scenario fails before the change; the link flap fails if the reading is tested before the health clears the flag; `cargo test -p evse-core` [L1]
- [ ] 1.2 The random charger test (`charger_invariants`) stops the charge in the middle of a resync after a cut (an operation of its own, with a coverage counter and a minimum share), and its oracle counts a 0xFE read during that resync like one read while down (`charger_support/mod.rs` l.766-771). The one case left out, by name: a stop while Nova's `$FS` is unsettled. Verify: a fixed sequence fails without D1; as many cases as a minute allows pass, three seeds [L1]
- [ ] 1.3 Code review by another `senior-dev`, and `safety-reviewer`; findings fixed

## 2. End

- [ ] 2.1 `tools/check.sh` on the merged tree, push, CI green [L1, L2]
- [ ] 2.2 Archive with `README.md`
