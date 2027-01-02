# Tasks

Groups 1 to 7 and 9 make the first beta possible, 9 being the two-line screen. Group 10 comes after it. The branch goes to `main` in one piece after group 7: French must not leave the image before the charger can bring it back. The numbers do not give the order; this table does:

| Order | Groups | Agent | Needs |
|---|---|---|---|
| 1 | 3.1 | `esp-firmware-dev` | A tree with `m6-nvs`, whose static RAM and image size are the starting point (L14, L26) |
| 2, side by side | 1, 4 | `web-ui-dev` | 4 needs the contract of 2.3, then a simulated charger |
| | 9.1, 9.2, then 2, 5 | `rust-dev` | Nothing. 9.1 first: its size tells the room that is left |
| 3 | 9.3 | `web-ui-dev` | 4.2, for the names of the languages, and 9.2 |
| | 3.2 to 3.5 | `senior-dev` or `esp-firmware-dev` | 2 and 3.1 |
| 4 | 6 and 9.4 | `rust-dev` | Everything above |
| 5 | 7, 8 | Coordinator, owner | Everything above |
| After the first beta | 10, 11 | | |

**Critical path: 3.1, 2, 3.2 to 3.5, 6, 7.3, 8.1.** The screen is beside it. One agent that builds the firmware at a time. `m6-tls-client` 1.8 and `m6-mqtt-tls` 3.2 touch `tls.rs`, `download.rs` and the same static RAM: never at the same time as group 3. `m6-mqtt-tls` 5.1 waits for 4.1, which gives it the room in the page.

## 0. Before the code

- [x] 0.1 Reconcile this change with `main` and the merged and pending specs. Check: `openspec validate m6-language-packs --strict`, no requirement changed twice but the two of `m6-github-update`, archived before. Done 2027-01-01: facts L1 to L22; the delta of `session-history` was the one of `m6-mqtt-tls`, removed
- [x] 0.2 [L1] Translate the whole file into Japanese and German first, and measure both packs. Check: at most 28,608 B each, else the way out of the design; sizes noted in L10 Done 2026-12-31
- [x] 0.3 Design review by a fresh `architect`. Done 2027-01-01: one high finding (a 13th socket would reset the unit), two medium (memory with the access point up, reserve for an Off during a charge); last section of the design
- [x] 0.4 `safety-reviewer` on the open routes, the flash writes during a charge, MQTT away for 30 s at most with load shedding and the overrun signal (D4), and the refusal of an update meanwhile. Done 2027-01-01. Verdict: two high findings (commands and signals lost during a charge; a cut of MQTT that could be asked for without end) and six medium, all folded into D2 to D4, D7, D8, D10 and the specs. The code is reviewed in 3.5 and 10.3
- [x] 0.5 Owner: the decisions of this review. Answered 2027-01-01: (1) with MQTT, no download while a charge runs, the page says to try again after it; without MQTT at any time; (2) a charger without Internet stays in English in the first beta, the way through the browser comes after; (3) the two-line screen in its eight languages in the first beta, not after; (4) the setup is in English up to the choice of the Wi-Fi, and the language is offered as soon as the charger is connected

## 1. Translations

- [x] 1.1 [L1] `web-ui/scripts/locales.mjs` (written on 2026-12-31) in `npm run check`, with `pt-PT` for Portuguese and the size measured without `lcd.*`. Check: one failing fixture per rule; a missing text only counted, refused with `--complete`. Comparison of `en.json` with the highest version tag and `reworded.json` (D8); `ci.yml`: the `ui` job with the whole history. Check: a text changed under the same key, listed, changed again; no version yet; a shallow checkout fails. Done 2027-01-01: 15 tests; 25 texts missing in nine languages (1.7)
- [x] 1.2 `es`, `it`, `pt`: translation and second reading. Check: 1.1 passes without a missing text Done 2026-12-31
- [x] 1.3 `de`, `nl`, `cs`: same. Check: same, with the plural forms of Czech Done 2026-12-31
- [x] 1.4 `zh`, `ja`, `ko`: same. Check: same Done 2026-12-31
- [x] 1.6 Texts about limits, safety and passwords read again in the ten languages by a fresh agent, translated back into English. Check: list of the differences closed Done 2026-12-31
- [x] 1.7 The 25 texts added since `fe4d2d2b` (Firmware page), the five `update.error_*` reworded under the same key, and those of 4.2 to 4.4 and 9.3: the ten languages, same brief and second reading. Last of all the texts before the beta, after the texts of `m6-mqtt-tls` if they are in it. Check: `node web-ui/scripts/locales.mjs --complete`; `git diff fe4d2d2b -- web-ui/src/locales/en.json` read line by line for a text changed under the same key. Done 2027-01-01 for the texts of this change: 34 added, five reworded, second reading by a fresh agent, Firmware page seen at 360×640 in the nine languages. The texts of `m6-mqtt-tls` come with it

