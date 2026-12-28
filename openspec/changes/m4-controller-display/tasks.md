Base: `m4-status-led` merged.

## 0. Gate

- [ ] 0.1 Design review by a fresh `architect` (done 2026-12-28, its corrections are in the text), then by the `safety-reviewer`. The questions to the owner answered and written into the design. Check: no open high or medium finding

## 1. Implementation

One agent per task. 1.1 to 1.3 can follow each other in any order; 1.4 needs 1.3, 1.5 needs 1.1, 1.2 and 1.4, 1.6 needs 1.5, 1.7 needs 1.4.

- [ ] 1.1 `senior-dev`, `rapi`: `$F0`, `$FB` and the wider `$FP` as normal commands, the console check unchanged (D6); the screen wanted, the pick after the console, the 250 ms, 10 s and 60 s rules, the fault rule (D2 to D5). `next_deadline_ms` gives the time of the next display frame, and `pick` gives none before it (F12). Tests first: one per scenario of `rapi-link` and `rapi-protocol`, the frames of F4 written out, and the invariants of the design over random inputs with a screen that changes all the time. Check: `cargo test -p rapi -p evse-core`; a pick placed before the polls makes a test fail [L1]
- [ ] 1.2 `rust-dev`, `evse-core`: the text module and "at rest" in the output of `StatusLed` (D4, D7, D8). Tests first: a snapshot of every line of the table in both languages, every state, cause and extreme value within 16 printable ASCII characters, the order of the causes. The table is read by the owner. Check: `cargo test -p evse-core` [L1]
- [ ] 1.3 `rust-dev`, `config`: entry 6 of the system record with its line "if dropped"; an unknown value reads as the controller's text. The longest record stays within 560 B. Check: `cargo test -p config` [L1]
- [ ] 1.4 `rust-dev`, `api`: `GET` and `PUT installer/display-text` on page `display`, a variant of `SystemUpdate`, the value in `system_digest`, `api/openapi.yaml`. Check: `cargo test -p api`, access tests included [L1]
- [ ] 1.5 `esp-firmware-dev`: the inputs and the call in the `led` task, the shared cell, the level given to the link at each control turn, the two routes. Check: `firmware/esp32/build.sh release esp32`, `test esp32s3` and `emu esp32`, `NOVA_LINT=1` for each; image size, main stack (32,768 B or more) and static data (512 B more at most) recorded here [L1]
- [ ] 1.6 `rust-dev`, `tools/nova-rapi-relay` and `tests/l2`: with `--augment` the relay answers `$F0`, `$FP` and `$FB` itself from the raw frame, with the 10-word limit, and gives the two lines, the colour and who writes on its control port (F17). A new `test_display.py`: a charge, a pause by the user and one by the schedule, a fault and its end, a controller restart, the option off after a restart of Nova, a relay that refuses `$FP`. Check: relay tests; `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke test_display.py test_led.py test_api_routes.py` [L2]
- [ ] 1.7 `web-ui-dev`: the page "Light and screen", « Voyant et écran »: the choice of the text with its own Save, a line saying that only chargers with a two-line screen are concerned, the delay named for both. Tests from the scenarios of `web-ui`. Check: `npm run check`, `npm test`, `npm run build`, `npm run test:e2e -- --project=chromium`; `tools/ui-size.sh origin/main` and what is left under 131,072 B recorded here [L1]
- [ ] 1.8 `web-ui-dev`: guides in `docs/en` and `docs/fr`: what the screen shows, the backlight, the text that stays if Nova stops, faults shown by the charger itself, the new name of the page; the sentence on the pause shown in white holds only for the charger's own text. Check: `npm test` passes with the help files; texts read by the owner [L1]

## 2. End

- [ ] 2.1 Code review of 1.1 by a read-only `senior-dev`, of the rest by a read-only `rust-dev`, and `safety-reviewer` on the diff. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]

## 3. On the charger

- [ ] 3.1 **Owner only**, in front of the test charger, about 10 min, no vehicle, because it takes eyes on the display [L3]:
  - every text of a state that can be had without a vehicle, in both languages: no leftover character, no odd character in place of a space or a colon;
  - the three details in turn, and the address opens the page;
  - the colours are those of the light; dark after the delay, lit again by a new state;
  - option off: the charger's own text is back at once.

  Check: the owner's answers noted here
- [ ] 3.2 Coordinator, on the test charger, through the API, the log and an event stream: the setting stored, applied and kept after a restart of Nova; the controller restarted from the page Firmware, then taken over again; the answer time of a 16-character `$FP` (F8); then one night with the option on: the event stream shows no link down, no restart and no missed heartbeat. The texts that need a vehicle go to `v1-real-charger-validation`. Check: results noted here
