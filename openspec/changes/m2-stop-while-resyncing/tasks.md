## 0. Before any code

- [ ] 0.1 Design review (fresh `architect`) and safety review (`safety-reviewer`) of `design.md` and the delta; findings folded in

## 1. Charger (`crates/evse-core`, `senior-dev`)

- [ ] 1.1 D1, with a test per scenario, and one for: the stop during the 1 s after a refused probe, a resync that fails and goes down again, a plain link flap (Nova's pause stays Nova's), the unsettled `$FS` whose `$AT FE` comes during the resync. Verify: the first scenario fails before the change; `cargo test -p evse-core` [L1]
- [ ] 1.2 The random charger test (`charger_invariants`) reaches a local stop during such a resync, and its rule "no `$FE` over an external stop without a resume" covers it. Verify: it fails without D1 with a fixed sequence, and passes with as many cases as a minute allows, three seeds [L1]
- [ ] 1.3 Code review by another `senior-dev`, and `safety-reviewer`; findings fixed

## 2. End

- [ ] 2.1 `tools/check.sh` on the merged tree, push, CI green [L1, L2]
