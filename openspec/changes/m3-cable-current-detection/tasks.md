Base: after `m3-controller-health` (fault names) and `m3-restart-without-button` (version `D9.0.0.legacy` read as generation 9).

## 0. Gate

- [ ] 0.1 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Link and core

- [ ] 1.1 `rapi`: `SetCableDetection` and its encoding with a grant. Check: golden frames `$FF P 0` and `$FF P 1`, expired grant refused; the normal interface no longer encodes `$FF P` [L1]
- [ ] 1.2 `rapi`: `Link::submit_installer`, checks at send time, single send, resync (D2, D3). Tests first, from the scenarios. Check: `cargo test -p rapi`; a version that retries and one that checks only at submission each fail a test [L1]
- [ ] 1.3 `link_invariants`: installer commands join the random operations. Check: random tests pass at default size [L1]
- [ ] 1.4 `evse-core`: pass-through and outcome. Check: `cargo test -p evse-core` [L1]
- [ ] 1.5 Review of group 1 by a read-only `senior-dev`. Check: no open finding

## 2. API and firmware

- [ ] 2.1 `api`: resource, strict body, error codes, `api/openapi.yaml`. Check: contract tests, one per refusal [L1]
- [ ] 2.2 Firmware: request and answer between the two cores, on the model of the console path; an answer never outlives its request. Check: release build, clippy, image size recorded [L1]
- [ ] 2.3 `nova-rapi-relay`: `$FF P` on a v9 model, cable ratings, faults 0x0F and 0x10. Check: relay tests [L1]
- [ ] 2.4 Scenarios: on and off, 20 A cable, no rating, lost reply, vehicle connected, controller without the command. Check: pass in the emulated chain [L2]

## 3. Web UI and documentation

- [ ] 3.1 The option with its texts in both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported [L1]
- [ ] 3.2 Guides in English and French: when to turn it on, what "cable" means as a limit. Check: read by the owner

## 4. End

- [ ] 4.1 Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 5. Hardware

- [ ] 5.1 Test charger, no vehicle: on, then off; `$GE` on the console shows flag 0x0040 each time, and the value survives a controller restart [L3]
- [ ] 5.2 With the owner, a vehicle and a removable cable of known rating: the cap `cable` shows the rating and the charge stays under it. Check: before closing, note the current shown in the first 5 s after plug-in [L3]
