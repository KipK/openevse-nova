# Tasks

Groups 1 to 7 make the first beta possible. Group 9 comes after it. The branch goes to `main` in one piece after group 7: French must not leave the image before the charger can bring it back.

| Order | Groups | Agent | Needs |
|---|---|---|---|
| First | 0.4, 3.1 | `safety-reviewer`, `esp-firmware-dev` | This design; 3.1 on a tree with `m6-nvs`, whose static RAM is the starting point (L14) |
| At the same time | 1, 2, 4, 5 | `web-ui-dev` for 1 and 4, `rust-dev` for 2 and 5 | 4 needs the contract of 2.3, then a simulated charger; 1 and 5 need nothing |
| Then | 3.2 to 3.5, 6 | `senior-dev` or `esp-firmware-dev`, then `rust-dev` | 2 and 3.1 |
| End | 7, 8 | Coordinator, owner | Everything above |

**Critical path: 0.4 and 3.1, 2, 3.2 to 3.5, 6, 7.3, 8.1.** One agent that builds the firmware at a time. `m6-tls-client` 1.8 and `m6-mqtt-tls` 3.2 touch `tls.rs`, `download.rs` and the same static RAM: never at the same time as group 3. `m6-mqtt-tls` 5.1 waits for 4.1, which gives it the room in the page.

## 0. Before the code

- [x] 0.1 Reconcile this change with `main` and the merged and pending specs. Check: `openspec validate m6-language-packs --strict`, no requirement changed twice but the two of `m6-github-update`, archived before. Done 2027-01-01: facts L1 to L22; the delta of `session-history` was the one of `m6-mqtt-tls`, removed
- [x] 0.2 [L1] Translate the whole file into Japanese and German first, and measure both packs. Check: at most 28,608 B each, else the way out of the design; sizes noted in L10 Done 2026-12-31
- [x] 0.3 Design review by a fresh `architect`. Done 2027-01-01: one high finding (a 13th socket would reset the unit), two medium (memory with the access point up, reserve for an Off during a charge); last section of the design
- [ ] 0.4 `safety-reviewer` on the open routes, the flash writes during a charge, MQTT away for 30 s at most with load shedding and the overrun signal (D4), and the refusal of an update meanwhile. Check: no open high finding
- [ ] 0.5 Owner: the decisions of this review. MQTT away during a download; group 9 after the first beta; the offer on the normal page in the place of the setup

## 1. Translations

- [ ] 1.1 [L1] `web-ui/scripts/locales.mjs` (written on 2026-12-31) in `npm run check`, with `pt-PT` for Portuguese and the size measured without `lcd.*`. Check: one failing fixture per rule; a missing text only counted, refused with `--complete`
- [x] 1.2 `es`, `it`, `pt`: translation and second reading. Check: 1.1 passes without a missing text Done 2026-12-31
- [x] 1.3 `de`, `nl`, `cs`: same. Check: same, with the plural forms of Czech Done 2026-12-31
- [x] 1.4 `zh`, `ja`, `ko`: same. Check: same Done 2026-12-31
- [x] 1.6 Texts about limits, safety and passwords read again in the ten languages by a fresh agent, translated back into English. Check: list of the differences closed Done 2026-12-31
- [ ] 1.7 The 25 texts added since `fe4d2d2b` (Firmware page), the five `update.error_*` reworded under the same key, and those of 4.2 to 4.4: the ten languages, same brief and second reading. Last of all the texts before the beta, after the texts of `m6-mqtt-tls` if they are in it. Check: `node web-ui/scripts/locales.mjs --complete`; `git diff fe4d2d2b -- web-ui/src/locales/en.json` read line by line for a text changed under the same key

## 2. Host crates

- [ ] 2.1 [L1] `nvs-map`: area of the packs, sectors 2 to 29, through `find_in_spiffs`. Check: malformed tables, smaller partition, overlap with another one, both flash sizes; 0, 1, 30 and 31 never touched
- [ ] 2.2 [L1] `nvs-map`: format of a place, scan at the start, choice of the free one, one flash call per step, read back, removal (D2). Check on `RamFlash`: power cut at each flash word and in each erase, damaged byte, write that fails, two packs of one language with the version of the image and without, format of a later image read as free
- [ ] 2.3 [L1] `api`: routes, codes, refusals in the order of the table "Ask" of the design, hourly bound with a given clock, `languages` in `info`, `languages_full`, `openapi.yaml`. The request of a range for an image or for a pack, `Range::answer` shared. An update refused `busy` while a pack is downloaded, before the PIN. Check: scenarios of `local-api`, "Downloads are bounded", "Address of a version"; random codes and builds never give another address; the longest request stays within 142 bytes; `info` with three packs and the longest versions fits its buffer
- [ ] 2.4 Code review of the group. Check: no open finding

## 3. Firmware

