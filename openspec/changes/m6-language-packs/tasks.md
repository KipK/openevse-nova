# Tasks

Starts once `m6-tls-client` and `m6-github-update` are on `main`.

## 0. Before the code

- [ ] 0.1 Reconcile this change with the merged specs of `m6-github-update` (`published-updates`, size of the page, reasons of `download_failed`). Check: `openspec validate m6-language-packs --strict`, no requirement changed twice
- [x] 0.2 [L1] Translate the whole file into Japanese and German first, and measure both packs. Check: at most 28,608 B each, else the way out of the design; sizes noted in L10 Done 2026-12-31
- [ ] 0.3 Design review by a fresh `architect`, then `safety-reviewer` on the open routes, the flash writes during a charge and the MQTT lock. Check: no open high finding

## 1. Translations

- [ ] 1.1 [L1] Check of the packs (`web-ui/scripts/locales.mjs`, written on 2026-12-31) in `npm run check`, and the packs made from the files without `lcd.*`: keys, placeholders, plural forms, HTML, size, missing texts (warning, or error for a version). Check: one failing fixture per rule
- [x] 1.2 `es`, `it`, `pt`: translation and second reading. Check: 1.1 passes without a missing text Done 2026-12-31
- [x] 1.3 `de`, `nl`, `cs`: same. Check: same, with the plural forms of Czech Done 2026-12-31
- [x] 1.4 `zh`, `ja`, `ko`: same. Check: same Done 2026-12-31
- [ ] 1.5 [L1] Words of the two-line screen: tables of `evse-core` made from the `lcd.*` keys of the translation files, eight languages, 16 columns, ASCII. Check: every state, cause and extreme value in the eight languages; each short word read again by a fresh agent beside the screen it stands for
- [x] 1.6 Texts about limits, safety and passwords read again in the ten languages by a fresh agent, translated back into English. Check: list of the differences closed Done 2026-12-31

- [ ] 1.7 Texts added or changed by the TLS changes since `fe4d2d2b`: translate them in the ten languages, same brief and second reading. Check: `node web-ui/scripts/locales.mjs --complete`

## 2. API and storage

- [ ] 2.1 [L1] Area of the packs in `nvs-map`: sectors 2 to 29. Check: malformed tables, overlap with the history or another partition, both flash sizes
- [ ] 2.2 [L1] Format of a place, choice of the free one, order of the writes. Check: power cut simulated after each operation, damaged byte, two packs of one language
- [ ] 2.3 [L1] Routes, codes, address, hourly bound, errors, `info`, `openapi.yaml`. Check: scenarios of `local-api` and "Writes are bounded"; random codes never give another address
- [ ] 2.4 [L1] Language of the screen in `config` and the `display-text` resource, `openapi.yaml`. Check: records of earlier images read the same, `ja` refused, unknown value read as the controller
- [ ] 2.5 [L1] Refresh after an update as a state machine. Check: scenarios of "Languages follow an update of Nova"

## 3. Firmware

- [ ] 3.1 Flash writes of the packs behind settings, mode, meter and history. Check: both images link, size recorded
- [ ] 3.2 Download with the ranges of the update, TLS lock, 30 s bound, end on an update or a reset. Check: heap back after each exit
- [ ] 3.3 Serving from flash in pieces, `ETag`. Check: heap with two pages loading a pack
- [ ] 3.4 Code review and safety review of groups 2 and 3. Check: no open finding

## 4. Page

- [ ] 4.1 [L1] French out of the image, language loaded at the start behind the loading screen. Check: scenarios of "The page starts in the right language"; `tools/ui-size.sh origin/main`
- [ ] 4.2 [L1] Settings: list, add, remove, update, three kept, failures. Check: its scenarios, keyboard and 320 px
- [ ] 4.3 [L1] Way out by the browser. Check: its scenarios
- [ ] 4.4 [L1] Offer at the end of the setup. Check: its scenarios
- [ ] 4.5 [L1] Light and screen: the eight languages, the one proposed, the sentence for Chinese, Japanese and Korean. Check: its scenarios
- [ ] 4.6 [L1] Existing tests in French read the pack; layout tests of Charge in the eleven languages, one theme. The Details button needs a width of 44 px in Chinese, Japanese and Korean, where its word is shorter. Check: Chromium green, time of the job noted

## 5. Publication

- [ ] 5.1 Packs on the site for versions and for `main`. Check: scenarios of `published-updates` from a test run

## 6. Emulator

- [ ] 6.1 [L2] Local site: add, replace, remove, fourth language, too large, 404, silent site, client gone, restart. Check: scenarios of `language-packs`; history unchanged
- [ ] 6.2 [L2] During a charge: Off, RAPI gap, encrypted and plain MQTT, update asked meanwhile. Check: bounds of "A language never holds up the charger"
- [ ] 6.3 [L2] Update from one version to the next with and without the site, factory reset. Check: scenarios
- [ ] 6.4 [L2] Screen in German and Spanish on the simulator, without a pack. Check: lines read from the simulator

## 7. Guides

- [ ] 7.1 Both guides: add a language, charger without Internet, languages of the screen; the README names the languages. Check: links and help tests
- [ ] 7.2 `tools/check.sh` on the merged tree. Check: every job passes

## 8. Hardware, owner

- [ ] 8.1 [L3] First setup of the 4 MB dev board from an Android phone in French. Check: French offered at the last step and shown
- [ ] 8.2 [L3] Test charger: a language added during a charge with MQTT connected. Check: result noted here

## 9. End

- [ ] 9.1 Archive with `README.md` in the same commit
