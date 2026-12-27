Base: after `m3-cable-current-detection` and `m3-controller-health`.

## 0. Gate

- [ ] 0.1 On the test charger console, read `$GE` and `$GC`: they tell which cause of F11 is the right one. Check: result noted in the design [L3]
- [ ] 0.2 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Link and core

- [ ] 1.1 `rapi`: commands and frames (D4), `$GA`. Check: golden frames; a test shows that no forbidden body can be produced [L1]
- [ ] 1.2 Controller maximum and hardware maximum (D1, D2), with a vehicle plugged in at every step of the resync. Check: `cargo test -p rapi -p evse-core` [L1]
- [ ] 1.3 Service level (D3): no false reboot, a real `$AB` still seen. Check: tests of both [L1]
- [ ] 1.4 Checks, display type, calibration, counters. Check: one test per scenario [L1]
- [ ] 1.5 `link_invariants` with every installer command. Check: random tests pass at default size [L1]
- [ ] 1.6 Review of group 1 by a read-only `senior-dev`. Check: no open finding

## 2. API, relay, web UI

- [ ] 2.1 `api`: members of the resource, bounds, confirmations, `api/openapi.yaml`. Check: contract tests [L1]
- [ ] 2.2 `nova-rapi-relay`: a controller model with these commands and their effects (F1, F4, F6, F10). Check: relay tests [L1]
- [ ] 2.3 Web UI: maximums and service level. Check: `npm run check`, `npm test` [L1]
- [ ] 2.4 Web UI: checks, calibration, display, counters. Check: same, `tools/ui-size.sh origin/main` reported [L1]
- [ ] 2.5 Scenarios: 24 to 32 A, level 1 to 2, hardware maximum twice, GFCI self-test, counters. Check: pass in the emulated chain [L2]

## 3. Documentation and end

- [ ] 3.1 Guides in English and French, installer part. Check: read by the owner
- [ ] 3.2 Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 4. Hardware

- [ ] 4.1 Test charger, no vehicle, with the owner: each setting changed, read on the console and put back. The hardware maximum is not written unless the owner asks for it. This charger has its GFCI self-test and its boot lock off (`$GE`, 2026-12-27): both are turned on and stay on [L3]
- [ ] 4.2 During a charge, the current shown against a clamp meter, then a calibration once unplugged [L3]
