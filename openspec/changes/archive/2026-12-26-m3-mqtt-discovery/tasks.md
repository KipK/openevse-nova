# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. One agent that builds at a time. Random tests at their default size. One code review per group, by an agent that did not write it.

## 0. Gates and probes (before any code)

- [x] 0.1 Probe the flash and RAM cost on a throwaway branch (`esp-firmware-dev`): the two tables of D2 with ten entities of each component, the pass, `set/+` with three commands. Verify: `release esp32` size, statics, session future and `test_stream_heap.py` figures extrapolated in D8; above a bound: stop, ask the owner [L1 size, L2]
- [x] 0.2 Settle A11, A12 and A14 from the source and documentation of Home Assistant, with no local instance (owner, 2026-12-25). Verify: design.md
- [x] 0.3 Design review by a fresh `architect`. Verify: findings folded or answered
- [x] 0.4 Safety review by `safety-reviewer`: D4, D5 "Session order", failure modes, INV1 to INV3, INV6. Verify: findings folded or answered
- [x] 0.5 The owner agrees to the proposal and to the list of entities. Verify: recorded in design.md

## 1. Settings (`rust-dev`)

- [x] 1.1 Record v5, always written, `MqttSettings::newest_version` removed, base topic `homeassistant` or ending in `/set` refused at the store (D7); `nova-nvs` reads and writes the options. Verify: the scenarios of "The MQTT record holds the Home Assistant and command options", "An update keeps the MQTT settings", "The solar topics are stored in the MQTT record", "MQTT texts that do not fit together are refused as such", "The base topic stays out of the topics of others"; golden v1 to v4 records still read, a golden v5, arbitrary bytes [L1]
- [x] 1.2 `openapi.yaml` first, then `home_assistant` and `accept_commands` in the installer MQTT resource, and `commands_refused` in its status. Verify: the scenarios of "Omitted MQTT options keep their stored value" and "MQTT status tells when commands are refused by the broker", examples validate, `api_version` unchanged [L1]
- [x] 1.3 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 2. Published state (`rust-dev`, glue `esp-firmware-dev`)

- [x] 2.1 Topic table (47 rows of D3), observation and scheduler with 8 B per topic (D2). Verify: the scenarios of "Nova publishes its state at a bounded rate", "Topics of the charge", "Topics of the limits and modes", "Topics of the options", "The schedule slots are published as one line", "Payload formats of the state", "Durations do not flood the broker" [L1]
- [x] 2.2 `api/mqtt.md`, part "Topics", and the test that compares it with the table (D3). Verify: the test fails when a topic is added to one side only [L1]
- [x] 2.3 Firmware glue: the observation from the same sources as the state document, the Wi-Fi signal included; received messages read first, one publish at a time, `online` after the first round of values (D5). Verify: a new `tests/l2/test_mqtt_state.py` (charge, pause, link cut: `None`; "State changed during a cut"; meter values every 100 ms that carry their send time: none older than 2 s at its decoding while all the values go out, with a broker that acknowledges slowly too; the time of one publish, noted in design.md A23), `test_mqtt.py` adapted [L2]
- [x] 2.4 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 3. Commands (`senior-dev`)

- [x] 3.1 `api::mqtt::command`: the admission of D4 with `Admitted`, parser, zero rules, rate bounds, refusal payload. Verify: INV1, INV2, INV3 and INV6 on arbitrary sequences of messages, stores and times; arbitrary bytes; the scenarios of `mqtt-control` that need no firmware, and these [L1]:
  - "Factory reset under way", "Control loop silent": on `Slots`, with the refusal published;
  - "Automation that moves the limit": the parsed commands and those of HTTP through `ConfigManager` on a simulated clock, same number of writes;
  - "Accepted command", "Two limits in a row": the scheduler on a simulated clock
- [x] 3.2 Session loop: optional subscriptions that may be refused, `command_path::submit` with the revision read again (INV6), one receive handler, `command_refused`; `SLOTS` 5, the channel sized from it, `KEPT_PUTS` 4. `commands_refused` is cleared at each new session, and `last_error` is `refused` while it is true. Never two refusals in a row while a value is due. Verify: `tests/l2/test_mqtt_commands.py` with "Mode", "Current limit", "Boost until unplugged", "Resume too soon", "Two commands together", "Old resume kept by the broker", "Option off", "Accepted command", and [L2]:
  - "Option turned off": commands sent without a pause while the option is stored off, repeated 20 times; none sent after the answer to the PUT acts;
  - "Command topic refused", "Start topic refused", "Command during the connection": a broker stub that answers 0x87 (MQTT 5) or 0x80 (3.1.1), or holds back a SUBACK; Mosquitto with an access file never refuses a SUBSCRIBE;
  - five commands at once, four over HTTP and one over MQTT: none answered busy
