# Tasks

After `m6-tls-client`. Same branch.

## 0. Before the code

- [x] 0.1 Owner: GitHub Pages enabled (source: GitHub Actions), the two points of the proposal decided. Done 2026-12-31
- [x] 0.2 Limits of Pages, and a whole image read by ranges on one connection. Done 2026-12-31 from a PC, on a public file of another project (B4, B11, B12). Left to 4.1 and 6.1: the time with 2,048 B of TCP reception; to 1.1: a first publication, and `latest.json` seen by the page at most 600 s late (B4)
- [x] 0.3 [L1] Page prototype in both languages, with the texts of `m6-mqtt-tls`. Done 2026-12-31, branch `m6-ui-proto`: this change 132,463 B, both 134,038 B of 134,144 B; 120,907 B without the French texts. `npm run check` and `npm test` pass, looked at in 320 px. The 106 B left must also hold the help of the TLS switch (`m6-mqtt-tls` 5.2)
- [x] 0.4 Design review by a fresh `architect`. Done 2026-12-31: five high findings (B7, B9, B13 to B15), folded into D1b, D3, D3b, D4b and D6
- [x] 0.4b `safety-reviewer` on the shared update path (D3, D4b, failure modes). Done 2026-12-31: no high finding; six medium and seven low, folded into D3, D3b, D4b, the failure modes, `network` and `firmware-update`, and into `m6-tls-client` and `m6-ap-memory`
- [x] 0.5 Owner, 2027-01-01: three channels; development each night or by hand, every test passed for the three; an older version may be installed, with a message; page limit 134,656 B; the first publications of 1.1 agreed
- [x] 0.6 Design review of D1, D1b to D1d, D2 and D2b by a fresh `architect`. Done 2027-01-01: two high findings (a tag refused after it is pushed; a commit time in the future), folded with the others into D1b and D1d
- [x] 0.6b `safety-reviewer` on D1c, D1d and the failure rows "Older version installed". Done 2027-01-01: one high finding, in the text (B33), corrected; two in the code of today, now 2.7 and 2.8

## 1. Publication

- [x] 1.4 [L1] `tools/release.sh` and its test, on a scratch git repository: the three forms of a name; the two highest of each kind; `v1.3.0-beta.10` above `-beta.2` and below `v1.3.0`; `latest.json` without an empty channel; a file that carries another version refused; nothing to publish; each refusal of the table of D1b. Check: one test each, scenarios of `published-updates`, the same list of names as the tests of 2.6. Done 2027-01-01, each refusal with a test that fails without it
- [ ] 1.5 [L1] The stamp: `revision.rs` finds a beta tag after the present search, `build.sh` prints `help:` for it. Check: `version_revision.rs`, beta alone, beta and stable on one commit, `v0.1.0-rc1`, a changed tree
- [x] 1.6 The workflows. Check: `actionlint`; the filter of the runs on recorded answers of the API: pull request, fork whose branch is called `main`, other branch, failed run, third attempt, artifact gone. Done 2027-01-01, `actionlint` clean; never run on GitHub before 1.1
  - `nightly.yml`: the three jobs of D1d. `ci.yml`: can be called, group `ci-` and the name of its caller, which still cancels an older push
  - `release.yml`: started by hand on `main` only, version and commit, refusals of D1b before the toolchain, whole history for the checks, no cache, one group `release`, the tag created by the last step. Inputs never written into a script: through `env`. Started by a tag no more
  - `site.yml`: after `release` or `nightly`, sources of D1d, right to read the runs; its condition and its group look at the event, the branch and the conclusion alike; its header says what it does now
- [ ] 1.7 The night run is green: each failure since 27 December 2026 explained and corrected, in the test or in Nova (B27). Before the first beta (owner, 2027-01-01). Check: three runs in a row at their first attempt
- [x] 1.8 `firmware/esp32/README.md`: the three channels; how to publish (development version tried on a charger, then `release.yml` with its commit); never push a `v*` tag (the page says today that one can be deleted, which B20 refuses); withdrawal of a version, of a development version, of a beta that is both (D1b). Check: the owner can follow it. Done 2027-01-01
- [ ] 1.1 Real runs in this repository, no separate one (owner, 2027-01-01), after the merge on `main`, 0.6b, 1.7 and groups 1 to 5
  1. Development: image asked for by hand without the tests (owner, 2027-01-01: 1.7 is not waited for, design D1d). It goes out before 2.7 and 2.8 too, for the dev board: once an image with both is published, delete the run of this one and make the site again. The site is created, the environment accepts the deployment (B9, B16), stable and beta have no entry, `latest.json` is seen by a browser at most 600 s late
     Done 2027-01-01, `2177828`: image in 9 min, then the site by itself; `latest.json` is `{"development":"2177828"}`, with `Access-Control-Allow-Origin: *` and `max-age=600`
  2. Its installation from GitHub on the dev board (6.1), without a problem. Agent reading of 2027-01-01, simulated controller, through the page in French: from `52ea6df` to `2177828` in 100 s from the confirmation, page open; stable empty, no error. Owner, same day, [L3]: from `2177828` to `70edffb` through the page, "works very well"
  3. Not before the languages (`m6-language-packs`) are on `main` (owner, 2027-01-01): `v1.0.0-beta.1`, on the commit of a development version that has them and was installed as in 2. **First proof that the workflow's token may create a `v*` tag** (B20): it cannot be tried before without leaving a tag for ever, and a refusal leaves none. Way out: the owner creates the release by hand, with the files of the run. Then: page marked as a prerelease and locked, both files there, same SHA-256 on the page and on the site
  4. Site made again while a download runs: it goes on
  5. Later, `v1.0.0-beta.2`: asked for before its commit is tested, refused without a tag; then published, and `v1.0.0-beta.1` is still on the site
  6. `v1.0.0-beta.1` withdrawn: gone from the site, and still gone after the next night
