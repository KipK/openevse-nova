## 0. Gate

- [ ] 0.1 One review of the design by the `safety-reviewer`. Check: no open high or medium finding

## 1. Implementation

- [ ] 1.1 `evse-core`: the condition and its event. Tests first, from the scenarios, in every state. Check: `cargo test -p evse-core` [L1]
- [ ] 1.2 `config`: the entry. Check: record tests, older image included [L1]
- [ ] 1.3 `api`: state, `PUT /button`, `api/openapi.yaml`; firmware glue. Check: contract tests, release build, clippy [L1]
- [ ] 1.4 Web UI and guides, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported; guides read by the owner [L1]
- [ ] 1.5 Scenario: locked, presses while charging and paused, then a restart. Check: passes in the emulated chain [L2]

## 2. End

- [ ] 2.1 One code review. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 3. Hardware

- [ ] 3.1 On a controller with firmware 8.2 and a front button, never the production charger: a press does nothing while locked. Check: if none is available, moved to `v1-real-charger-validation` [L3]
