# Tasks

After `m6-tls-client`. Same branch.

## 0. Before the code

- [x] 0.1 Owner: GitHub Pages enabled (source: GitHub Actions), the two points of the proposal decided. Done 2026-12-31
- [x] 0.2 Limits of Pages, and a whole image read by ranges on one connection. Done 2026-12-31 from a PC, on a public file of another project (B4, B11, B12). Left to 4.1 and 6.1: the time with 2,048 B of TCP reception; to 1.1: a first publication, and `latest.json` seen by the page at most 600 s late (B4)
- [x] 0.3 [L1] Page prototype in both languages, with the texts of `m6-mqtt-tls`. Done 2026-12-31, branch `m6-ui-proto`: this change 132,463 B, both 134,038 B of 134,144 B; 120,907 B without the French texts. `npm run check` and `npm test` pass, looked at in 320 px. The 106 B left must also hold the help of the TLS switch (`m6-mqtt-tls` 5.2)
- [x] 0.4 Design review by a fresh `architect`. Done 2026-12-31: five high findings (B7, B9, B13 to B15), folded into D1b, D3, D3b, D4b and D6
- [x] 0.4b `safety-reviewer` on the shared update path (D3, D4b, failure modes). Done 2026-12-31: no high finding; six medium and seven low, folded into D3, D3b, D4b, the failure modes, `network` and `firmware-update`, and into `m6-tls-client` and `m6-ap-memory`

## 1. Publication

- [ ] 1.1 The two workflows of D1b. Check, in a test repository with a site: first release; tag outside `main`; `v1.02.0`; build of another version; tag pushed again; `v1.1.1` after `v1.2.0`; version withdrawn; site run again alone. The release page and the site hold the same SHA-256. In this repository, by hand on `main`: the environment accepts the deployment
- [x] 1.2 `firmware/esp32/README.md`: how to publish, how to withdraw a version, no custom domain. Check: the owner can follow it
- [ ] 1.3 **Waiting for the owner**, settings of the repository: "immutable releases" on, so that a published file cannot be replaced; and, only if 1.1 shows that the site's workflow does not start after a tag, a tag rule `v*` on the `github-pages` environment. Check: read back through GitHub's API

## 2. API

Done 2026-12-31: `api` and `config` 2,045 tests pass, reviewed (no high nor medium finding), four mutations that survived now fail.

- [x] 2.1 [L1] Version and address: accepted form, chip, fixed host; the version of an image is what follows its `+`. Check: random texts never give another host or path
- [x] 2.2 [L1] Headers of an answer, from one slice (D4): status, range, length, case of the names, 4,096 B at most. Check: scenarios of the ranges, the answers of B12, random bytes, no panic
- [x] 2.3 [L1] Admission shared with the upload, `Upload::fits`, order of D3, `clock_not_set`, `download_failed`, reason `version`, `openapi.yaml`. Check: scenarios of `local-api`, the tests of the upload unchanged but for the size
- [x] 2.4 [L1] What is tried again (D4b), with a given clock and a given address of the station. Check: first failure, certificate, 3 openings, 10 openings, 40 s without an address, cut in the middle of a sector; 300 s with slow flash calls, a reopening at 299 s, each wait cut at what is left; no opening while an Off is due; end on a restart or a factory reset, at each wait
- [x] 2.5 [L1] Nova's own restart after a first setup waits while an update runs, by file too (`WifiPolicy::take_restart_due`, looked at again every second). It asks about the update alone, not `is_held()`: a factory reset that stalls must not keep it away. Check: scenarios of `network`; a reset that holds its latch delays nothing

## 3. Firmware

