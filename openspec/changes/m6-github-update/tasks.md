# Tasks

After `m6-tls-client`. Same branch.

## 0. Before the code

- [x] 0.1 Owner: GitHub Pages enabled (source: GitHub Actions), the two points of the proposal decided. Done 2026-12-31
- [x] 0.2 Limits of Pages, and a whole image read by ranges on one connection. Done 2026-12-31 from a PC, on a public file of another project (B4, B11, B12). Left to 4.1 and 6.1: the time with 2,048 B of TCP reception; to 1.1: a first publication, and `latest.json` seen by the page at most 600 s late (B4)
- [ ] 0.3 [L1] Page prototype in both languages, with the texts of `m6-mqtt-tls`. Before group 2. Check: `tools/ui-size.sh origin/main`, the limit of the proposal is enough for both changes
- [x] 0.4 Design review by a fresh `architect`. Done 2026-12-31: five high findings (B7, B9, B13 to B15), folded into D1b, D3, D3b, D4b and D6
- [ ] 0.4b `safety-reviewer` on the shared update path (D3, D4b, failure modes). Check: no open high finding

## 1. Publication

- [ ] 1.1 The two workflows of D1b. Check, in a test repository with a site: first release; tag outside `main`; build of another version; tag pushed again; `v1.1.1` after `v1.2.0`; version withdrawn; site run again alone. The release page and the site hold the same SHA-256. In this repository, by hand on `main`: the environment accepts the deployment
- [ ] 1.2 `firmware/esp32/README.md`: how to publish, how to withdraw a version, no custom domain. Check: the owner can follow it
- [ ] 1.3 **Waiting for the owner**, settings of the repository: "immutable releases" on, so that a published file cannot be replaced; and, only if 1.1 shows that the site's workflow does not start after a tag, a tag rule `v*` on the `github-pages` environment. Check: read back through GitHub's API

## 2. API

- [ ] 2.1 [L1] Version and address: accepted form, chip, fixed host; the version of an image is what follows its `+`. Check: random texts never give another host or path
- [ ] 2.2 [L1] Headers of an answer, from one slice (D4): status, range, length, case of the names, 4,096 B at most. Check: scenarios of the ranges, the answers of B12, random bytes, no panic
- [ ] 2.3 [L1] Admission shared with the upload, `Upload::fits`, order of D3, `clock_not_set`, `download_failed`, reason `version`, `openapi.yaml`. Check: scenarios of `local-api`, the tests of the upload unchanged but for the size
- [ ] 2.4 [L1] What is tried again (D4b), with a given clock and a given address of the station. Check: first failure, certificate, 3 openings, 10 openings, 40 s without an address, 300 s, cut in the middle of a sector

## 3. Firmware

- [ ] 3.1 Split `upload.rs` as in D3, without a change of behaviour. Check: the L2 update tests pass unchanged; size of the image, of the request's future (2,384 B before) and stack recorded
- [ ] 3.2 The release image with TLS (D8): `tls.rs` out of `test-hooks`, `build.sh`, `check-guard.sh`, `firmware.yml`, `nightly.yml`, `heap.rs`. Check: size against 1,572,864 B, main stack over its floor, `check-guard.sh` refuses an oversized image
- [ ] 3.3 The download on `tls.rs`, and the test site of D9. Check: both images link; a refusal at each allocation gives everything back; socket, then `Memory`, before the switch and MQTT's token. **Stop**: the stack added up again is at most 24,576 B (D5b), or group 4 does not start
- [ ] 3.4 Code review and safety review of the group. Check: no open finding

## 4. Emulator

- [ ] 4.1 [L2] Local site through D9, with the image tool of D9: success with one and two streams, client gone, short cut, Wi-Fi lost for 40 s, site that closes after each range, low heap at the start and at a reconnection, wrong version, wrong chip, damaged byte, 404, 200, 416, redirection, changed size, headers alone in a record and with the range, name not found (without D9), factory reset and restart during a download. Check: scenarios of `published-updates`; the hold released and MQTT back after each failure
- [ ] 4.2 [L2] Off, RAPI gap, lowest heap and stack during a download, with one stream more than the page. Check: bounds of `firmware-update` and `tls-client`; D5 filled in

## 5. Page and guides

- [ ] 5.1 [L1] Check and installation in English and French with the dialog and the password field of the file, D3b, each failure. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`
- [ ] 5.2 Both guides: update from the charger, the charger needs Internet, sending a file as before or if the connection is too slow. Check: help and guide tests
- [ ] 5.3 `tools/check.sh` on the merged tree. Check: every job passes

## 6. Hardware, owner

- [ ] 6.1 [L3] 4 MB dev board: a real version installed with the page open, then closed; network cut during the download. Check: time, lowest heap and result noted here
- [ ] 6.2 [L3] Test charger: a real version installed with MQTT connected and two pages open. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit, after `m6-tls-client`: both change "Images that are never shipped have their own size gate"
