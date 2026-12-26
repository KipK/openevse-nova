## 0. Gate

- [ ] 0.1 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Core

- [ ] 1.0 `rapi`: "D" prefix in `Variant::parse` (D5). Tests first: `D9.0.0.legacy`, `D9.0.0`, `X9.0.0`, `D`, `DD9.0.0`, and the cable detection active with flag 0x0040. Check: `cargo test -p rapi` [L1]
- [ ] 1.1 `rapi`: `$GF` poll, counts in the snapshot, early `$GP`, GFI self-test out of the warnings. Tests first, from the scenarios of the delta. Check: `cargo test -p rapi` [L1]
- [ ] 1.2 `evse-core`: thermal rule (D2) as a pure function, and the lasting `safety_check_disabled`. Tests: 24/12/6 A steps, hysteresis from 65.0 to 62.0 °C, low target, cable cap, `$SC` in flight, stale temperature. Check: `cargo test -p evse-core` [L1]
- [ ] 1.3 `api`: `info`, state, warnings, `api/openapi.yaml`, size of the state buffer. Check: contract tests pass [L1]
- [ ] 1.4 Firmware glue. Check: release build and clippy pass; image size recorded [L1]

## 2. Relay and web UI

- [ ] 2.1 `nova-rapi-relay`: `$GF` counts and a "hot" option that applies F2 and F4. Check: relay tests [L1]
- [ ] 2.2 Web UI: health panel, reason on the Charge screen, fault names, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported [L1]
- [ ] 2.3 Scenario: a hot controller lowers the current, the state and the warning follow, then end. Check: passes in the emulated chain [L2]

## 3. Documentation and end

- [ ] 3.1 Guides in English and French: what each count means, what to do when the charger is hot. Check: read by the owner
- [ ] 3.2 One code review. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 4. Hardware

- [ ] 4.1 Test charger, no vehicle: counts and checks shown match `$GF` and `$GE` on the console [L3]
