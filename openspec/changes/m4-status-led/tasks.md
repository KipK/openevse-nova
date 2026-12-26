## 0. Gate

- [ ] 0.1 Probe on a dev board: 14 LEDs driven by the RMT during Wi-Fi traffic and flash writes. Check: colours stable for 10 min, number of LEDs, size and stack noted in the design [L3]
- [ ] 0.2 One review of the design by a fresh `architect`. Check: no open high or medium finding

## 1. Implementation

- [ ] 1.1 Logic (D2): colours, effects, rest. Tests first, from the scenarios. Check: host tests pass [L1]
- [ ] 1.2 `config` entries, `api`, `api/openapi.yaml`. Check: record and contract tests [L1]
- [ ] 1.3 Firmware: driver, task, start test. Check: release build, clippy, size recorded; emulator image unchanged on GPIO17 [L1]
- [ ] 1.4 Web UI and guides, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported; guides read by the owner [L1]

## 2. End

- [ ] 2.1 One code review. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]

## 3. Hardware

- [ ] 3.1 Dev board then test charger, with the owner: each state, access point, rest, a brightness that suits the night [L3]
