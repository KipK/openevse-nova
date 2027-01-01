# Tasks

`m5-round-figures` and `m5-manual-start` are merged. On the path of the charging current: groups 2 and 3 get a safety review as well as a code review. S1 to S10 are the invariants of the design.

## 0. Probes and reviews

- [x] 0.1 [L1] Web UI size: prototype the row, the hint per source, the delay slider, the reason and the cuts of D9 in both languages on the merged tree, build the real package and compare with `tools/ui-size.sh`. Check: the package fits under the unchanged limit, or D9 lists more cuts. Done 2026-12-31 on `a04e1d09`: 117 B free before, 115 B after, figures and texts in D9. The two texts of the delay were changed afterwards; 5.4 measures again.
- [x] 0.2 [L1] Record 0x82: with a throwaway test, encode the longest texts and nine topics. Check what the signal adds to 0x81 (3 B, so a record already full refuses it), that 0x80 and 0x81 fixtures still read, and that the image before this change treats 0x82 as unreadable. Write the lengths in D6.
- [x] 0.3 Read F23, F24 and F27 again on the merged tree and correct the facts table. Done 2026-12-31: table on `a04e1d09`.
- [x] 0.4 Review of the design and the deltas. First pass done 2026-12-30 (2 high, 7 medium and 4 low findings folded in); step 2 changed afterwards by the owner's decision of the same day (6 A with live readings), so D3, S3 and S10 need a fresh look. Second pass against the probe results. Check: no high finding open, `openspec validate m5-overrun-signal --strict` passes. Done 2026-12-31: the pause with the fallback `stop`, S3, the wait, the banner before a start and the facts table corrected.
- [x] 0.5 `safety-reviewer` reviews D2 to D4, the failure-mode table and S1 to S10. Check: no blocking finding open before group 2. Done: 11 findings, all folded in; the code of groups 2 and 3 has its own safety review.

## 1. Storage

- [x] 1.1 [L1] `config`: record version 0x82 with the HTTP choice, the topic and the delay. Check: round trips, old fixtures read with the defaults, 0x80 and 0x81 written while the signal is not used, exact 560 B fit and one byte more, bad delay, truncated and excess bytes, `safety_records_have_only_the_allowed_entries` unchanged.
- [x] 1.2 [L1] `config`: validation and store of the topic and the delay. Check: 10 and 60 accepted, 9 and 61 refused with the bounds; a topic and the HTTP choice both set refused (`check_http_inputs` covers only the 8 bits of the present mask, so the new byte has its own check), in a submission and in a stored record; refused before the image mark, a power cut at each write reads the old or the new record, an update writes nothing.

## 2. The two steps in `evse-core`

- [x] 2.1 [L1] `Quantity::GridOverrun`, its on/off parser, and the masks. Check: the table of payloads of the `mqtt` delta, a fuzz-style property on 0 to 1024 bytes, unchanged order and results of the other quantities.
- [x] 2.2 [L1] `shedding/overrun.rs`: when the signal is on. Check: live message, repeat, off, error, null, revision change, 900 s to the millisecond, signal already on when shedding is enabled (S6, S8).
- [x] 2.3 [L1] The two steps and the ceiling in `Shedder`. Check: each scenario of the `load-shedding` delta as a test with its times, D at 10, 15 and 60 s, the first reading over the limit barely above it and 1 s before the end of the delay, a power reading received just before `ON` and seen in the same turn, room and `ON` in the same turn, a restart after a stop with the signal on before and after step 1, and after a later stop without it, `ON` shorter and longer than D during the wait, the longer one with and without live readings, the wait after a pause with the fallback `stop` and the meter back before and after step 2, no rise gathered behind the ceiling during the wait, one restart of the delay only, single and three-phase, both fallbacks, dynamic limit, retained readings, the wait for the rise filter after every pause by the signal, with and without live readings.
- [x] 2.4 [L1] Properties in `tests/shedding_cap_properties.rs`, one run at the default size: S1, S2, S3, S4, S5, S9, S10. Check: each one fails when its rule is removed from the code.
- [x] 2.5 [L1] Scenarios of `Charger` with the plant of `charger_shedding_plant.rs`: pause and resume with dwell and minimum off time, user pause during the signal, Boost, schedule, solar, no wake and no `$FE` during the pause, session kept, charge started while the signal is on, a Start of `m5-manual-start` and a badge during a pause by the signal (accepted, no cap changed, ended after 60 s without a car), a Resume refused during the same without `manual-start`, once the start is given, and in place of a badge. Check: exact list of RAPI commands, and S5 on the same runs.

