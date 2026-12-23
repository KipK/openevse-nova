# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. Tests that build a `RawReading` live in `crates/evse-core/tests/`. Each group ends with one code review by an agent that did not write it.

## 0. Decisions, probes and review gates (before any code)

- [x] 0.1 Owner answers the questions of design.md. Verify: each answer is recorded in the table and folded into the specs (2026-12-23; the broker question belongs to group 9)
- [x] 0.2 Probe static RAM, stack and heap (A17, A24, D11). Agent: `esp-firmware-dev`, throwaway worktree and branch from `main`, never merged, deleted after the report.
  - **First, `main` unchanged:** main-stack margin of `release esp32` and `test esp32` (`_stack_start_cpu0` - `_stack_end_cpu0` - 32,768 B; expected 1,040 B on `release`), image sizes, and the L2 figures below.
  - **Then add, without behaviour:** two `Quantity` (8 in all) with their cells; two `String<52>` in the measurements part of `MqttSettings`, its DTO and record, stored and subscribed; 300 B of dummy state in `Charger` (two `GridInput` of 48 B, in fact 64 B each, one window of 108 B, settings and phase); a 32 B solar settings cell between the cores; `STATE_BUF` 2,880 B with the assert of `ota.rs` moved to the new figure. Keep the optimiser from dropping them. Lower `MAIN_BYTES` (`firmware/esp32/src/heap.rs`, the three values) until `release esp32` links with its margin of today; that number of bytes is `N`.
  - **Record for both states:** `N`; margins and image sizes of `release esp32`, `test esp32`, `test esp32s3`; on L2 (`test esp32s3`), main-stack and core-1 high-water of `test_scenario_main_stack_after_connect_and_settings_put` and `test_scenario_readings`, and the result and free heap of `test_scenario_held_upload_beside_event_streams`.
  - **Go when** the margin of `release esp32` is at least 1,000 B, the main-stack high-water at most 24,448 B, `N` at most 1,280 B, and a held upload is still accepted beside one stream (say also beside two and three, as today). Otherwise stop: the architect chooses among the levers of `m2-load-shedding` D12.
  - Verify: the figures, `N` and the verdict are in D11 [L1 size, L2]