- [ ] 3.1 **Probe**, before the rest: the three routes in a box of their own in the router, which answer `busy`, and the place for one flash call in the `config` task, empty. Check: `release esp32` and `test esp32` link with what they add taken from `MAIN_BYTES`; static RAM, size of the image and stack of an update added up again, noted in D7. **Stop**: above 512 B of static RAM or 24,576 B of stack
- [ ] 3.2 The place for one flash call, behind settings, mode, meter, history and certificate, before the update's; scan at the start. Check: figures of 3.1 still hold; time added to the start noted
- [ ] 3.3 The download (D3, D4): name, MQTT's memory, connection and sector above `HEAP_RESERVE_BYTES`, ranges, 30 s in all, end on a restart or a reset. `Site` of `download.rs` shared without `Attempts`. Check: the update tests pass unchanged; a refusal at each allocation gives everything back; socket, memory, then MQTT's token on every end
- [ ] 3.4 `GET` from the flash by pieces of the reply buffer, `ETag`, 304. Check: two pages that load a pack at once, heap noted
- [ ] 3.5 Code review by a read-only `senior-dev` and safety review of the group. Check: no open finding

## 4. Page

- [ ] 4.1 [L1] French out of the image; the language loaded at the start behind the loading screen; `pt-PT` given to `Intl`. Check: scenarios of "The page starts in the right language"; a cut pack in Chromium; `tools/ui-size.sh origin/main`, L2 corrected
- [ ] 4.2 [L1] One function that adds a language, with its waits (D6); Settings: the eleven names, three kept, failures in plain words. Check: its scenarios, keyboard and 320 px; the eleven names in Chromium, Firefox and WebKit
- [ ] 4.3 [L1] The offer above the page. Check: its scenarios; a browser without a stored choice, with `fr`, with `en`; not in the setup nor in the captive window
- [ ] 4.4 [L1] The pack brought to the version of the image (D5). Check: scenarios of "Languages follow an update of Nova"; once per load; nothing while a charge runs, nor during an update
- [ ] 4.5 [L1] Existing tests in French read the pack; one test of Charge at 360×640 with every warning in the eleven languages, one theme. The Details button needs a width of 44 px in Chinese, Japanese and Korean, where its word is shorter. Check: Chromium green, time of the job noted
- [ ] 4.6 Code review of the group. Check: no open finding

## 5. Publication

- [ ] 5.1 [L1] `tools/release.sh site` makes `lang/` from every version tag and from `main` (D9); `site.yml` with the whole history; `--complete` in `release.yml` before the toolchain. Check in `tools/release-test.sh`: two tags with other texts, a tag without language files, a withdrawn release whose tag stays, a broken file, `latest.json` byte for byte as before; `actionlint`
- [ ] 5.2 After the merge, on our own site: one pack of `main` read by ranges. Check: `application/gzip`, no `Content-Encoding`, 206 (L8)

## 6. Emulator

- [ ] 6.1 [L2] Local site through `/debug/update-site`: add, replace, remove, fourth language, too large, not gzip, 404, silent site, name not found with MQTT still there, client gone, restart, restart asked during a download, language during an update and the reverse. Check: scenarios of `language-packs`; history and certificate unchanged; heap back after each end
- [ ] 6.2 [L2] During a charge with MQTT and load shedding: Off while writing and while the connection opens, RAPI gap, MQTT back within 2000 ms, two event streams, lowest heap and stack, on two cores and on one. Check: bounds of "A language never holds up the charger"; D4 and D7 filled in
- [ ] 6.3 [L2] Update from one version to the next with a page that asks, with and without the site; factory reset; an image with French inside, then this one. Check: scenarios

## 7. Guides and merge

- [ ] 7.1 Both guides: add a language, what the charger needs (Internet and the time), languages kept after an update. The French guide: first setup with the English labels beside each step. `README.md` names the languages. `firmware/esp32/README.md`: complete the ten files before a version. Check: links and help tests
- [ ] 7.2 Texts of 1.7 done
- [ ] 7.3 `tools/check.sh` on the merged tree. Check: every job passes; `release esp32` against 1,572,864 B, with the room left noted for `m6-mqtt-tls`

## 8. Hardware, owner

- [ ] 8.1 [L3] 4 MB dev board, from the development version of today with its French page: update from the Firmware page, offer of French, one press. Then a factory reset and a first setup from an Android phone. Check: French back after one press; after the reset the setup is in French
- [ ] 8.2 [L3] Test charger: a language added during a charge with MQTT connected. Check: the charge does not change, MQTT back by itself, time of the cut noted here

## 9. After the first beta

- [ ] 9.1 [L1] Screen: tables of `evse-core` made from the `lcd.*` keys of the translation files, eight languages, 16 columns, ASCII, as one `static` in flash (L11). Check: every state, cause and extreme value in the eight languages; each short word read again by a fresh agent beside the screen it stands for; no growth of `.data` in the map file
- [ ] 9.2 [L1] Language of the screen in `config` and the `display-text` resource, `openapi.yaml`. Check: records of earlier images read the same, `ja` refused, unknown value read as the controller
- [ ] 9.3 [L1] Light and screen: the eight languages, the one proposed, the sentence for Chinese, Japanese and Korean. Check: its scenarios
- [ ] 9.4 [L2] Screen in German and Spanish on the simulator, without a pack. Check: lines read from the simulator
- [ ] 9.5 [L1] Installer route that takes a pack. Check: scenarios of "An installer can send a pack" and "An installer route takes a pack"; [L2] sent during a charge, body cut
- [ ] 9.6 [L1] The browser as the way out. Check: its scenarios
- [ ] 9.7 Code and safety review, both guides, `tools/check.sh`. Check: no open finding, every job passes

## 10. End

- [ ] 10.1 Archive after `m6-github-update` and `m6-mqtt-tls`, with `README.md` in the same commit