- [x] 2.6 [L1] Closed loop with the plant: the meter and the signal each late by 4, 8 and 12 s (nine pairs), readings every 3 s and every 30 s, the second at each phase of 1 s, a car that settles in 5 to 7 s, D at 10 and 15 s; an overrun that 6 A ends, one that it does not, and a meter that dies at any moment. Check: S10 with a car that slows within 3 s and a lag of 4 s; for the other pairs, the share of phases in which a late reading pauses a charge that 6 A would have kept, written in D3 (known cost); the first reading over the limit received after the second delay always pauses; with a dead meter the pause comes when the reading is stale; the charge always resumes once the signal is off and readings show room. Any other result reopens the design.
- [x] 2.7 [L1] The repeating cycles with the plant, one hour each, with the default delay and filter: (a) a signal that trips at 6000 W under a power limit of 12000 W with a house of 2000 W; (b) the fallback `min` without readings and a signal that returns at each resume; (c) as (a) with a house of 5500 W and live readings. Check: no relay opening in (a) and in (c), at most 29 closings an hour in (b), the same count noted for a filter of 0 and a delay of 10 s, the figures written in the risks.

## 3. Hand-off and API

- [x] 3.1 [L1] `mqtt/dispatch.rs`: ninth topic, retained messages dropped on it whatever the option, delay in the snapshot. Check: retained `ON` and `OFF` never change it, `grid_readings_built_by_dispatch.rs` and `mqtt_never_acts.rs` still hold and cover it (S6, S7).
- [x] 3.2 [L1] `input_report`: member `grid_overrun`, true, false or null. Check: number and text give 400, wrong source gives 422, a refused report changes nothing, nine members fit, and the same trace over MQTT and HTTP gives the same caps.
- [x] 3.3 [L1] Measurements resource: topic, delay, reading, `http_inputs`. Check: omitted fields kept, empty topic clears, 9 and 61 refused with bounds, revision rule unchanged.
- [x] 3.4 [L1] Reason `overrun_signal`. Check: in `active` while the signal is on, in the fallback `min` only while the signal puts the cap below it, never in the fallback `stop`, on HTTP, the stream and MQTT; `STATE_BUF` and the figures of `ota.rs` unchanged; widest measurements document and longest PUT fit.
- [x] 3.5 [L1] `api/openapi.yaml` and `api/mqtt.md`: fields, payloads, reason, retained rule, 900 s. Check: `api/check.sh`.

## 4. Firmware

- [x] 4.1 [L1] ESP32 glue: the signal topic subscribed among the optional ones, before those of the car, and the delay passed to the charger with the readings. Check: the release image builds, the firmware's own `cargo fmt --check` passes, no `.await` in the hand-off. Done: subscribed first of the optional ones, a refusal records `refused` only.
- [x] 4.2 [L1] Size of `release esp32` before and after, and the stack of the reading path on core 1. Check: under the ceiling, both figures noted here, F30 corrected. Done: `release esp32` 1,402,736 B to 1,407,872 B (+5,136 B, 14,992 B under the gate); `test esp32s3` 1,454,256 B to 1,459,408 B (+5,152 B). Stack on esp-emu (L2, `test esp32s3`, shedding with its meter over MQTT, the signal with both steps after): core 1 high-water 2,848 of 7,936 B before and after; main stack 18,268 to 18,396 B of a room 320 B smaller. `STATE_BUF` 3,436 B and the OTA reserve 45,208 B unchanged.

## 5. Web UI and guides

- [x] 5.1 [L1] Shorten and remove the texts settled in 0.1, both languages, as a commit of its own. Check: UI tests of the pages touched; the scenarios "Base topic refused" and "Paused in the 6 A fallback" of the `web-ui` spec still hold.
- [x] 5.2 [L1] The row on the Measurements page with its source, the hint of that source, Yes or No with age, error text and delay slider. To settle here: a signal source alone must not hide the note of the MQTT page that no measurement is set (`noTopic` in `MqttEditor.svelte`). Check: a test of that case, tests of the scenarios of the `web-ui` delta, a picture on a phone width in both languages.
- [x] 5.3 [L1] The reason in the Load shedding section and in the Charge banner, during a reduction and a pause, in `active` and in the fallback `min`, and with `manual_start` in `closed_gates`: the signal named, no resume promised, Start offered. Check: tests of the scenarios, the texts for the other reasons unchanged.
- [x] 5.4 [L1] Help files in English and French: what the signal does; the delay (15 by default, 10 for more margin on 6 kVA); the car at 6 A after at most 23 s, or 38 s with a late reading (18 and 28 s with 10); at 6 A, a pause only without recent meter values, and then until the signal ends, even if the meter comes back at once; the same limit for the signal and in Nova; the signal sent with every meter message, on and off alike, never by a timer; 15 minutes. Check: the help index test, package size under the limit with the figure noted here. Done: 131,052 B of 131,072 B (+97 B over `main`).
- [x] 5.5 Guides in English and French: `home-meter.md`, `load-shedding.md`. The Home Assistant automation of `home-meter.md` also sends the signal, taken from the same meter message, on and off alike, not retained, with no timer. Over HTTP the signal goes in a request of its own. With two senders the last one wins. Both limits should be the same. What the signal cannot do: replace the meter, or guarantee against a trip. Check: links and examples read back, no contradiction with "Never use a timer that sends the last value again", same content in both languages. Done; the Home Assistant examples use the value of a Linky read by a ZLinky (`status_register_breakout`, `depassement_ref_pow`, name read in zigbee-herdsman-converters) and say how to replace it for another meter.

