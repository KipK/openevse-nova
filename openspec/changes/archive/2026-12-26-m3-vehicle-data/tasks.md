# Tasks

Starts once `m3-mqtt-discovery` and `evolve-nvs-config` are merged into `main`. One agent builds at a time. Each test has the name of its scenario; default test sizes. One code review per group; one safety review for groups 1 and 2 together. Group 5 needs no cargo build until 5.5: after 0.4 it can run beside groups 2 and 3.

## 0. Before the code

- [x] 0.1 Fresh `architect`, then `safety-reviewer`, on `design.md` and the specs. Verify: every blocking finding is resolved in the artifacts.
- [x] 0.2 On the merged tree: compare the facts F1 to F14 with the code and correct the design; note the size of `release esp32`, the static memory and the main stack margin of `test esp32`. Verify: the numbers are in the design, and the budgets still hold.
- [x] 0.3 The gate: `firmware/esp32/build.sh` (value and comments), the step names of `firmware.yml` and `nightly.yml`, `AGENTS.md`, `firmware/esp32/README.md`: 1,422,864 B, 150,000 B for TLS. Verify: `git grep` finds the old gate only in archives and dated documents; `check-guard.sh` still refuses an oversized image.
- [x] 0.4 `api/openapi.yaml`, before any code: `vehicle` and the new limits in the state, the command, `installer/vehicle` with its 409, 422 and 503 answers, the new codes. Verify: `api/check.py` passes, examples included; `api_version` unchanged.

## 1. Domain [L1], `senior-dev`

- [x] 1.1 Four quantities, `configured` as `u16`, `TOPIC_COUNT` at 8, the range unit in the hand-off, `rev` and `meter_rev` (D1). Verify: the tests of shedding, solar and voltage keep the same assertions; with any vehicle reading present, or a vehicle store in the middle, their result is the same as without (I8); an old write and an old command are dropped after either store.
- [x] 1.2 `charger/vehicle.rs`: availability, 24 h, remaining time (D2); the plug-in, `live` and `known`, the start of the charge (D3). Verify: every scenario of `vehicle-data` that needs no firmware, at 86400 and 86401 s, with a clock near its maximum; a message at the turn of the plug-in, one before and one after it.
- [x] 1.3 The new `LimitValue` kinds, bounds, refusal without a value, reached by D3, a reached limit asked again, "set with a car connected" (D4). Verify: every scenario of `session-limits` in the delta, I3, I4 and I9, a start with the car connected included.
- [x] 1.4 Property tests, default size, in the style of `charger_session_limit_properties.rs`. Operations: live, retained, repeated, unreadable and out-of-range messages, plug and unplug, limits, the same limit repeated, resume, Off, Boost, restart, session cut and back with its retained replay, vehicle store, unit change, link cut, a jump over 24 h, meter readings with shedding and solar on. Oracles:
  - an independent model of "reached", made only from the messages, the plug-ins, the stores and the commands, compared at every turn (I2, I9);
  - a twin charger with the same inputs, without vehicle messages or vehicle limits. Until the first time a limit is reached: same frames, permitted current no higher, closed gates a superset (I1);
  - while a limit is reached: its gate is closed, a pause is requested, no `$FE` and no `$SB`, and every cap that does not depend on the current drawn is no higher than the twin's.

  Verify: minimum counts as in `Met`: limits reached by each kind, repeats ignored, reached limits asked again, values kept through a reconnection, limits ended after a restart, unit changes under a limit.

## 2. Storage [L1], `rust-dev`

- [x] 2.1 `config`: the `Vehicle` record; entry 1 of the user record, with its "if dropped" text. Verify: round trip at the largest size of both; arbitrary bytes with a valid CRC; an entry with a target out of range makes the record unreadable; both limits valid, the fixed one wins; an image without the entry drops it.
- [x] 2.2 `nvs-map`: key 8, its map code, the shift of `Keys`, the limits per kind, nothing of the kind before the mark (I6). Verify: the existing power-cut and rollback tests extended to the kind; the assertion on the page.
- [x] 2.3 `manager.rs`: one job slot for both records, checks in both directions (I5), reset order. Verify: every scenario of `config`; the two stores at once in both orders; a factory reset with a vehicle store waiting, then with one being written.
- [x] 2.4 `nova-nvs` provisions and inspects the record. Verify: provision then inspect, no topic printed.
- [x] 2.5 Code review of each group by an agent that did not write it, then `safety-reviewer` on groups 1 and 2. Verify: findings fixed or answered.

## 3. API and MQTT [L1], `rust-dev`

