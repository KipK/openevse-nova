## 0. Gate

- [ ] 0.1 One review of the design by a fresh `architect`. Check: no open high or medium finding

## 1. Implementation

- [ ] 1.1 `evse-core`: delay, `in_slot`, `next_change` (D1 to D3). Tests first, from the scenarios. Random test: over any schedule, a start is never early nor later than the bound, the end never moves, and `next_change` agrees with a minute by minute walk. Check: `cargo test -p evse-core` [L1]
- [ ] 1.2 Spread: over 1000 seeds, every minute of a 30 min window is used and none takes more than twice its share. Check: test passes [L1]
- [ ] 1.3 `charger`: Boost, sun, resume and goal during the delay. Check: one test per scenario [L1]
- [ ] 1.4 `config` entry, `api`, `api/openapi.yaml`, firmware glue. Check: record and contract tests, release build, clippy [L1]
- [ ] 1.5 Web UI and guides, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported; guides read by the owner [L1]
- [ ] 1.6 Scenario: a delayed start with a restart in the middle. Check: passes in the emulated chain [L2]

## 2. End

- [ ] 2.1 One code review. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]
