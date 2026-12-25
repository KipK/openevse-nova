# Tasks

Starts once `m3-mqtt-discovery` and `evolve-nvs-config` are merged into `main`. One agent builds at a time. Each test has the name of its scenario; default test sizes. One code review per group, and `safety-reviewer` for groups 1 and 2. Order: 0, 1, 2, 3, 4, 5.

## 0. Before the code

- [ ] 0.1 Fresh `architect`, then `safety-reviewer`, on `design.md` and the specs. Verify: every blocking finding is resolved in the artifacts.
- [ ] 0.2 On the merged tree: compare the facts F1 to F14 with the code and correct the design; note the size of `release esp32`, the static memory and the main stack margin of `test esp32`. Verify: the numbers are in the design, and the budgets still hold.
- [ ] 0.3 The gate: `firmware/esp32/build.sh` (value and comments), the step names of `firmware.yml` and `nightly.yml`, `AGENTS.md`, `firmware/esp32/README.md`: 1,422,864 B, 150,000 B for TLS. Verify: `git grep` finds the old gate only in archives and dated documents; `check-guard.sh` still refuses an oversized image.

## 1. Domain [L1], `senior-dev`

- [ ] 1.1 Four quantities, `configured` as `u16`, the range unit in the hand-off (D1). Verify: the tests of shedding and solar pass unchanged; their result is the same with any vehicle reading present.
- [ ] 1.2 `charger/vehicle.rs`: availability, 24 h, remaining time (D2); time of the plug-in and of the start of the charge. Verify: every scenario of `vehicle-data`, at 86400 and 86401 s.
- [ ] 1.3 The new `LimitValue` kinds, bounds, refusal without a value, reached by D3. Verify: every scenario of the two added requirements of `session-limits` (I2, I3, I4), a restart with the car connected included.
- [ ] 1.4 Property test, default size: any order of vehicle messages, plug-ins, limits, resumes and restarts. Verify: I1 and I2, against a charger that receives no vehicle value until the limit is reached.

## 2. Storage [L1], `rust-dev`

- [ ] 2.1 `config`: the `Vehicle` record; entry 1 of the user record. Verify: round trip at the largest size of both, arbitrary bytes with a valid CRC, an entry with a target out of range, both limits present, an image without the entry.
- [ ] 2.2 `nvs-map`: key 8, its map code, `Keys` as `u16`, the limits per kind, nothing of the kind before the mark (I6). Verify: the existing power-cut and rollback tests extended to the kind; the assertion on the page.
- [ ] 2.3 `manager.rs`: one job slot for both records, checks in both directions (I5), reset order. Verify: every scenario of `config`; the two stores at once in both orders.
- [ ] 2.4 `nova-nvs` provisions and inspects the record. Verify: provision then inspect, no topic printed.

## 3. API and MQTT [L1], `rust-dev`

- [ ] 3.1 `vehicle` and the new limits in the state, `STATE_BUF`, the digest of the stream, `openapi.yaml`. Verify: the scenarios of the state; the widest document fits; an age alone sends nothing.
- [ ] 3.2 The session limit command and its refusals. Verify: the scenarios of "Session limit commands".
- [ ] 3.3 `installer/vehicle`, raw body in `Call`. Verify: its scenarios; the widest document fits the reply buffer; no topic without a session.
- [ ] 3.4 Vehicle messages in `dispatch`, six topics, two commands, six entities, `api/mqtt.md`. Verify: the scenarios of `vehicle-data` on retained messages, of `mqtt`, `mqtt-control` and `home-assistant-discovery`; `mqtt.md` equals the tables; each announcement fits its bound; I7.

## 4. Firmware, `esp-firmware-dev`

- [ ] 4.1 Wire the record, the subscriptions, the hand-off to core 1, the route, the state. `MAIN_BYTES` pays for the static memory. Verify: `release esp32` and `test esp32s3` build under the gate; size, static memory and main stack margin within the budgets.
- [ ] 4.2 [L2] `test_vehicle.py`, one short run: topics stored over HTTP, a live value in the state and on the published topic, a limit of 80 % reached by a message with one `$FS`, a retained value that does not stop, a source that goes silent while the charge goes on, a command refused without a value, the announcements after a change of unit, a restart with the limit reached. Verify: the file passes on `esp32s3`.
- [ ] 4.3 [L2] An upload beside two streams with vehicle topics set, by the existing test. Verify: it passes, and the free heap stays above its floor.

## 5. Web page and guides, `web-ui-dev`

- [ ] 5.1 The Vehicle section, texts in English and French, help topic in both languages. Verify: its scenarios [L1]; `tools/ui-size.sh` in the report.
- [ ] 5.2 The limit window. Verify: its scenarios [L1], at 360×640 in French.
- [ ] 5.3 The Charge screen, the details, the banner. Verify: its scenarios [L1]; the test that the screen never scrolls, with a vehicle limit and every warning.
- [ ] 5.4 Guides, English and French: `vehicle.md` (what it is for, the four topics, an automation that sends a raw number, hours to seconds, one car per charger, when a limit does not stop, access rules of the broker), and short additions to the user, Home Assistant and troubleshooting guides. Verify: links checked, "firmware" in French, the example payloads accepted by the parser in an L1 test.
- [ ] 5.5 Integration: `tools/check.sh` once before the merge; the final sizes in the design. Verify: exit 0.

## 6. With the owner [L3]

On the test charger and the owner's Home Assistant, which only the owner changes. No car is needed.

- [ ] 6.1 The owner sends test values from Home Assistant. Pass: they appear on the page within 5 s, the entities appear in the device with their units, `session_limit_soc` can be moved, and the range follows a change of unit.
- [ ] 6.2 The owner sends `unavailable`. Pass: the battery choice leaves the limit window, and no warning appears.

## Workflow follow-up

- Checks with a real car go to `v1-real-charger-validation`: a charge stopped at a state of charge, a night with the car asleep, a source cut during a charge.
- Archive after `m3-mqtt-discovery` and `evolve-nvs-config`, with `README.md` in the same commit (image size, features, roadmap).
