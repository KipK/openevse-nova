# Tasks

Branch `m6-tls`, before `m6-tls-client`.

## 0. Before the code

- [x] 0.1 Design review by a fresh `architect`. Done 2026-12-31: no high finding; the floor, the wake, the confirmation of an image and the tests corrected in the text

## 1. Firmware

- [ ] 1.1 `http.rs`, `events.rs`: the limit of client allocations, with or without the room of the access point, as one pure function; a list of every `try_buffer` and `try_box_with` call with its limit. Check: [L1] test of the function
- [ ] 1.2 `http.rs`: `serve` ends between two clients when the access point is off; the station's tasks unchanged. The three tasks take and free their block (D1 to D3). Check: `release esp32`, `test esp32` and `test esp32s3` link
- [ ] 1.3 `ap_dhcp.rs`: DHCP and DNS in one block, dropped at once. Check: no static buffer left in the symbols
- [ ] 1.4 `heap.rs`: `MAIN_BYTES` for both chips and image kinds. Check: main stack margin as before; static RAM and image size noted here
- [ ] 1.5 `validity.rs`: D3b. Check: both cases
- [ ] 1.6 Code review by a read-only `senior-dev`. Check: no open finding

## 2. Emulator

- [ ] 2.1 [L2] Test hooks: bytes held by the services; heap taken on purpose and given back after a time (an HTTP request is refused at that level). Check: 404 on a release image
- [ ] 2.2 [L2] Each scenario of the requirements, on two cores (the name server through the access point cannot be reached there: L1 and 3.1); the existing access point, join and upload tests unchanged. Check: heap figures noted here

## 3. Hardware, owner

- [ ] 3.1 [L3] Dev board with a phone: first setup, network cut then back, button window beside the station. Check: free heap before and after noted here

## 4. End

- [ ] 4.1 Archive with `README.md` in the same commit
