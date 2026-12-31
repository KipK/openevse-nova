# Tasks

Branch `m6-tls`, before `m6-tls-client`.

## 0. Before the code

- [ ] 0.1 Design review by a fresh `architect`. Check: no open high finding

## 1. Firmware

- [ ] 1.1 `wifi.rs`: on and off published with a wake, after the radio change. Check: every place that starts or stops the access point goes through it
- [ ] 1.2 `http.rs`: `serve` ends between two clients when the access point is off; the station's tasks unchanged. The three tasks take and free their block (D1 to D3). Check: `release esp32`, `test esp32` and `test esp32s3` link
- [ ] 1.3 `ap_dhcp.rs`: DHCP and DNS in one block, dropped at once. Check: no static buffer left in the symbols
- [ ] 1.4 `heap.rs`: `MAIN_BYTES` for both chips and image kinds. Check: main stack margin as before; static RAM and image size noted here
- [ ] 1.5 Code review by a read-only `senior-dev`. Check: no open finding

## 2. Emulator

- [ ] 2.1 [L2] Test hooks if needed: start and stop of the access point, heap taken on purpose. Check: 404 on a release image
- [ ] 2.2 [L2] Each scenario of the two requirements, on two cores; the existing access point, join and upload tests unchanged. Check: heap figures noted here

## 3. Hardware, owner

- [ ] 3.1 [L3] Dev board with a phone: first setup, network cut then back, button window beside the station. Check: free heap before and after noted here

## 4. End

- [ ] 4.1 Archive with `README.md` in the same commit
