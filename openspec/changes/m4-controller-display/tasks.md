Base: after `m3-controller-health` for the thermal reduction.

## 0. Gate

- [ ] 0.1 Probe on the test charger console, no vehicle: `$F0 0`, `$FP` with runs of spaces, `$FB` colours, `$F0 1`; what stays after a controller restart. Check: D3 settled, results in the design [L3]
- [ ] 0.2 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Link

- [ ] 1.1 `rapi`: display commands, blanks, buffer and difference (D2, D3). Check: golden frames, `cargo test -p rapi` [L1]
- [ ] 1.2 `rapi`: priority, limits, refusals. Random test with a display that changes all the time. Check: every existing deadline and invariant holds; display commands sent before a due poll fail a test [L1]

## 2. Content

- [ ] 2.1 Text module: first line. Tests first, all states and causes in both languages. Check: host tests pass [L1]
- [ ] 2.2 Text module: second line, clock formats, backlight. Check: host tests pass [L1]
- [ ] 2.3 `config` entries, `api`, `api/openapi.yaml`, firmware glue. Check: record and contract tests, release build, clippy, size recorded [L1]
- [ ] 2.4 `nova-rapi-relay`: a two-line display that can be read by a test. Check: relay tests [L1]
- [ ] 2.5 Web UI and guides, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported; guides read by the owner [L1]
- [ ] 2.6 Scenarios: charge, pause causes, fault, controller restart, option off. Check: pass in the emulated chain [L2]

## 3. End

- [ ] 3.1 Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 4. Hardware

- [ ] 4.1 Test charger, with the owner: texts read in both languages, backlight, controller restart, then 24 h with the link counters read before and after [L3]