- [x] 3.1 Split `upload.rs` as in D3, without a change of behaviour. Check: the L2 update tests pass unchanged; size of the image, of the request's future (2,384 B before) and stack recorded. Done 2026-12-31: image +416 B, request's future 2,160 B
- [x] 3.2 The release image with TLS (D8): `tls.rs` out of `test-hooks`, `build.sh`, `check-guard.sh`, `firmware.yml`, `nightly.yml`, `heap.rs`. Check: size against 1,572,864 B, main stack over its floor, `check-guard.sh` refuses an oversized image. Done 2026-12-31: `release esp32` 1,547,360 B with the download, 25,504 B left; the two workflows hold no limit
- [x] 3.3 The download on `tls.rs`, and the test site of D9. Check: both images link; a refusal at each allocation gives everything back; socket, then `Memory`, before the switch and MQTT's token. **Stop**: the stack added up again is at most 24,576 B (D5b), or group 4 does not start. Done 2026-12-31 on esp32s3: `test_download.py`; stack 23,408 B (release) and 23,536 B (test) added up, 22,608 B read. The drop order is held by the compiler (`fetch` owns the memory and the socket, and borrows `Ready`)
- [x] 3.4 Code review and safety review of the group. Check: no open finding. Done 2027-01-01: no high finding, corrections in the same commits

## 4. Emulator

- [x] 4.1 [L2] Local site through D9, with the image tool of D9: success with one and two streams, client gone, short cut, Wi-Fi lost for 40 s, and for more than 60 s with and without a phone on the access point, site that closes after each range, low heap at the start and at a reconnection, wrong version, wrong chip, damaged byte, 404, 200, 416, redirection, changed size, headers alone in a record and with the range, empty record after the first range, name not found (without D9), factory reset and restart during a download, restart and Off during a reconnection, power cut at the three moments. With a simulated vehicle: plug-in, resume, start of a slot and badge during a download; user pause kept after a failure; load shedding on, with `stop` then `min`, and a download that fails. Check: scenarios of `published-updates`; the hold released and MQTT back after each failure. Done 2027-01-01 on esp32s3 images, `test_download*.py`. Not shown there: the address in the request (2.1, host tests), a unit left alone for 24 h; B18 is shown with an update by file; "without Internet" runs by hand only, not in CI
- [x] 4.2 [L2] Off, RAPI gap, lowest heap and stack during a download, with one stream more than the page, on two cores and with the single-core image. The Off also at the start of a reopening with `/debug/cache-lines` at 0. Age of the hold at the switch and at the restart. Check: bounds of `firmware-update` (5000 ms for the Off) and `tls-client`; D4b and D5 filled in. Done 2027-01-01, figures in D4b and D5. Left to 6.1: the Off during the computation, slower on the board

## 5. Page and guides

- [x] 5.1 [L1] From the prototype on the branch `m6-ui-proto` (`40be4eb4`): check and installation in English and French with the dialog and the password field of the file, D3b, each failure. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`. Done 2027-01-01: 132,553 B, 1,591 B left for `m6-mqtt-tls`; code review, each correction with a test that fails without it
- [x] 5.2 Both guides: update from the charger, the charger needs Internet, sending a file as before or if the connection is too slow. Check: help and guide tests. Done 2027-01-01
- [x] 5.3 `tools/check.sh` on the merged tree. Check: every job passes. Done 2027-01-01 on `56eabd1e`; `release esp32` 1,548,848 B

## 6. Hardware, owner

- [ ] 6.1 [L3] 4 MB dev board: a real version installed with the page open, then closed; network cut during the download. Also: a download asked for while the access point is still up after a setup (D5). Check: time, lowest heap, main stack (24,576 B at most, D5b) and result noted here. Agent readings of 2027-01-01, simulated controller, local site: 97 s from the confirmation to the new version, page closed and opened again, two tabs, one cut resumed, Off at most 896 ms from its arrival during a reopening, heap 63,532 B, stack 23,328 B, RAPI gap 1,096 ms; the real site answered 404 in 1.6 s, told as `not_published`. Left: a real version, the network cut, the access point, and the reason of a failure that stays on the page (corrected since)
- [ ] 6.2 [L3] Test charger: a real version installed with MQTT connected and two pages open. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit, after `m6-tls-client`: both change "Images that are never shipped have their own size gate"