- [x] 1.2 `firmware/esp32/README.md`: how to publish, how to withdraw a version, no custom domain. Done for stable versions only, corrected by 1.8
- [x] 1.3 "Immutable releases" is on (owner, read back through GitHub's API on 2027-01-01)

## 2. API

Done 2026-12-31: `api` and `config` 2,045 tests pass, reviewed (no high nor medium finding), four mutations that survived now fail.

- [x] 2.1 [L1] Version and address: accepted form, chip, fixed host; the version of an image is what follows its `+`. Check: random texts never give another host or path
- [x] 2.2 [L1] Headers of an answer, from one slice (D4): status, range, length, case of the names, 4,096 B at most. Check: scenarios of the ranges, the answers of B12, random bytes, no panic
- [x] 2.3 [L1] Admission shared with the upload, `Upload::fits`, order of D3, `clock_not_set`, `download_failed`, reason `version`, `openapi.yaml`. Check: scenarios of `local-api`, the tests of the upload unchanged but for the size
- [x] 2.4 [L1] What is tried again (D4b), with a given clock and a given address of the station. Check: first failure, certificate, 3 openings, 10 openings, 40 s without an address, cut in the middle of a sector; 300 s with slow flash calls, a reopening at 299 s, each wait cut at what is left; no opening while an Off is due; end on a restart or a factory reset, at each wait
- [x] 2.5 [L1] Nova's own restart after a first setup waits while an update runs, by file too (`WifiPolicy::take_restart_due`, looked at again every second). It asks about the update alone, not `is_held()`: a factory reset that stalls must not keep it away. Check: scenarios of `network`; a reset that holds its latch delays nothing
- [x] 2.6 [L1] The three forms in `Version::parse`, 26 bytes, longest request 142 bytes; `openapi.yaml` and its samples. Check: scenarios of `published-updates`; random texts never give another host or path, with the two new forms among them; `v99999.99999.99999-beta.99` fills 32 bytes with `0.0.0+` and is accepted. Done 2027-01-01
- [x] 2.7 [L1] An image that is not confirmed does not replace by itself a record of a newer format: the careful values apply, and the newer image finds its settings again. A change asked for by the user is stored as today. Check: user record of a newer version, restart, newer image: schedule, limit and mode as before; an Off given meanwhile is kept. Done 2027-01-01 (L1; the L2 tests of the settings, resets, restarts and updates pass on esp32s3 images)
- [x] 2.8 [L1] `nvs-map`: kinds of record that the image does not know never make the known ones unreadable, a power cut at any point of a collection included. Check: a future kind in the map, cuts at each flash word, damaged byte; the records of today unchanged. Review by a read-only `senior-dev`. Before the first publication: an image in the field cannot be corrected. Done 2027-01-01: two reviews, no open finding; the residuals are in the module doc of `nvs-map`. `release esp32` 1,562,928 B, 9,936 B left

## 3. Firmware

- [x] 3.1 Split `upload.rs` as in D3, without a change of behaviour. Check: the L2 update tests pass unchanged; size of the image, of the request's future (2,384 B before) and stack recorded. Done 2026-12-31: image +416 B, request's future 2,160 B
- [x] 3.2 The release image with TLS (D8): `tls.rs` out of `test-hooks`, `build.sh`, `check-guard.sh`, `firmware.yml`, `nightly.yml`, `heap.rs`. Check: size against 1,572,864 B, main stack over its floor, `check-guard.sh` refuses an oversized image. Done 2026-12-31: `release esp32` 1,547,360 B with the download, 25,504 B left; the two workflows hold no limit
- [x] 3.3 The download on `tls.rs`, and the test site of D9. Check: both images link; a refusal at each allocation gives everything back; socket, then `Memory`, before the switch and MQTT's token. **Stop**: the stack added up again is at most 24,576 B (D5b), or group 4 does not start. Done 2026-12-31 on esp32s3: `test_download.py`; stack 23,408 B (release) and 23,536 B (test) added up, 22,608 B read. The drop order is held by the compiler (`fetch` owns the memory and the socket, and borrows `Ready`)
- [x] 3.4 Code review and safety review of the group. Check: no open finding. Done 2027-01-01: no high finding, corrections in the same commits
- [ ] 3.5 The sizes again with the longer version: image, main stack added up (D5b, 24,576 B at most), requests' futures. Check: both images link, figures noted in D5b

## 4. Emulator

- [x] 4.1 [L2] Local site through D9, with the image tool of D9: success with one and two streams, client gone, short cut, Wi-Fi lost for 40 s, and for more than 60 s with and without a phone on the access point, site that closes after each range, low heap at the start and at a reconnection, wrong version, wrong chip, damaged byte, 404, 200, 416, redirection, changed size, headers alone in a record and with the range, empty record after the first range, name not found (without D9), factory reset and restart during a download, restart and Off during a reconnection, power cut at the three moments. With a simulated vehicle: plug-in, resume, start of a slot and badge during a download; user pause kept after a failure; load shedding on, with `stop` then `min`, and a download that fails. Check: scenarios of `published-updates`; the hold released and MQTT back after each failure. Done 2027-01-01 on esp32s3 images, `test_download*.py`. Not shown there: the address in the request (2.1, host tests), a unit left alone for 24 h; B18 is shown with an update by file; "without Internet" runs by hand only, not in CI
- [x] 4.2 [L2] Off, RAPI gap, lowest heap and stack during a download, with one stream more than the page, on two cores and with the single-core image. The Off also at the start of a reopening with `/debug/cache-lines` at 0. Age of the hold at the switch and at the restart. Check: bounds of `firmware-update` (5000 ms for the Off) and `tls-client`; D4b and D5 filled in. Done 2027-01-01, figures in D4b and D5. Left to 6.1: the Off during the computation, slower on the board
- [ ] 4.3 [L2] With the image tool of D9: `v1.3.0-beta.2`, then a development name, downloaded and running; then a lower number over it, with the settings of the unit kept; `v1.3.0` in the place of `v1.3.0-beta.2` refused before the first erase. Check: scenarios of `published-updates`, `test_download*.py` unchanged for the rest

## 5. Page and guides

- [x] 5.1 [L1] From the prototype on the branch `m6-ui-proto` (`40be4eb4`): check and installation in English and French with the dialog and the password field of the file, D3b, each failure. Check: `npm run check`, `npm test`, Chromium at 320 px, `tools/ui-size.sh origin/main`. Done 2027-01-01: 132,553 B, 1,591 B left for `m6-mqtt-tls`; code review, each correction with a test that fails without it
- [x] 5.2 Both guides: update from the charger, the charger needs Internet, sending a file as before or if the connection is too slow. Check: help and guide tests. Done 2027-01-01
- [x] 5.3 `tools/check.sh` on the merged tree. Check: every job passes. Done 2027-01-01 on `56eabd1e`; `release esp32` 1,548,848 B
- [x] 5.4 [L1] The page of D2b: channels, two warnings, links, help of a beta; the limit of 134,656 B in `ui_pack.rs` and in each text that names it. Check: scenarios of `web-ui`; the order of B34 in Chromium, Firefox and WebKit; `npm run check`, `npm test`, Chromium at 320 px in both languages, `tools/ui-size.sh origin/main` against +463 B
- [x] 5.5 Both guides and the text of the "?": the three channels, which one to choose (stable, in doubt); after a stable version the page is on stable again. Before an older version: download the settings file, sure to serve again only once back on the newer version (D1c); then what may happen (B33): limits and protections to check; if Nova stays on Off or refuses the password, restart it and the newer version comes back; never the reset by the button for that. Check: help and guide tests
- [ ] 5.6 Code review of 1.4 to 5.5 in one round, then `tools/check.sh` on the merged tree. Check: no open high finding, every job passes
- [x] 5.7 [L1] After the owner's first update from the page: the Firmware page in two titled cards, online and manual update, then the settings file, then restart and reset; the PIN asked in the confirmation. Both guides and the "?". Check: `npm run check`, `npm test`, Firmware e2e in Chromium, `tools/ui-size.sh origin/main`, pictures in French at 390 and 1180 px. Done 2027-01-01: +51 B

## 6. Hardware, owner

- [ ] 6.1 [L3] 4 MB dev board, with 1.1. From an image built by hand: the development version downloaded with the page open. Then `v1.0.0-beta.1`, with the page closed and the network cut during the download. Then development again: the page says that it may be older, and the settings are still there. Also: a download asked for while the access point is still up after a setup (D5). Check: time, lowest heap, main stack (24,576 B at most, D5b) and result noted here. Agent readings of 2027-01-01, simulated controller, local site: 97 s from the confirmation to the new version, page closed and opened again, two tabs, one cut resumed, Off at most 896 ms from its arrival during a reopening, heap 63,532 B, stack 23,328 B, RAPI gap 1,096 ms; the real site answered 404 in 1.6 s, told as `not_published`. Left: a real version, the network cut, the access point, and the reason of a failure that stays on the page (corrected since)
- [ ] 6.2 [L3] Test charger: `v1.0.0-beta.1` installed with MQTT connected and two pages open. Check: result noted here

## 7. End

- [ ] 7.1 Archive with `README.md` in the same commit, after `m6-tls-client`: both change "Images that are never shipped have their own size gate"
