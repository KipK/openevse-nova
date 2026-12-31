# Tasks

After `m6-tls-client`. Same branch.

## 0. Before the code

- [x] 0.1 Owner: GitHub Pages enabled (source: GitHub Actions), the two points of the proposal decided. Done 2026-12-31
- [ ] 0.2 Read again the limits of Pages (B4). Publish a test site with one image from a throwaway branch and read it with the host probe. All its ranges on one connection, with 2,048 B of TCP reception and a round trip lengthened to 200 ms. Check: chain, ranges, headers, time (B11), requests accepted on one connection, and the behaviour of the cache right after a new version
- [ ] 0.3 [L1] Page prototype in both languages. Check: `tools/ui-size.sh origin/main`, the limit of the proposal is enough for this change and the next one
- [ ] 0.4 Design review by a fresh `architect`, then `safety-reviewer` on the shared update path. Check: no open high finding

## 1. Publication

- [ ] 1.1 Workflow on `vX.Y.Z` tags: build, check of `help:`, GitHub release, site with the last three versions. Check: a run from a fork or a test repository, and each failure of "Each version is published on one site"
- [ ] 1.2 `firmware/esp32/README.md`: how to publish. Check: the owner can follow it

## 2. API

- [ ] 2.1 [L1] Version and address: accepted form, chip, fixed host. Check: random texts never give another host or path
- [ ] 2.2 [L1] Reader of the answers: status, range, length, header limits, pieces of any size. Check: scenarios of the ranges, random bytes, no panic
- [ ] 2.3 [L1] Admission shared with the upload, `clock_not_set`, `download_failed`, version check of the descriptor, `openapi.yaml`. Check: scenarios of `local-api`, the tests of the upload unchanged
- [ ] 2.4 [L1] Resume and bounds as a state machine with a given clock. Check: 3 cuts, 10 s, 300 s, cut in the middle of a sector

## 3. Firmware

- [ ] 3.1 Split `upload.rs` into the shared path and the source of the bytes, without a change of behaviour. Check: the L2 update tests pass unchanged; size and stack recorded
- [ ] 3.2 The download source on `tls.rs`: memory in the order of D3, kept across reconnections, everything released on each exit. Test site of D9. Check: both images link; a refusal at each allocation gives everything back
- [ ] 3.2b The release image with TLS (D8): `build.sh`, `check-guard.sh`, `firmware.yml`, `nightly.yml`, `heap.rs`. Check: size against 1,572,864 B, main stack over its floor, `check-guard.sh` refuses an oversized image
- [ ] 3.3 Code review and safety review of the group. Check: no open finding

## 4. Emulator

- [ ] 4.1 [L2] Local site through D9: success with one and two streams, client gone, short cut, lost network, three reconnections, low heap at the start and at a reconnection, wrong version, wrong chip, damaged byte, 404, 200, redirection, changed size. Check: scenarios of `published-updates`; the hold released and MQTT back after each failure
- [ ] 4.2 [L2] Off, RAPI gap, lowest heap and stack during a download. Check: bounds of `firmware-update` and `tls-client`

## 5. Page and guides

- [ ] 5.1 [L1] Check and installation in English and French, request lost, each failure. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`
- [ ] 5.2 Both guides: update from the charger, the charger needs Internet, sending a file as before. Check: help and guide tests
- [ ] 5.3 `tools/check.sh` on the merged tree. Check: every job passes

## 6. Hardware, owner

- [ ] 6.1 [L3] 4 MB dev board: a real version installed with the page open, then closed; network cut during the download. Check: time, lowest heap and result noted here
- [ ] 6.2 [L3] Test charger: a real version installed with MQTT connected and two pages open. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit
