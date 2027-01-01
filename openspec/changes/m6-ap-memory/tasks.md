# Tasks

Branch `m6-tls`, before `m6-tls-client`.

## 0. Before the code

- [x] 0.1 Design review by a fresh `architect`. Done 2026-12-31: no high finding; the floor, the wake, the confirmation of an image and the tests corrected in the text

## 1. Firmware

- [x] 1.1 No room kept for the access point (D3): the limit of client allocations stays `HEAP_FLOOR_BYTES`. Check: `try_buffer`, `try_box_with` and the reserves of the storage cache as on `main`. Done 2026-12-31
- [x] 1.2 `http.rs`: `serve` ends between two clients when the access point is off; the station's tasks unchanged. The three tasks take and free their block (D1 to D3). Check: `release esp32`, `test esp32` and `test esp32s3` link. Done 2026-12-31: blocks of 3,864 B; the four images link
- [x] 1.3 `ap_dhcp.rs`: DHCP and DNS in one block, dropped at once. Check: no static buffer left in the symbols. Done 2026-12-31: one block of 5,304 B; 424 B of task pools left in static RAM
- [x] 1.4 `heap.rs`: `MAIN_BYTES` for both chips and image kinds. Check: main stack margin as before; static RAM and image size noted here. Done 2026-12-31: `MAIN_BYTES` + 14,560 B; `release esp32` 1,408,176 to 1,409,520 B, main stack 32 B over its floor as before
- [x] 1.5 `validity.rs`: D3b. Check: both cases. Done 2026-12-31
- [x] 1.6 Code review by a read-only `senior-dev`. Check: no open finding. Done 2026-12-31: seven low findings, all corrected (DHCP and DNS now start before HTTP)

## 2. Emulator

- [x] 2.1 [L2] Test hooks: bytes held by the services; heap taken on purpose and given back after a time (an HTTP request is refused at that level). Check: 404 on a release image. Done 2026-12-31
- [x] 2.2 [L2] Each scenario of the requirements, on two cores (the name server through the access point cannot be reached there: L1 and 3.1); the existing access point, join and upload tests unchanged. Check: heap figures noted here. Done 2026-12-31: 200 passed, updates included, 5 skipped (manual comparison with an older `main`); `test_ota_hold.py` now takes heap on purpose to reach the low-memory case. Free heap at rest, access point off: 78,552 to 95,228 B; on: 73,224 to 71,516 B. With MQTT and at rest: 88,252 B

## 3. Hardware, owner

- [ ] 3.1 [L3] Dev board with a phone: first setup, network cut then back, button window beside the station. Check: the pages opened through the station come back by themselves when the access point starts and stops; free heap before and after noted here. Owner, 2027-01-01, `release esp32` of `56eabd1e`: button window beside the station, pages back by themselves, factory reset and first setup all work. Left: the network cut, with the router

## 4. End

- [ ] 4.1 Archive with `README.md` in the same commit