- [x] 3.3 `mqtt_never_acts.rs` rewritten: only the command module names a `Command`, only `command_path::submit` leaves `mqtt.rs`, the measurement dispatch stays as strict as today. Verify: it fails on a queue call planted in `dispatch.rs`, on a second path planted in `mqtt.rs`, on a submit that skips `Admitted`, and on an `.await` planted between the admission and `submit` [L1]
- [x] 3.4 "Flood of commands during a charge". Verify: a case in `test_mqtt_flood.py`, run by hand; figures in design.md, the time of `submit` (D4) and the greatest age of a meter value at its decoding included [L2] Done as a 60 s trial; the 300 s of the scenario are run once by hand before the first release.
- [x] 3.5 `api/mqtt.md`, part "Commands", compared with the table like 2.2. Verify: the test [L1]
- [x] 3.6 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group. Verify: findings fixed or answered

## 4. Home Assistant (`rust-dev`, glue `esp-firmware-dev`)

- [x] 4.1 Entity table (56 rows of D3) and rendering straight into the arena (D1, D2). Verify: the scenarios of "Every entity has a fixed identifier", "Names are in English", "All entities belong to one device" (two MAC addresses share no unique id and no topic; the availability topic, manufacturer and model are in every row), the six requirements on entities, actions and ranges; the exact text of each conversion, its `None` guard included; INV4, INV5; for every row, the bound of D8 and a discovery topic that is not cut [L1]
- [x] 4.2 Pass, triggers, removal (D5, D6). Verify: the scenarios of "Announcements follow the settings" and "Entities that no longer apply are removed", and "Installer maximum raised", on a simulated clock; INV7 [L1]
- [x] 4.3 Firmware glue. Verify: `tests/l2/test_mqtt_discovery.py` with "Option turned on", "Option turned off", "Installer maximum changed", "Reconnection with load shedding on", "Charger without power"; a pass on a broker that sends nothing ends within 30 s; sizes against D8 [L2]
- [x] 4.4 `api/mqtt.md`, part "Entities", with the lookup for a card and the reserved keys. Verify: the comparison test [L1]
- [x] 4.5 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 5. Web UI and guides (`web-ui-dev`)

- [x] 5.1 The two checkboxes, sent only when the user changed them (a page left open must not turn commands on again; test in `web-ui/test/mqtt.test.ts`), the warning, the text of `commands_refused`, the last error `refused`, and the reason of a refused base topic (not `homeassistant`, not ending in `/set`). Verify: the scenarios of `web-ui`, English and French; `tools/ui-size.sh origin/main` reported [L1]
- [x] 5.2 A guide `home-assistant.md` in English and French, for non-technicians: turn it on, what appears, an example of automation, the topics to allow on a broker with access rules, what changes when commands are turned on or off (R6), the effect of a change of option on load shedding, a lost command, repeated session limits and permanent mode switching (failure modes, R8, R9), how to remove everything. Help text of the MQTT section. Verify: the help check passes; the French says "firmware"
- [x] 5.3 Code review by a fresh `web-ui-dev`, once group 4 is in, so that the guide is compared with the code. Verify: findings fixed or answered

## 6. Integration

- [x] 6.1 `tools/check.sh` on the merged tree. Verify: it passes [L1, L2]
- [x] 6.2 Heap with MQTT connected and both options on, 2 event streams and an upload (`test_stream_heap.py`, `test_mqtt_yield.py`). Verify: the upload is admitted; figures in D8 [L2]

## 7. Hardware [L3], owner

- [x] 7.1 On the test charger, with the owner's agreement: update with the options off. Verify: the meter values still arrive, nothing new in Home Assistant [L3]
  Agent run of 2026-12-26 with the owner's agreement, build 29faabe (with the vehicle data): options off, meter values live, load shedding active, energy total and settings equal. Owner, 2026-12-26: with the option off, no Nova device in Home Assistant.
- [x] 7.2 The owner turns on "Home Assistant", then "Accept commands". Verify: one device, every entity with a value or unknown, no error about Nova in the log of Home Assistant, whose version is noted in design.md; a setting that was a sensor becomes a number or a select under the same key; the lookup of D3 with an account that is not an administrator; pause, resume, mode, current limit, temporary limit, Boost and session limit work from Home Assistant; with the link to the controller down, current and power read unknown [L3]
  Owner, 2026-12-26, build 252d268, Home Assistant 2026.12.3: the device is back with one Charge enabled switch and without the two old buttons; off works, on is refused before 60 s and accepted after; the vehicle values are right; nothing about Nova in the log. Then mode, current limit, Boost and session limits from Home Assistant: all right. Then the temporary limit with the text entity: right too. By the owner's decision of the same day, two points are not checked on hardware: the link down is taken from L2 (`test_scenario_stale_snapshot`, L1 `scenario_controller_link_lost`), and the lookup with an account that is not an administrator goes to the change of the Lovelace card, its only user.
- [x] 7.3 Restart of Home Assistant, power cut of the charger, both options off again. Verify: values back within 30 s, entities unavailable then back, the device gone at the end [L3]
  Owner, 2026-12-26, build 252d268: Home Assistant restarted, values back within 30 s; power cut, entities unavailable then back. Both options off at the end: the device is gone.

## Workflow follow-up

- Archive with `README.md`: tick the MQTT discovery line of the roadmap, image size, features.
- Plan, M3 item 2: it still asks for one discovery message for the device; this change publishes one per entity (D1).
- `openspec/specs/mqtt/spec.md`, Purpose: it still says "a minimal state" and knows no commands; correct it when the deltas are merged.
