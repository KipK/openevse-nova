## 0. Gate

- [x] 0.1 One review of the design by a fresh `architect`. Check: no open high or medium finding. Done 2026-12-27; ten findings (B1 to B10) and the low ones are written into the design, the specs and these tasks. The hardware probe that stood here is settled from the source (F5 to F7); the look at the LEDs is 3.1.

## 1. Implementation

One agent per task. 1.1 first. 1.2 and 1.3 can run side by side; 1.4 needs 1.3, 1.5 needs 1.2 and 1.4, 1.6 needs 1.5, 1.7 needs 1.4.

- [ ] 1.1 `rust-dev`: the size limit of the UI, 131,072 B (D9; owner, 2026-12-27), in `firmware/esp32/ui_pack.rs`, `build.sh`, `README.md`, `AGENTS.md`, `crates/api/tests/ui_budget.rs` and `web-ui/scripts/size.mjs`. Check: `git grep -nE '126[,_]?976'` finds only specs, changes, archives and dated results; `cargo test -p api --test ui_budget`; `firmware/esp32/check-guard.sh` still refuses an oversized image [L1]
- [ ] 1.2 `rust-dev`, `evse-core`: the pure module (D2 to D5): colour, effect, brightness, rest, wake. Tests first, one per scenario of `status-led` that speaks of a colour, an effect or rest. Properties: during a fault the output is steady red at 10 % or more, whatever the network, the settings and the wake; without a new colour, a wake, a new setting or a fault, it is at the rest brightness once the delay has passed. Check: `cargo test -p evse-core` [L1]
- [ ] 1.3 `rust-dev`, `config`: entries 3 to 5 of the system record with their ranges and their line "if dropped", bit 9 of `Pages`. The longest system record, entries included, stays within 560 B. Check: `cargo test -p config`; the reference record of version 0x80 still loads [L1]
- [ ] 1.4 `rust-dev`, `api`: `GET` and `PUT installer/led` on page `display`, a variant of `SystemUpdate`, the answer with the document, the three values in `system_digest` with a test that each one moves `system_rev` (F15), `api/openapi.yaml`. Check: `cargo test -p api`, access tests with ten pages included [L1]
- [ ] 1.5 `esp-firmware-dev`: the driver, the task, the start test, the flag raised by the `events` task, the two routes, the log line of test images (D1, D3, D8). Check: `firmware/esp32/build.sh release esp32`, `test esp32s3` and `emu esp32`, `NOVA_LINT=1` for each; image size, main stack (32,768 B or more) and static data (less than 512 B more) recorded here; no use of GPIO17 by the driver in `test esp32s3` and `emu esp32` [L1]
- [ ] 1.6 `rust-dev`, `tests/l2`: a new `test_led.py`, from the log lines: the start test, then a charge that starts gives teal within 1000 ms, the link cut gives white, a fault gives red at the normal brightness and stays, rest after a delay of 10 s, a press wakes it, the settings apply without a restart and survive one. `test_api_routes.py` and `test_auth.py` with ten pages. Check: `L2_CHIP=esp32s3 tests/l2/ci-run.sh nova smoke test_led.py test_api_routes.py test_auth.py` [L2]
- [ ] 1.7 `web-ui-dev`: the page "Light" (D7): `lib/pages.ts` with its icon, the three fields through `SystemForm` with percent and minutes, no "restart needed" after a save, the line on rest and the line on boards, texts in both languages, the padlock and the switch of Access. Tests from the scenarios of `web-ui`. Check: `npm run check`, `npm test`, `npm run build`, `npm run test:e2e -- --project=chromium`, `git diff --exit-code firmware/esp32/ui` after the commit; `tools/ui-size.sh origin/main` and what is left under 131,072 B recorded here [L1]
- [ ] 1.8 `web-ui-dev`: guides in `docs/en` and `docs/fr`: the colours, the blinking, the rest, a pause that is violet here and white on the display, a press that also pauses or resumes, chargers without LEDs, and that the light is no safety signal. Check: `npm test` passes with the help files; texts read by the owner [L1]

## 2. End

- [ ] 2.1 One code review of the change by a read-only `rust-dev`. Check: no open finding
- [ ] 2.2 `tools/check.sh` on the final tree. Check: every job passes [L1, L2]

## 3. On the charger

- [ ] 3.1 **Owner only**, in front of the charger, about 15 min, because it takes eyes on the LEDs [L3]:
  - how many LEDs light up, and that all of them do;
  - the colours: red, green and blue at start, then the state shown, never a leftover colour;
  - a brightness that suits the place, at normal and at rest;
  - no flicker and no wrong colour during 10 min of Wi-Fi traffic, which the coordinator makes, with settings saved meanwhile.

  Check: the owner's answers noted here
- [ ] 3.2 Coordinator, on the test charger through the API and a browser: settings stored, applied and kept after a restart; a value out of range refused; the page asks for the password, then not once it is open; a change by another client appears on the page; at 100 %, a restart (white until the controller answers, F18) and 10 min without another restart, seen by an event stream that stays connected; the state of the charge is the same before and after. The states that need a vehicle go to `v1-real-charger-validation`. Check: results noted here