## 2. Host crates

- [x] 2.1 [L1] `nvs-map`: area of the packs, sectors 2 to 29, through `find_in_spiffs`. Check: malformed tables, smaller partition, overlap with another one, both flash sizes; 0, 1, 30 and 31 never touched
- [x] 2.2 [L1] `nvs-map`: format of a place, scan at the start, choice of the free one in turn, source of the pack, one flash call per step (one sector erased, 1,024 B written), read back, removal (D2). Check on `RamFlash`: power cut at each flash word and in each erase, damaged byte, write that fails, two packs of one language with the version of the image and without, format of a later image and unknown source read as free; ten additions and removals use each free place
- [x] 2.3 [L1] `api`: routes, codes, refusals in the order of the table "Ask" of the design, hourly bound with a given clock, counted at the admission, `charge_in_progress` with MQTT enabled at both moments (D4), `languages` in `info`, `languages_full`, `openapi.yaml` (with what `yielded` means now). The request of a range for an image or for a pack, `Range::answer` shared. An update refused `busy` while a pack is downloaded, before the PIN. Check: scenarios of `local-api`, "Downloads are bounded", "No download with MQTT during a charge", "Address of a version"; random codes and builds never give another address; the longest request stays within 142 bytes; `info` with three packs and the longest versions fits its buffer
- [x] 2.4 Code review of the group. Check: no open finding

## 3. Firmware

- [x] 3.1 **Probe**, before the rest: the three routes in a box of their own in the router, which answer `busy`, and the place for one flash call in the `config` task, empty. Check: `release esp32` and `test esp32` link with what they add taken from `MAIN_BYTES`; static RAM, size of the image and stack of an update added up again, noted in D7. **Stop**: above 512 B of static RAM or 24,576 B of stack. Done 2027-01-01: 16 B of static RAM, `MAIN_BYTES` unchanged, 128 B over the floor on both classic images; 1,559,632 B; update stack 23,424 B added up; figures in D7
- [x] 3.2 The place for one flash call, behind settings, mode, meter, history and certificate, before the update's; the lock held for one call (D7); scan of the packs by the `config` task once the control loop runs. Check: figures of 3.1 still hold; the first RAPI command after a start is not later than before; two requests at once each get their own answer. Written 2027-01-01: the checks pass in the emulator (`test_languages.py`: first command at 130 ms, packs read at 616 ms, two readers and a download at once), image and stack under their limits (D7, D12)
- [x] 3.3 The download (D3, D4): memory counted with MQTT's, name, charge, MQTT's token, connection and sector above `HEAP_RESERVE_BYTES`, ranges, 30 s from the token, end on a restart, a reset or a charge with MQTT enabled. `Site` of `download.rs` shared without `Attempts`. Check: the update tests pass unchanged; a refusal at each allocation gives everything back; socket, memory, then MQTT's token on every end. Written 2027-01-01. In the emulator: each allocation refused in turn, a cut, a restart, a factory reset, a charge that starts, the access point; heap and MQTT back each time (D13). The order socket, memory, token is shown by reading. Stack of a language 19,824 B, of an update 21,424 B (D7). `test_download*.py` pass, one test corrected: it held too little heap if a transfer was under way
- [x] 3.4 `GET` from the flash by pieces of 2,048 B given by value, `ETag`, 304. Check: two pages that load a pack at once during a download, heap noted; pack removed and another one written in its place between two pieces: the connection is cut. Written 2027-01-01: two readers during a download, lowest heap 59,504 B on esp32s3; removed between two pieces, cut after 2,048 B. The same place written again is a host test only (`nvs-map`)
- [x] 3.5 Code review by a read-only `senior-dev` and safety review of the group, the corrections of 0.4 line by line. Check: no open finding. Done 2027-01-02: code and safety reviews, no high nor medium finding, the low ones corrected; what is left to measure is in 6.2 and 8.2

## 4. Page