- [x] 3.1 `vehicle` and the new limits in the state, `STATE_BUF`, the digest of the stream. Verify: the scenarios of the state; the widest document fits; an age or a remaining time that only elapses sends nothing.
- [x] 3.2 The session limit command and its refusals. Verify: the scenarios of `local-api` on the command.
- [x] 3.3 `installer/vehicle`, raw body in `Call`. Verify: its scenarios, the refused topics included; the widest document fits the reply buffer; no topic without a session.
- [x] 3.4 Vehicle messages in `dispatch`, six topics, two commands, six entities, `api/mqtt.md`. Verify: the scenarios of `vehicle-data` on retained messages, of `mqtt`, `mqtt-control` and `home-assistant-discovery`; `mqtt.md` equals the tables; each announcement fits its bound; I7. The entity names are those of the guides: Vehicle battery, Vehicle range, Vehicle charge time left, Vehicle charge limit, Session battery limit, Session range limit. The parser accepts the payloads of the guides (`62`, `312.5`, `5400`, `90`), which closes 5.4.

## 4. Firmware, `esp-firmware-dev`

- [x] 4.1 Wire the record, both callers of `configured_bits`, the store and its two revisions, the optional subscriptions one at a time (D1), the hand-off to core 1, the route, the state. `MAIN_BYTES` pays for the static memory. Verify: `release esp32` and `test esp32s3` build under the gate; size, static memory and main stack margin within the budgets.
- [x] 4.2 [L2] `test_vehicle.py`, one run on `esp32s3`:
  - topics stored over HTTP with load shedding on: its inputs stay live;
  - a live value in the state and on the published topic; the announcements after a change of unit;
  - a limit of 80 % reached by a message, with one `$FS`; the same limit sent again over MQTT leaves the charge paused; a restart keeps it reached;
  - a retained value that does not stop; a command refused without a value;
  - with the broker stub, a vehicle topic refused, then one without an answer: the session stays, shedding inputs live, the topic named in `installer/vehicle` (I10).

  In the same session, the existing test of an upload beside two streams, with four vehicle topics of 52 bytes set. Verify: all pass, the free heap stays above its floor.

## 5. Web page and guides, `web-ui-dev`

- [x] 5.1 The Vehicle section, texts in English and French, help topic in both languages. Verify: its scenarios [L1]; `tools/ui-size.sh` in the report.
- [x] 5.2 The limit window, and `confirms` for a reached limit asked again. Verify: its scenarios [L1], at 360×640 in French.
- [x] 5.3 The Charge screen, the details, the banner. Verify: its scenarios [L1]; the test that the screen never scrolls, with a vehicle limit and every warning, and with the line "waits for a new value".
- [x] 5.4 Guides, English and French, and help. Verify: links checked, "firmware" in French, the example payloads accepted by the parser in an L1 test.
  - `vehicle.md`: what it is for, the four topics; an automation that triggers on a change, skips `unavailable` and `unknown`, sends a raw number with `retain: true`; hours to seconds; one car per charger; when a limit does not stop, or stops late; after a resume, the same automation stops the charge again; access rules of the broker; a message too long with MQTT 3.1.1.
  - Short additions to the user, Home Assistant and troubleshooting guides.
  - The help text `session_limit`, title included: a state of charge or a range too, which do not count from a moment.
- [x] 5.5 Integration: `tools/check.sh` once before the merge; the final sizes in the design. Verify: exit 0.

## 6. With the owner [L3]

On the test charger, whose storage has been converted (`evolve-nvs-config` D6), and the owner's Home Assistant, which only the owner changes. No car is needed.

- [x] 6.1 The owner sends test values from Home Assistant. Pass: they appear on the page within 5 s, the entities appear in the device with their units, `session_limit_soc` can be moved, and the range follows a change of unit.
  Owner, 2026-12-26, build 252d268, Home Assistant 2026.12.3: values appear, entities right, session limits can be moved. The range follows the change of unit.
- [x] 6.2 The owner sends `unavailable`. Pass: the battery choice leaves the limit window, and no warning appears.

## Workflow follow-up

- Checks with a real car go to `v1-real-charger-validation`: a charge stopped at a state of charge, a night with the car asleep, a source cut during a charge.
- Archive after `m3-mqtt-discovery` and `evolve-nvs-config`, with `README.md` in the same commit (image size, features, roadmap).
- At the archive, the Purpose of `session-limits` becomes: "Defines the session limit: a charging time, an energy, a state of charge or a range at which Nova pauses the current charge, how it is reached, what ends it, and what remains of it after a restart. It is a convenience, not a protection."
