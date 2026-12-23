# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. Each group ends with one code review by an agent that did not write it.

## 0. Review gates (before any code)

No probe is open: the only measurement a decision needed, the UI size, is done (design A18).

- [x] 0.1 Design review by a fresh `architect`: D1 and D2 confirmed, no high finding; findings folded 2026-12-23 (design A12, A21 to A24, D3, D4)
- [x] 0.2 Safety review by `safety-reviewer`: INV1 to INV4, the failure-mode table, damaged record, load shedding untouched. 2026-12-23: go with changes, findings folded (design A16, A25 to A27, D4, D5, INV4, "After a damaged record")

## 1. `config`: two parts in one record (`rust-dev`)

- [x] 1.1 Group the six topics and `use_retained` in one value inside `MqttSettings`; the persisted types do not change. Verify: the largest v1, v2 and v3 goldens pass unmodified (INV3); "Update with topics stored", with six distinct topics, from v1, v2 and v3 records [L1]
- [x] 1.2 Validation per part, and the whole record checked at staging. Verify: "Connection stored", "Measurements stored", "Measurements stored before any connection", "Two stores at once", "Base topic above a stored topic"; a property test on random settings: one part stored leaves the other equal (INV1, INV2); the existing validation scenarios pass [L1]
- [x] 1.3 "Power cut during a store" through the record map: cuts at every offset of a store of each part give the old or the new settings; "Return to the previous image": a record stored after this change equals the one the previous encoder writes. Verify: both tests; `nvs-map` sources unchanged [L1]
- [x] 1.4 Adapt `tools/nova-nvs` to the new value. Verify: its tests pass with unchanged flags and output [L1]
- [x] 1.5 Code review by a read-only `rust-dev`. Verify: findings fixed or answered (2026-12-23: no high or medium finding; two low ones passed to 2.2)

## 2. `api` and firmware glue

- [x] 2.1 Contract first (`rust-dev`): `installer/measurements` in `openapi.yaml`, reduced `installer/mqtt`, examples named after the scenarios. Verify: `api/check.sh` passes, `api_version` unchanged [L1]
- [x] 2.2 Resource and router (`rust-dev`): GET and PUT of the measurements, merge at staging, `base_topic` named for a covered topic. Verify: every scenario of the `local-api` delta; six distinct topics and six distinct readings come back under their own names (INV2); the widest document fits `STATE_BUF`; `mqtt_never_acts` and the guard tests cover the new route [L1]
- [x] 2.3 Firmware glue (`esp-firmware-dev`): the route in `installer_path.rs` with the lock, the buffer check and the result of the MQTT PUT; no new static. Verify: `release esp32` and `test esp32s3` build, clippy clean [L1]
- [x] 2.4 Record image size, main-stack margin and statics of `release esp32` in D6. Verify: margin at least 1,000 B; otherwise stop and ask the architect [L1 size] (2026-12-23: 1,040 B; figures in D6)
- [x] 2.5 Code review by a read-only `rust-dev`, and `safety-reviewer` on groups 1 and 2 (INV4). Verify: findings fixed or answered (2026-12-23: both passed, low findings folded)

## 3. Web UI and guides (`web-ui-dev`)