- [x] 4.1 [L1] French out of the image; the language loaded at the start behind the loading screen; a text with other placeholders left in English; `pt-PT` given to `Intl`. Check: scenarios of "The page starts in the right language"; a cut pack in Chromium; `tools/ui-size.sh origin/main`, L2 corrected
- [x] 4.2 [L1] One function that adds a language, with its waits (D6); Settings: the eleven names, a button to remove each one kept, failures in plain words, a charge that runs with MQTT. The MQTT state `yielded`, "Paused for a firmware update" today, says that a download may be the cause. Check: its scenarios, keyboard and 320 px; the eleven names in Chromium, Firefox and WebKit Note 2027-01-01: the eleven names checked in Chromium (the Settings test), and in Firefox 162 and WebKit 27.2 by evaluating the same expression: the builds installed are older than those of Playwright 1.66.1, so the Settings test itself did not run on these two.
- [x] 4.3 [L1] The offer above the page. Check: its scenarios; a browser without a stored choice, with `fr`, with `en`; the whole setup up to the home address, in the captive window too; a step continued on the home network; a charger without Internet; an access point still up
- [x] 4.4 [L1] The pack brought to the version of the image (D5). Check: scenarios of "Languages follow an update of Nova"; once per load; nothing while a charge runs, nor during an update
- [x] 4.5 [L1] Existing tests in French read the pack; one test of Charge at 360×640 with every warning in the eleven languages, one theme. The Details button needs a width of 44 px in Chinese, Japanese and Korean, where its word is shorter. Check: Chromium green, time of the job noted Note 2027-01-01: "Longest texts" in `charge.spec.ts` runs every situation with every warning at 360×640 in each of the eleven languages, light theme; the Details button got a minimum width of 44 px. Chromium: charge, languages and installer-resources specs, 101 tests in 59 s locally.
- [x] 4.6 Code review of the group. Check: no open finding. Done 2027-01-01: nothing high, two medium and four low findings, all corrected; missing scenarios tested

## 5. Publication

- [x] 5.1 [L1] `tools/release.sh site` makes `lang/` from every version tag and from `main` (D9); `site.yml` with the whole history; `--complete` in `release.yml` before the toolchain. Check in `tools/release-test.sh`: two tags with other texts, a tag without language files, a withdrawn release whose tag stays, a broken file, `latest.json` byte for byte as before; `actionlint` Done 2027-01-01: release-test.sh and actionlint pass (but its SC1090 on the `export-esp.sh` line of release.yml, older); `lang/main` is 193,296 B for ten packs
- [x] 5.2 After the merge, on our own site: one pack of `main` read by ranges. Check: `application/gzip`, no `Content-Encoding`, 206 (L8). Seen on 2027-01-02: 206 with the exact ranges, the two parts are the whole file; the ten packs are there, 19,176 to 21,134 B

## 6. Emulator

- [x] 6.1 [L2] Local site through `/debug/update-site`: add, replace, remove, fourth language, too large, not gzip, 404, silent site, name not found with MQTT still there, ten names not found then `too_soon`, `busy` in a loop without a cut of MQTT, client gone, restart, restart asked during a download, language during an update and the reverse. Check: scenarios of `language-packs`; history and certificate unchanged; heap back after each end Note 2027-01-02: passes in the emulator (`test_languages.py`, 18 tests), heap back after each end; history and certificate sectors unchanged. Left to host tests: replacement of the file between two ranges, the ten packs and their order of refusals. Name not found runs on a developer host only (`NOVA_L2_TLS_STALL`)
- [x] 6.2 [L2] With MQTT and load shedding: asked for in a loop during a charge, the session stays, and the overrun signal and an Off sent over MQTT act in their usual time; a charge that starts during a download ends it; overrun signal and Off sent during a cut without a charge. Without MQTT, during a charge: Off at every moment of the download, a store that collects included, RAPI gap. MQTT back within 2000 ms, two event streams, lowest heap and stack, on two cores and on one. **All at once**: four readers that take a language slowly, two event streams and a download, and then an Off: measured on `esp32s3`, and the lowest heap of the classic image added up from it. Check: scenarios of "A language never holds up the charger", "No download with MQTT during a charge" and "MQTT leaves"; the longest Off measured replaces the 2000 ms of the spec if it is shorter; D4 and D7 filled in Note 2027-01-02: measured, figures in D4 and D7 (`test_languages.py`, `test_languages_off.py`). For the owner: the classic heap by calculation is 3,000 B under the reserve with everything at once, and an Off over HTTP waits when the seven connections are taken (D7)
- [x] 6.3 [L2] Update from one version to the next with a page that asks, with and without the site; factory reset; an image with French inside, then this one. Check: scenarios Note 2027-01-02: update, packs of the former version served, `PUT` with and without the site, three kept, and factory reset after it pass in `test_languages.py`. No image with French inside is built: it holds no pack, so the new image starts as on a blank area (first test), and what the page does with it is in the web-ui tests

## 7. Guides and merge

- [x] 7.1 Both guides: add a language, what the charger needs (Internet and the time), languages kept after an update. The French guide: first setup with the English labels beside each step. The screen: its eight languages, and why not the three others. `README.md` names the languages. `firmware/esp32/README.md`: complete the ten files before a version. Check: links and help tests. Done 2027-01-01: help and link checks pass
- [x] 7.2 Texts of 1.7 done
- [x] 7.3 `tools/check.sh` on the merged tree. Check: every job passes; `release esp32` against 1,671,168 B, with the room left noted in D12, for `m6-mqtt-tls`

## 8. Hardware, owner