## 6. On the emulator

Run by hand while no other suite runs on the machine.

- [x] 6.1 [L2] `test_shedding.py`: signal over MQTT with no live reading and the fallback `min` pauses after twice the delay; with a meter that stops, 6 A at the delay and a pause when it is stale (short refresh delay); then off, the wait for the rise filter, resume at 6 A and rise. Check: `$SC`, `$FS` and `$FE` seen by the simulator, each within 2 s of its time. Done, 10 s delay: 6 A at 10.1 s; pause at 20.3 s without a reading, at 25.1 s when stale; off, `$FE` with 6 A after the 35 s filter and the 30 s resume dwell (65.2 s), the rise 40 s after the pause ended (75.6 s).
- [x] 6.2 [L2] A reading over the limit before the delay gives the exact cut, and no fall to 6 A if the signal ends within the delay that follows. A signal that stays on with readings within the limit keeps 6 A for 2 min, and the first reading over the limit then pauses. Check: caps and reason in the state, commands on the wire. Done.
- [x] 6.3 [L2] Failures: retained `ON` at a broker restart ignored with "use retained values" on, Nova restarted while the signal is on, meter lost with the fallback `min` and the wait after the pause, source set to null, a broker that refuses the signal topic only. Check: signal off or kept as the `grid-measurement` delta says, the session and the readings kept in the last case, no flash operation from the signal (S7). Done; the null is the HTTP one, in `test_http_inputs.py`, `unavailable` the MQTT one.
- [x] 6.4 [L2] `test_http_inputs.py`: signal over HTTP with MQTT disabled, and mixed with a reading over MQTT. Check: same times as 6.1. Done: `test_http_inputs.py`, 23 passed.
- [x] 6.5 [L2] Settings stored, power cycle, settings read back; upgrade of a unit with eight topics. Check: nothing rewritten, `test_config_storage.py` and `test_api_routes.py` pass. Done: read back after a chip reset; `nvs` byte-identical after 45 s; 3 and 19 passed. `test_shedding.py`: 39 of 40 passed in the full run, the last one read the state a moment before it was published; fixed, and the 8 scenarios of the signal pass.
- [x] 6.6 [L1] `tools/check.sh` on the final tree. Check: passes, sizes noted here, findings of the reviews of groups 2 and 3 closed. Done: all areas pass; release esp32 1,407,824 B (+5,088 B over `main`, 15,040 B left), test esp32s3 1,459,344 B, UI 131,052 B; final safety review GO, its two low findings written into the spec and the design.

## 7. Owner checks

- [x] 7.1 [L3] Test charger, no car needed: the real signal of the owner's meter arrives, Yes or No with its age on the Measurements page. A loss and a return of the sensor behind the signal are tried too. The owner changes their own Home Assistant automation, or agrees to it first.

  2026-12-31 16:50, Nova `9046623`, production charger, controller 9.4.3.core.lcd, during a charge: the real signal of the owner's meter, sent by their Home Assistant, arrives on the Measurements page (owner). The loss and the return of the sensor were tried by the owner, it works (told on 2026-12-31, date and figures not recorded).

- [x] 7.2 [L3] With a car charging: a real overrun with the meter reading held back gives 6 A, then a pause once the last reading is too old, and the charge resumes by itself after the signal. With the readings back and the signal kept on, the charge stays at 6 A.

  2026-12-31, Nova `8ad0320`, production charger, Hyundai Ioniq 5 (2022), signal sent by hand over MQTT, readings of the meter live and under the limit of 11,500 W. Twice: 31.7 A, then 6 A at most 20 s after the signal was first seen on, held at 6 A for about 90 s and 50 s without a pause. Second time, during a charge in mode Normal: signal off at 11:06:43, 26.4 A of 32 A allowed at 11:08:13, by itself (seen by the owner). Owner decision: the pauses (a reading over the limit, or no readings) are not tried again with a car, the simulated charger covers them (L2).

## Workflow follow-up

- At archive, update the README roadmap and the image figures in the same commit.
