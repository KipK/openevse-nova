## 0. Gate

- [x] 0.1 Fresh design review by an `architect`, then the `safety-reviewer`. Check: no open high or medium finding

## 1. Core

- [x] 1.1 `rapi`: `$GF` poll (resync, 5 s after a fault, 300 s; D5), state of each check (D6), counts and `current_applied_for` in the snapshot, GFI self-test out of the warnings. Tests first, from the scenarios of the delta. Check: `cargo test -p rapi` [L1]
- [x] 1.2 `evse-core`: thermal rule (D2) as a pure function, and the lasting `safety_check_disabled`. Tests: 24/12/6 A steps, hysteresis from 65.0 to 62.0 °C, infrared sensor, low target, cable cap, target change while hot, check off, stale temperature, same frames hot or cold (D7). Check: `cargo test -p evse-core` [L1]
- [x] 1.3 `api`: `info`, state (null when outdated), the two warnings with `temperature_limited` early in the list, `api/openapi.yaml`, `STATE_BUF` and the sizes derived from it (D3). Check: contract and widest-state tests pass [L1]
- [x] 1.4 Firmware glue and its heap figures. Check: release build and clippy pass; image size recorded [L1]
  Done 2026-12-27: `release esp32` 1,245,440 B (gate 1,422,864 B, headroom 177,424 B), +4,224 B over `main` at 4d1277a6 built the same day (1,241,216 B) with tasks 1.1 to 1.4, +5,664 B over the last recorded 1,239,776 B; main stack 35,856 B (`main` 35,936 B); `test esp32s3` 1,308,896 B. Held reserve 44,864 to 45,024 B, full 57,152 to 57,312 B (`tests/l2/test_stream_heap.py` needs follow, not run: task 2.3).

## 2. Relay and web UI

- [x] 2.1 `nova-rapi-relay`: `$GF` counts in hexadecimal (the simulator prints decimal) and a "hot" option that applies F2 and F4, rewrites `$GP` and sends `$AT`. Check: relay tests [L1]
- [x] 2.2 Web UI: health panel, reason on the Charge screen, fault names, both languages. Check: `npm run check`, `npm test`, `tools/ui-size.sh origin/main` reported [L1]
  Done 2026-12-27: UI +1,303 B gzip over `origin/main` (116,681 B, 2,103 B left of 118,784); check, 1,014 unit tests and 140 Chromium e2e pass.
- [x] 2.3 Scenario: a hot controller lowers the current, the state and the warning follow, then end. Check: passes in the emulated chain, with `test_stream_heap.py` [L2]. Result (2026-12-27): both pass; lowest free heap 48,288 B, with four long-lived requests

## 3. Documentation and end

- [x] 3.1 Guides in English and French: what each count means (253 or more: the counter is full), what to do when the charger is hot, what a check that is off means. Check: read by the owner. Done 2026-12-27: the owner validated both parts
- [x] 3.2 One code review. `tools/check.sh` on the final tree. Check: no open finding, every job passes [L1, L2]. Result (2026-12-27): no high or medium finding, the low ones applied; the heat first hid the shedding and solar messages, then the owner asked for both (2026-12-27): they now follow it in the same banner. Every job passes (1,139 s), `release esp32` 1,247,040 B

## 4. Hardware

- [x] 4.1 Test charger, no vehicle: counts and checks shown match `$GF` and `$GE` on the console [L3]
      Measured (2026-12-27, controller `D9.0.0.legacy`, no vehicle, build `0089752`): `$GF` 0 0 0, `$GE` flags 2321, `$GC` 6 80 6 24, `$GP` 25.9 °C. `info` gives the three counts at 0, boot lock and GFCI self-test off, the six other checks on; the state has the warning `safety_check_disabled`. The owner validated the panel on 2026-12-27. Not seen on hardware: a hot controller (L2 only)