- [ ] 8.1 [L3] 4 MB dev board, from the development version of today with its French page: update from the Firmware page, offer of French, one press. Then a factory reset and a setup from an Android phone; then French removed, a second reset and a setup again. Check: French back after one press; the first setup in French; the second one in English, with French offered on the first page of the home address
- [ ] 8.2 [L3] Test charger, controller connected, MQTT connected, no car: a language added. Check: RAPI errors, timeouts and missed heartbeats the same before and after the whole download; MQTT back by itself, time of the cut noted here. At the next real charge, a language asked for: refused with the text that says to try again after the charge. On the 16 MB dev board, with every language and an encrypted MQTT session: free heap at rest, and time from the start to `languages: 11 kept`, noted in D7

## 9. Two-line screen, in the first beta

- [x] 9.1 [L1] Screen: tables of `evse-core` made by its `build.rs` from the `lcd.*` keys of the eight files, one `static` in flash, never a `match` on the language (D11, L11). Check: English and French word for word as before; every state, cause and extreme value in the eight languages, 16 columns, ASCII; each short word read again by a fresh agent beside the screen it stands for; no growth of `.data` in the map file of `release esp32`; size of the image noted in D12. Done 2027-01-01: one text per language instead of a table, which had put 440 B in RAM; `.data` 13,872 B, 13,992 on `main`; figures in D12
- [x] 9.2 [L1] Language of the screen in `config` and the `display-text` resource, `openapi.yaml`. Check: records of earlier images read the same, `ja` refused, unknown value read as the controller Done 2027-01-01: 3 to 8 are `es`, `de`, `cs`, `nl`, `it`, `pt`; `ja`, `zh`, `ko` refused; 9 and 255 read as the controller, the rule earlier images apply to 3 to 8; each value read by `GET` is stored again by `PUT`, which is what a settings file does
- [x] 9.3 [L1] Light and screen: the eight languages, named by the browser, the one proposed, the sentence for Chinese, Japanese and Korean. Check: its scenarios; `tools/ui-size.sh origin/main` Note 2027-01-01: done, with the tests of both scenarios. The page's language (or English) is listed first after the charger's own text: one list, no second switch. The nine other files lost `installer.screen_en` and `screen_fr`; `installer.screen_no_cjk` is in `en` and `fr`, the rest in 1.7. Both guides still quote "Nova, in French" (7.1).
- [x] 9.4 [L2] Screen in German and Spanish on the simulator, without a pack. Check: lines read from the simulator Note 2027-01-02: German and Spanish, charge and pause, read from the simulated controller without a pack (`test_display.py`)

## 10. After the first beta: a charger without Internet

- [ ] 10.1 [L1] Installer route that takes a pack, its source in the description, its removal at the start of a unit without a password (D10). Check: scenarios of "An installer can send a pack", "An installer route takes a pack" and "A factory reset removes the packs of an installer"; [L2] sent during a charge, body cut, power cut in the middle of a reset
- [ ] 10.2 [L1] The browser as the way out. Check: its scenarios
- [ ] 10.3 Code and safety review, both guides, `tools/check.sh`. Check: no open finding, every job passes

## 12. All languages on a 16 MB board (owner, 2027-01-02)

- [x] 12.1 The number of places and of languages from the partition table (D2): `evse-core`, `nvs-map`, `api`, `firmware/esp32`, `openapi.yaml`. Check: [L1] both tables and one in between, limits 3 and 11, the twelfth place as spare, a power cut in a further place, history, certificate and last sector untouched, a partition full of other files, packs of the former rule still listed Done 2027-01-02
- [x] 12.2 Memory. Check: static RAM, main stack, heap and image before and after on `release esp32` and `test esp32`, no floor lowered; time until the list is ready with every pack; figures in D7 Done 2027-01-02, figures in D7; on a board: 8.2
- [x] 12.3 [L2] One test on a 16 MB image: every language, one replaced, restart Done 2027-01-02: `test_scenario_every_language_on_16_mb`
- [x] 12.4 Both guides and the "?" of the language: three on a 4 MB board, all on a 16 MB one. Check: help and link checks Done 2027-01-02; the texts then moved to the branch of the translated guides
- [x] 12.5 Hungarian (`hu`, owner 2027-01-02): last in `PackCode` and on the screen, in the lists of the page, `openapi.yaml`, both guides and `locales.mjs`. Check: [L1] numbers of the other languages unchanged, words of the screen, `locales.mjs`; image with and without it. The texts are completed and reviewed on their own Done 2027-01-02: +512 B, `hu.json` complete
- [x] 12.6 Code review and safety review. Check: no open finding Done 2027-01-02: no high finding, no defect in the code; five corrections in the texts, a test and `build.sh`

## 11. End

- [ ] 11.1 Archive after `m6-github-update` and `m6-mqtt-tls`, with `README.md` in the same commit