- [x] 3.1 One shared function "which measurements load shedding needs", used by the Load shedding page and the new page. The Load shedding page passes it the typed limits, the new page the stored ones. Verify: single phase, three phases, each limit, option off, no topic stored at all; "Limit typed but not saved", "Limit saved"; the shedding page tests pass with links to Measurements [L1]
- [x] 3.2 Measurements page, D4: rows, fold, direction, "too old" from the state, notices, warning, save. Verify: the scenarios of "The installer configures measurements" to "Saving MQTT or measurement settings warns…", in both languages; "Topic typed while MQTT is off", "Measurements saved after a damaged record", "Only grid power typed again", "Answer of the save lost", "Ordinary save"; a state that still carries the warning just after a confirmed save does not bring the notice back; INV5 for each measurement [L1]
- [x] 3.3 MQTT page without topics, option and readings; links both ways; Settings entry and icon; text of the warning `mqtt_config_unreadable`. Verify: "Open MQTT", "Open Measurements", "Base topic refused", "Values elsewhere", "Connection saved after a damaged record", "No topic stored", "One topic stored", and no sentence when that read fails; "Nova reconnects" only with MQTT on; no link while an edit is unsaved; no unused text key left [L1]
- [x] 3.4 Fixtures and browser tests: both pages at 360x640 in French with every row unfolded, and keyboard access to the fold. Verify: e2e and axe pass; UI total at most 101,500 B, recorded in D6 [L1]
- [x] 3.5 `docs/mqtt-meter-recipe.md`: the field table (row names), section 4 split in "Connect" and "Choose the measurements", sections 5 to 7. `docs/load-shedding.md`: the two places that name Settings, MQTT (lines 36 and 71), and line 33, where a save of the measurements also causes the wait. The details the rows leave out: kW and W, the voltage used by the power limit, and why the received limit must be sent retained (forgotten at each save and restart; accepted with "Use retained values" off). Both guides give the order MQTT, Measurements, Load shedding, and why: load shedding saved first pauses the charge or drops it to 6 A until its values arrive. Verify: every label matches the UI, no text sends a reader to MQTT for a topic
- [x] 3.6 `firmware/esp32/README.md` (route list, six topics) and `tests/l2/README.md`. Verify: no text says that readings come from `installer/mqtt`
- [x] 3.7 Readability review of 3.2, 3.3 and 3.5 by a fresh agent briefed as a non-technical reader, the direction sentences above all, and code review by a read-only `web-ui-dev`. Verify: findings fixed (2026-12-23: findings folded, mutations of the code review now caught)

## 4. Integration checks (`rust-dev`)

- [x] 4.1 `mqtt_support.py`: broker and topics in two PUTs, readings from the new resource, wait for the session of the last PUT. `test_mqtt*.py`, `test_shedding.py`, `test_events_chain.py`, `test_web_ui_api.py` and `test_energy_meter.py` follow. Verify: they pass with their assertions on behaviour unchanged; six distinct values arrive under the right names (INV2) [L2]
- [x] 4.2 New: load shedding on, a charge running, then a save on each page, with fallback `stop` and with `min`, retained values off. Then a received limit of 4000 W under a configured 9000 W, once live and once retained. Verify: readings empty at the 200; the cap does not rise above the one in force (`stop`: 0 A, `min`: 6 A at most) until two new readings; the retained limit applies again after the save, the live one only once it is sent again; the charge comes back after two new readings, the other part is unchanged after a restart (INV1, INV4) [L2]
- [x] 4.3 `safety-reviewer` on the whole diff. Verify: gate passed. 2026-12-23: FIX, two texts and two tests, no unsafe path found; folded: `factor` on the grid power only in recipe A, usual voltage in the row, effect of a voltage too high, value refused by load shedding marked, six distinct readings and warning during the fallback tested

## 5. L3 on the test charger (owner)

- [x] 5.1 Update 192.168.1.147 by OTA with its topics stored. Verify: the Measurements page shows the same topics and live values, load shedding stays set, no warning [L3]. 2026-12-23, build cdff0f7: topics, connection, load shedding and limits identical before and after (read over the API), live values of power, current, voltage and received limit, charge held at 0 A until two new readings then 16 A allowed, no warning; page confirmed by the owner
- [x] 5.2 The owner compares the direction sentence with the meter, and reads both pages in French. Verify: approval recorded here [L3]. 2026-12-23: the owner confirms the direction and the value against the meter. The French field texts are replaced by the short lines of `m2-online-help`, approved word for word the same day; they are read on the unit with that change (its task 4.1)

## Workflow follow-up

- Archive with `README.md`: features, image size, roadmap line if one names the MQTT page.
- Rebase `m2-solar-divert` (its task 0.4): D8 and task 4.1 on D1, the web-ui delta "Settings are split into sections", names `battery_power` and `solar_power`.
