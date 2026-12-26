Base: after `resend-within-permitted-current`.

## 0. Gate

- [ ] 0.1 Probe on the test charger, no vehicle, with the owner: `$FS`, `$FD`, `$SC 6 V`, `$GS`, `$FE` on the console, with the state read after each. Check: F2 to F5 confirmed or corrected in the design [L3]
- [ ] 0.2 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Link and core

- [ ] 1.1 `rapi`: `$FD` and its conditions; a controller model with a relay, a pilot and a frozen presence. Tests first. Check: `cargo test -p rapi`; `$FD` sent on a closed relay fails a test [L1]
- [ ] 1.2 `rapi`: random invariants with the option on and off. Check: pass at default size [L1]
- [ ] 1.3 `evse-core`: ownership of 0xFF and wakes (D3, D4). Check: one test per scenario [L1]
- [ ] 1.4 `evse-core`: presence, sessions, limits and goal while disabled (D5). Check: one test per scenario [L1]
- [ ] 1.5 `evse-core`: planned restart and firmware update leave the controller asleep. Check: tests of both [L1]
- [ ] 1.6 Differential test: with the option off, the frames are the same as before the change. Check: passes at 10,000 cases [L1]
- [ ] 1.7 Review of group 1 by a read-only `senior-dev`. Check: no open finding

## 2. Around it

- [ ] 2.1 `config` entry, `api`, `api/openapi.yaml`, firmware glue. Check: record and contract tests, release build, clippy [L1]
- [ ] 2.2 `nova-rapi-relay`: `$FD` and state 0xFF. Check: relay tests [L1]
- [ ] 2.3 Web UI and guides, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported; guides read by the owner [L1]
- [ ] 2.4 Scenarios: pause and resume, crash of Nova while disabled then resume, controller reboot, unplugged while disabled. Check: pass in the emulated chain [L2]

## 3. End

- [ ] 3.1 Code review and `safety-reviewer` on the diff. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 4. Hardware

- [ ] 4.1 Test charger with a vehicle, with the owner: pause and resume by the user and by a slot, relay heard once per pause [L3]