- [x] 0.3 Probe the pause and the wake without a vehicle (A11). Agent: `esp-firmware-dev`, `main` unchanged, no code. It can run at the same time as 0.2, in another worktree.
  - **Setup:** `test esp32s3` in the L2 chain (`tests/l2/hold_unit.py`, recipe "Debug console" of `tests/l2/README.md`), then the vehicle unplugged in the simulator, mode Normal, console lines read from `/api/v1/events`.
  - **Do five times:** `POST /api/v1/commands/pause`, wait 31 s, `POST /api/v1/commands/resume`, wait for the next two `$GS`.
  - **Record** the `rapi:` lines of the five cycles and the `nvs` erase count of `info` before and after.
  - **Go when** there are exactly five `$FS` and five `$FE`, all answered `$OK`; no `$GS` reads state 0x03; every `$SC` ends with ` V` (nothing written to the controller's EEPROM); the erase count is unchanged. If Nova sends no `$FS` or `$FE` without a vehicle, say so: that corrects A11 and failure 8 of the design. The relay itself rests on the controller's source (A11), not on this run.
  - Verify: the lines and the verdict are added to the evidence of A11 [L2]
  - **GO, 2026-12-23 [L2].** The erase count cannot show a write (a stored `mode off` leaves it at 0): `flash.ops` of `/debug/stats` and the `nvs` bytes were compared instead, and 7.3 now asks for them. A pause by a gate can also send `$SC 6 V`, then `$SC n V` at the resume, both volatile: 7.3 must expect them.
- [x] 0.4 Rebase on `m2-measurements-page` (archived) and `m2-online-help` (on `main`, not archived). Done 2026-12-23 by the `architect` on 84cecb2e: each modified requirement compared word by word with the merged specs, and with the deltas of `m2-online-help` where it modifies the same one.
  - Only solar differences remain, plus one correction: "Refusals use explicit codes" said `retry_after_s` 50 for a resume 10 s after a pause; the pause is 30 s (`MIN_OFF_MS`, `charge-control`), so 20.
  - Now modified for solar: "Useful measurement rows come first", "Each measurement row says what it is for", "Links between the settings pages never drop unsaved edits", "Help opens in a small window on request", "Each field keeps one short line", and in `config` "An update or a rollback keeps the MQTT settings", which promised that every record stays readable by the image before.
  - **Order of archiving:** `m2-online-help` first, because three of these exist only in its deltas. `m2-nova-icon` may touch "The UI is served from the firmware image within its size budget": the second of the two to archive compares again. Done 2026-12-23, after the archive of `m2-nova-icon` and `m2-installable-app`: both requirements take the present wording.
  - Verify: `openspec validate m2-solar-divert --strict` passes
- [x] 0.5 Design review by a fresh `architect` (2026-12-23, one high and four medium findings, folded; the budgets are judged again after 0.2): the law, enough sun (D1), D1b and D2 against the simulation, the hold on missing data (D5), a resume without sun (D6b), budgets after 0.2, missing cases. Verify: findings folded
- [x] 0.6 Safety review by `safety-reviewer` (2026-12-23: fix, findings folded): INV1 to INV16, the failure-mode table, mode Solar in every rule written for mode Normal, pauses and resumes, **a charge that starts hours after the user's resume (D6b)**, 6 A for one hold without readings (D5), a hold only on a charge that runs or is starting (D4), the shedding cap after a solar pause (D9), the storage of the mode. Verify: gate passed before group 1

## 1. Shared types (`rust-dev`)

- [ ] 1.1 Quantities battery power and solar power for the car (W, thousandths), 8 in all; the `configured` bits stay a `u8`, asserted at compile time (A20). Verify: "Battery power", "Solar power for the car"; existing measurement tests pass [L1]
- [ ] 1.2 `CapSource::Solar`, last in the tie order, and its input in the resolver. Verify: "Solar below the user limit", "Solar and load shedding tie", "Tie with the solar cap", "Optional cap absent"; resolver properties extended [L1]
- [ ] 1.3 `solar::Settings` with its default and `Mode::Solar`, with one helper "the mode allows charging" used at every place of A9. Verify: the existing `charge-control` tests pass, and no comparison with `Mode::Normal` is left in `charger/` or `config/` outside that helper and the defaults [L1]
- [ ] 1.4 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 2. `config`: installer record v4 and the mode (`senior-dev`, parallel with 3)

- [ ] 2.1 `InstallerV4`, written only when a solar setting differs from its default. Verify: "Record from before solar", "Unit that never used solar", golden largest record (at most 32 B), damage and arbitrary-bytes tests [L1]
- [ ] 2.2 `ModeV1::Solar` in user record v1; the write timing of Normal applies. Verify: "Mode Solar restored", "Mode toggling flood" with three modes, the 5000 ms of "Storage latency when heap is low" for Solar; a test decodes the new record with the previous mode enum and gets an unreadable record, so mode Off [L1]
- [ ] 2.3 Validation. Verify: one test per rule, "Hold time too long" [L1]
- [ ] 2.4 The solar store job, serialised with limits and shedding, writing the shared refresh delay; refused before the mark, without limits, and when it turns the option off in mode Solar. Verify: "Solar stored beside shedding", "Write failed", "Option turned off in mode Solar", "Unreadable installer record"; a power-cut test gives the old or the new record [L1]
- [ ] 2.5 `nova-nvs`: solar flags and mode `solar` in `provision` and `inspect`. Verify: its tests [L1]
- [ ] 2.6 Code review by a read-only `senior-dev`. Verify: findings fixed or answered

## 3. `evse-core`: the solar cap (`senior-dev`)

- [ ] 3.1 Make `GridInput`, `EvRange`, `Window` and the power arithmetic usable by `solar.rs` (D9), and add the two inputs to `GridInputs`, each optional. Verify: the shedding tests pass unmodified; "Grid power does not refresh battery power", "Retained battery power", "Changed for solar", "Topic changed during a charge" [L1]
- [ ] 3.2 The law, accepted power up to 6 A, enough sun, fall and rise for both references and the three battery settings (D1 to D3). Verify: the scenarios of "Accepted grid power only fills the gap to 6 A", "Enough sun is a target of 6 A or a car that imports nothing"; the scenarios of "The usable surplus…", "Car first…", "Battery first…" (both), "Solar power for the car is taken as it is", "Both references share the same rules in time", "The battery setting belongs to the grid surplus", "One setting chooses the reference", "The solar cap falls…", "Charging starts and rises…"; properties for INV1 to INV5 on random readings, periods, vehicle ramps and refresh delays [L1]
- [ ] 3.3 The hold with its one timer for clouds and missing data, and the entry into mode Solar (D4 to D6), a change of reference, battery setting, accepted power or phases included. "A start in progress" is a latch of its own, set and cleared as in D4, never the watch of A29. Verify: the scenarios of "Only Nova's own start command puts a start in progress"; "Cloud while the current is being set" and "Reading lost while the current is being set" on the `Charger` with the `$SC` reply held back; the scenarios of "Clouds hold…", "The hold never starts a charge", "No recent reading…", "Mode Solar always decides…"; properties for INV4, INV6, INV13, INV15 and INV16 with local wakes, console frames, faults and a controller stuck in 0x00, with meters of 1 to 120 s [L1]
- [ ] 3.4 `Charger` wiring: settings as a level, the cap in `evaluate`, status for the API, the refusal of mode Solar with the option off. Verify: "Mode Solar needs the solar option", "The solar cap exists only in mode Solar"; INV7 within one run; INV8 on two `Shedder` fed the same readings, `$GG` and commanded current; the scenarios of "Solar never weakens load shedding", with the closed-loop comparison of D9 (house, car and meter simulated, so that the readings follow the current); INV11 [L1]
- [ ] 3.5 Pauses and resumes in mode Solar, with the test "solar alone closes the gate" and the conversion of a resume into Nova's own pause (D6b). Verify: the scenarios of "A resume in mode Solar waits for the sun", "Solar after Off with enough sun", "Solar after Off at night", "Solar after Off with another gate closed", "Resume in the evening, sun in the morning", "Normal to Solar keeps every pause", "Night", "Restart in the night", "Stop at the charger in the night", "Stop that Nova cannot see", "Wake in the morning", "Surplus lost before the start"; the scenarios of the eight modified `charge-control` requirements run in both modes; a hand-over test after a resumed user pause (handed over) and after a resumed external stop (only with a confirmed `$FS`); a property on random commands, gates and stops for INV9, INV10 and INV14; `resume_ends_stop` is false after the conversion; the scenarios of "A resume that waits for the sun can be undone in place", with a factory reset latch during the wait; "Power cut during a user pause", "Power cut in mode Off"; `charger_invariants.rs`, which generates only Off and Normal today, also generates mode Solar with grid readings, and its record of who stopped the controller knows the converted resume [L1]
- [ ] 3.6 Bounds. Verify: "Worst case" with random square waves of sun, bad values and silences for 4 virtual hours, "Relay bound is not met by doing nothing", "Bad value every two minutes", "Bad and good values take turns", "One good reading of a slow meter", at holds of 0 and 300 s [L1]
- [ ] 3.7 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group. Verify: findings fixed or answered

## 4. Two rows for the Measurements page (`rust-dev`, after `m2-measurements-page`)

- [ ] 4.1 Battery power and solar power for the car in the measurement part of the MQTT settings: `mqtt` record v4 only when one topic is set (D8), validated, subscribed, cleared and reported like the others. Verify: "Battery power not configured", "Unit without solar topics" with the golden v3 record unchanged, "Battery power topic stored", "Topic cleared before going back"; the topic sent, stored, subscribed and shown is the same for eight distinct topics; the widest measurements document fits `STATE_BUF`, and a PUT of eight topics of 52 B fits the 1,024 B of a request; the scenarios of the modified "An update or a rollback keeps the MQTT settings" [L1]
- [ ] 4.2 Texts that do not fit together: an error of its own in `config`, 422 `texts_too_long` with `over_bytes` for both resources. Verify: "Everything at its longest", "Usual lengths", "Topics too long together", "Connection texts too long for the stored topics", "Client that does not know them" [L1]

## 5. `api` and firmware glue

- [ ] 5.1 Contract first (`rust-dev`): `openapi.yaml` for mode `solar`, the solar resource, the `solar` state object, `caps.solar`, `installer.solar_rev`, 409 `solar_off` and `solar_mode_active`, 422 `texts_too_long`. Verify: examples validate, `api_version` unchanged [L1]
- [ ] 5.2 Mode command and solar resource (`rust-dev`). Verify: "Choose Solar", "Mode Solar with the option off", the scenarios of "Installer solar resource" [L1]
- [ ] 5.3 State (`rust-dev`): the `solar` object in a function that is not inlined, `STATE_BUF` 2,880 B, and the rows of `m2-load-shedding` D12 worked out again with the assert of `ota.rs` (43,712 -> 44,096), `HELD_NEED` 49,640 and `FULL_NEED` 61,928 in `test_stream_heap.py`, run whole, and the sizes expected in `crates/api/tests/handlers/ws.rs`. Verify: "Holding", "Meter lost during a charge", "Resume at night", "Waiting for sun", "Check of the sign in mode Normal", "Cable below the user limit", "Shared refresh delay", "Installer data stays off the stream", "Contract carries the new names" [L1]
- [ ] 5.4 Firmware glue (`esp-firmware-dev`): the settings cell written at boot before the first turn and after each store, the resource route, `MAIN_BYTES` less 704 B from 0.2 (720 B for `test esp32`), on the classic chip only (D11), measured again with the real code. Verify: `release esp32` and `test esp32s3` build under their gates, main-stack margin at least 1,000 B [L1 size]
- [ ] 5.5 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 6. Web UI and user guide

All of this group follows "Keeping the UI small" in `web-ui/README.md` (owner, 2026-12-23): shared form, `saveButton`, `formatNumber` and `formatTime` first, and the signed difference of `tools/ui-size.sh origin/main` written with each task. The starting point is 98,070 B, after `m2-ui-size`.

- [ ] 6.1 Raise the UI budget to 110,592 B wherever the old figure is checked or written, accepted by the owner on 2026-12-23 (Q2). Agent: `web-ui-dev`. Verify: "UI over the size budget", "Oversized UI" [L1]
- [ ] 6.2 Solar page and mode choice (`web-ui-dev`): switch alone while off, the settings with the lines, notices and "?" buttons of D10, live sentences. Verify: the scenarios of "Solar charging is an option", "The installer configures solar charging", "The Solar section shows the meter in words", "Battery power is shown with its direction", "Saving MQTT or measurement settings warns in mode Solar", "Texts too long together are explained", "Open Solar", "Solar settings without help", "Help of a solar setting", "Car first", "Battery first without battery power", "Solar option off", "Used by both", "Solar setting typed but not saved"; each line at most 90 characters in both languages; the solar topics are in `web-ui/src/lib/help.ts`, and the test that compares buttons and topics renders the Solar page too [L1]
- [ ] 6.3 Charging screen: banners, details, three modes. Verify: the scenarios of "The Charging screen says what the sun allows" at 360x640 in French, "Waiting for sun", "Resume undone", "Paused by the user without sun"; the UI size with the gate (`cargo test -p api --test ui_budget -- --nocapture`, not `size.mjs`) and the image size recorded in D11 [L1]
- [ ] 6.4 `docs/solar-charging.md` (English, for everyone). Verify: every label matches the UI, and each point below is there:
  - quick setup, with a check step: start a charge in mode Normal and see the page's figure move toward "from the grid"; if it moves the other way, change the sign; if it does not move, the meter does not see the car (R8);
  - which reference for which home (D1b, no promise beyond its bold cells), export limits included;
  - battery first and car first, how to see a battery that loses its charge to the car (R1), water-heater diverters with battery first;
  - accepted grid power: only to reach 6 A, sun alone above, the night; to charge at 16 A with sun and grid together, use mode Normal with a 16 A limit;
  - what happens with clouds, with a value that stops, and in a week without sun: the car stays uncharged, choose Normal; Resume in the evening waits for the sun. **For a stop that must last, choose Off**: a pause is lost after a power cut (R12), and a stop on the charger itself may not be seen (R11). Resumed by mistake: "Stay paused", or press the button again;
  - cars that give up after pauses, and cars that charge badly at 6 A (Zoe): a known limit, not solved yet;
  - three phases: about 4.1 kW of sun to start, also for a car on one phase;
  - two chargers on one meter: one at a time in mode Solar, or an automation that splits the power;
  - refresh delay: shared with load shedding, which reacts later to a dead meter when it is longer;
  - meters: send raw values; an average over one minute is fine, over two minutes or more it is not;
  - a meter in VA (D2b): 1 VA counts as 1 W; a meter in W is better when there is one; battery first needs a grid value in W, such as the one of the battery's own meter, or 300 taken off the VA sent to the grid;
  - going back to an older firmware: solar page to its defaults **and** both topics cleared first
- [ ] 6.5 `docs/mqtt-meter-recipe.md`: Linky with production (one signed value, drawn minus sent, SINSTS minus SINSTI; the correction of D2b for battery first). `factor` of recipe A only multiplies one value, so this needs a payload of its own; the sentence of "W or VA" that calls VA always more careful is corrected. Also: battery power with Home Assistant's sign (A19), raw production, and a recipe for zero-export homes with every point of D1b: where the available power comes from, the house without the car, the battery, the margin, publishing only while the source is alive. Verify: a reader can name what to include and what not to count twice (6.7); the YAML is checked against Home Assistant's documentation and every recipe is marked "not verified on hardware"
- [ ] 6.6 Help texts, English and French together, for the seven topics of D10: `solar`, `solar_reference`, `home_battery`, `accepted_grid_power`, `solar_hold`, `battery_power`, `solar_power`, each in `docs/help/en/` and `docs/help/fr/`; `grid_power` and `refresh_delay` changed in both as D10 says, 1,500 characters at most (the French ones are at 1,272 and 1,280). Agent: `web-ui-dev`, after 6.4 and 6.5, in the same merge as 6.2. Verify: `node web-ui/scripts/help.mjs`; each text removed from the page by D10 is in its topic
- [ ] 6.7 Readability review of 6.2 to 6.6 by a fresh agent briefed as a non-technical reader, and code review by a read-only `web-ui-dev`. Verify: "Review"; findings fixed

## 7. Integration checks

- [ ] 7.1 Plant tests on the `Charger` with a virtual clock (`senior-dev`), invented days: meters of 1, 5, 10, 30 and 60 s, vehicle ramps of 0.2 to 1 A/s, one-phase car on three phases, grid and battery out of step; a battery that yields, full, at its maximum power, discharging in the evening, and a flickering load (INV12); a meter in VA with 0, 200 and 300 var for the three battery settings, with and without the correction of D2b. Verify: no oscillation at constant sun and load (at most one change of current per 10 minutes once settled); "Both on"; "Cloudy day" [L1]
- [ ] 7.2 Comparison with upstream on its recorded days: an ignored test that reads `../openevse_esp32_firmware/divert_sim/data` in place (A23: the files are not committed, CI does not have them), with a model of upstream's behaviour written from the audit, not from its code. It reproduces failures 2, 3 and 5 of the design's table, uses the solar-only days for the second reference, and prints energy, bought energy and starts per day. Verify: run once by hand, figures recorded in "Simulation" beside those of the model; it says why it skips when the directory is absent [L1]
- [ ] 7.3 L2 with the simulator and the test broker (`rust-dev`): start, rise, cloud, hold, pause and return of the sun (hold of 30 s); `unavailable` during a charge, then a dead feed; Resume and Off to Solar without sun, then sun; mode Solar during a charge without sun; option refusals; restart during a solar pause and during a charge; battery first with a plant that yields; solar power for the car; `$FS`/`$FE` counted without a vehicle, `$SC 6 V` and `$SC n V` around a pause allowed; `flash.ops` and the `nvs` bytes unchanged over 10 minutes. Verify: each asserted from the state and the RAPI log; the shedding L2 tests pass unmodified [L2]
- [ ] 7.4 `safety-reviewer` on the whole diff. Verify: gate passed

## 8. Follow-ups for real homes

- [ ] 8.1 Add the checks for homes with real panels to `v1-real-charger-validation`: a sunny and a cloudy day per reference, each battery setting with the battery's real error (A21), a Linky with production and its reactive power at rest (A35), cars that give up, the first pilot after a night, a zero-export home with a computed value. Agent: `architect`. Verify: each task has a pass criterion

## 9. L3 on the test charger, no vehicle (owner)

**Needs the owner's agreement on the day.** These tasks publish test values on the owner's broker, on topics made for the test, never on the house's own ones, and change the MQTT settings of the charger for the time of the test. Nothing is sent to Home Assistant.

- [ ] 9.1 Sign check with the real meter, read only: the page says "come from the grid" with the right figure. Verify: agrees with the meter [L3]
- [ ] 9.2 Fed grid power: -3000 W for 3 minutes, then +500 W, then silence. Verify: start after 60 s and the dwell at the solar current, 6 A, `$FS` after the hold, `no_data` after the refresh delay, a resume accepted without sun; no click of the relay at `$FS` and `$FE`; console lines recorded [L3]
- [ ] 9.3 Restart in a solar pause, then fed sun. Verify: resumes by itself, one `$FE` [L3]
- [ ] 9.4 Free heap with MQTT and one stream, and an upload in mode Solar without a vehicle. Verify: figures in D11 [L3]
- [ ] 9.5 The owner reads the pages and the guide, in French for the UI. Verify: approval recorded here

## Workflow follow-up

- Later change, asked by the owner: minimum current of the car, for the whole charger, load shedding included.
- Archive with `README.md`: roadmap line "Solar divert", image size, features.
- Trial start for zero-export homes: only if users ask (design, Non-Goals).
