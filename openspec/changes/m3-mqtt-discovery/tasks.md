# Tasks

Levels: [L1] host, [L2] esp-emu, [L3] hardware (owner only; agents never tick them). Tests are named after their scenario. One agent that builds at a time. Random tests at their default size. One code review per group, by an agent that did not write it.

## 0. Gates and probes (before any code)

- [ ] 0.1 Probe the flash and RAM cost on a throwaway branch (`esp-firmware-dev`): the two tables of D2 with ten entities of each component, the pass, `set/+` with three commands. Verify: `release esp32` size, statics, session future and `test_stream_heap.py` figures extrapolated in D8; above a bound: stop, ask the owner [L1 size, L2]
- [ ] 0.2 Probe Home Assistant in a local container with Mosquitto, never the owner's: one hand-written announcement per component, `None` on a select (A11), the empty message, a sensor replaced by a number with the same key, the lookup of D3 with a non-administrator account. Verify: A11, A12 and A14 completed in design.md; Home Assistant version noted
- [ ] 0.3 Design review by a fresh `architect`. Verify: findings folded or answered
- [ ] 0.4 Safety review by `safety-reviewer`: D4, failure modes, INV1 to INV3. Verify: findings folded or answered
- [x] 0.5 The owner agrees to the proposal and to the list of entities. Verify: recorded in design.md

## 1. Settings (`rust-dev`)

- [ ] 1.1 Record v5, always written, `newest_version` removed (D7); `nova-nvs` reads and writes the options. Verify: the scenarios of "The MQTT record holds the Home Assistant and command options", "An update keeps the MQTT settings", "The solar topics are stored in the MQTT record", "MQTT texts that do not fit together are refused as such"; golden v1 to v4 records still read, a golden v5, arbitrary bytes [L1]
- [ ] 1.2 `openapi.yaml` first, then `home_assistant` and `accept_commands` in the installer MQTT resource. Verify: the scenarios of "Omitted MQTT options keep their stored value", examples validate, `api_version` unchanged [L1]
- [ ] 1.3 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 2. Published state (`rust-dev`, glue `esp-firmware-dev`)

- [ ] 2.1 Topic table, observation and scheduler with 8 B per topic (D2). Verify: the scenarios of "Nova publishes its state at a bounded rate", "Topics of the charge", "Topics of the limits and modes", "Topics of the options", "Payload formats of the state", "Durations do not flood the broker" [L1]
- [ ] 2.2 `api/mqtt.md`, part "Topics", and the test that compares it with the table (D3). Verify: the test fails when a topic is added to one side only [L1]
- [ ] 2.3 Firmware glue: the observation from the same sources as the state document, the Wi-Fi signal included. Verify: a new `tests/l2/test_mqtt_state.py` (charge, pause, link cut: `None`), `test_mqtt.py` adapted [L2]
- [ ] 2.4 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 3. Commands (`senior-dev`)

- [ ] 3.1 `api::mqtt::command`: parser, zero rules, rate bound, refusal payload. Verify: the scenarios of `mqtt-control` that need no firmware; INV1, INV2, INV3; arbitrary bytes [L1]
- [ ] 3.2 Session loop: `set/+`, `command_path::submit`, `command_refused`; `SLOTS` 5. Verify: `tests/l2/test_mqtt_commands.py` with "Mode", "Current limit", "Boost until unplugged", "Resume too soon", "Two commands together", "Old resume kept by the broker", "Option off", "Factory reset under way" [L2]
- [ ] 3.3 `mqtt_never_acts.rs` rewritten: only the command module names a `Command`, only `command_path::submit` leaves `mqtt.rs`, the measurement dispatch stays as strict as today. Verify: it fails on a queue call planted in `dispatch.rs`, and on a second path planted in `mqtt.rs` [L1]
- [ ] 3.4 "Flood of commands during a charge". Verify: a case in `test_mqtt_flood.py`, run by hand, figures in design.md [L2]
- [ ] 3.5 `api/mqtt.md`, part "Commands", compared with the table like 2.2. Verify: the test [L1]
- [ ] 3.6 Code review by a read-only `senior-dev`, and `safety-reviewer` on the group. Verify: findings fixed or answered

## 4. Home Assistant (`rust-dev`, glue `esp-firmware-dev`)

- [ ] 4.1 Entity table and rendering straight into the arena (D1, D2). Verify: the scenarios of "Every entity has a fixed identifier", "Names are in English", the four requirements on entities; INV4, INV5; the bound of D8 for every row [L1]
- [ ] 4.2 Pass, triggers, removal (D5, D6). Verify: the scenarios of "Announcements follow the settings" and "Entities that no longer apply are removed", on a simulated clock [L1]
- [ ] 4.3 Firmware glue. Verify: `tests/l2/test_mqtt_discovery.py` with "Option turned on", "Option turned off", "Installer maximum changed", "Reconnection with load shedding on"; sizes against D8 [L2]
- [ ] 4.4 `api/mqtt.md`, part "Entities", with the lookup for a card and the reserved keys. Verify: the comparison test [L1]
- [ ] 4.5 Run the emulated charger against the container of 0.2 (`tools/`, by hand, not in CI). Verify: one device, every entity with a value, each action works, a restart of Home Assistant, no error in its log about Nova; version and result in design.md [L2]
- [ ] 4.6 Code review by a read-only `rust-dev`. Verify: findings fixed or answered

## 5. Web UI and guides (`web-ui-dev`)

- [ ] 5.1 The two checkboxes and the warning. Verify: the scenarios of `web-ui`, English and French; `tools/ui-size.sh origin/main` reported [L1]
- [ ] 5.2 A guide `home-assistant.md` in English and French, for non-technicians: turn it on, what appears, an example of automation, the topics to allow on a broker with access rules, how to remove everything. Help text of the MQTT section. Verify: the help check passes; the French says "firmware"
- [ ] 5.3 Code review by a fresh `web-ui-dev`. Verify: findings fixed or answered

## 6. Integration

- [ ] 6.1 `tools/check.sh` on the merged tree. Verify: it passes [L1, L2]
- [ ] 6.2 Heap with MQTT connected and both options on, 2 event streams and an upload (`test_stream_heap.py`, `test_mqtt_yield.py`). Verify: the upload is admitted; figures in D8 [L2]

## 7. Hardware [L3], owner

- [ ] 7.1 On the test charger, with the owner's agreement: update with the options off. Verify: the meter values still arrive, nothing new in Home Assistant [L3]
- [ ] 7.2 The owner turns on "Home Assistant", then "Accept commands". Verify: the device and its entities appear with their values; pause, resume, mode, current limit, Boost and session limit work from Home Assistant [L3]
- [ ] 7.3 Restart of Home Assistant, power cut of the charger, both options off again. Verify: values back within 30 s, entities unavailable then back, the device gone at the end [L3]

## Workflow follow-up

- Archive with `README.md`: tick the MQTT discovery line of the roadmap, image size, features.
