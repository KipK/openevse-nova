# Tasks

## 1. Code

- [x] 1.1 `crates/api`: D1 to D3, contract texts. Check: a test of the scenario "Cap between two amperes" for the state and the event; tests of `api` pass [L1]
- [x] 1.2 `web-ui`: D4, guides. Check: tests of the UI, the layout tests of the Charge screen in a browser, a picture looked at, size difference noted here: +15 B, 51 B left [L1]
- [x] 1.2b Cable and link in the details (D5): `rapi`, `evse-core`, `api`, `web-ui`, and the reserve figures of the firmware. Check: a test per scenario [L1]
- [x] 1.3 `build.sh release esp32` passes its gate, size noted here: 1,399,024 B, 23,840 B below the gate
- [x] 1.4 One code review. Check: no high finding left

## 2. Hardware

- [x] 2.1 Production charger with a car, load shedding active: whole amperes on the page and in Home Assistant, current under the power; details: "OK" and "32 A or more" [L3, owner]. Result: confirmed by the owner on the production charger, 2026-12-30 (firmware 451b08e). The word "Power" was then taken off the screen at the owner's request [L1]
