# Design

## Context

See `proposal.md` for the reason. This change stands on two others that are not merged yet: `m3-mqtt-discovery` (published topics, commands, entities; D3 reserves the keys used here) and `evolve-nvs-config` (D2 record entries, D7 the record of the vehicle).

Two facts shape everything. A car reports rarely, and says nothing while it sleeps. And the value is a comfort: the car protects its battery by itself.

## Facts

| # | Fact | Evidence |
|---|---|---|
| F1 | A reading is `value or error` + `Live/Retained{at_ms}`, 16 B; the value is an `i32` in thousandths. An error replaces the value | `crates/evse-core/src/measurement.rs` (read) |
| F2 | 8 quantities exist, and `configured` is a `u8`, with an assertion that `COUNT` fits | `measurement.rs`, `crates/api/src/mqtt/dispatch.rs:61`, `shedding/inputs.rs:241` |
| F3 | A retained message is dropped unless the option is on, except for the dynamic power limit; it never replaces a live value of the same MQTT session | `dispatch.rs:241-247` |
| F3b | The retain flag of a delivery is set only for the replay at a subscription. A publisher that uses `retain: true` still reaches a connected Nova as live | MQTT 3.1.1 § 3.3.1.3; MQTT 5 with "retain as published" at 0, as `minimq` sends it (`types.rs:67`) |
| F4 | An MQTT store empties every reading and changes one revision, `rev`. The session ends when `rev` moves; old writes and commands are dropped by it; shedding, solar and the voltage forget all they kept when it moves | `dispatch.rs:146, 185`, `command.rs:246`, `firmware/esp32/src/mqtt.rs:261`, `shedding/inputs.rs:247`, `charger/mod.rs:369-379` |
| F4b | A refused SUBSCRIBE leaves the connection up: `minimq` returns `Peer(Rejected)` | `m3-mqtt-discovery` A17 |
| F4c | Under MQTT 3.1.1 the broker is not told the 512 B bound: a larger message ends the session, on any topic | `firmware/esp32/src/mqtt.rs:103, 556` |
| F5 | A session limit is `{value, from, reached}`; `follow()` latches `reached` in the control turn, which closes the gate `session_limit`. Unplug, resume, Boost and Off to another mode end it by existing code | `charger/session_limit.rs`, `user.rs:242-269`, `mod.rs:1121, 1186, 1388` |
| F6 | The debounced presence is known each turn; an unplug and a plug-in are seen there | `charger/mod.rs:1107-1124`, `charger/energy.rs:22-34` |
| F7 | After a restart with a car connected, presence goes from unknown to present: no plug-in is seen | `charger/energy.rs:22-24` |
| F8 | The widest state document is 3,103 B for a buffer of 3,120 B. Each byte added counts once per open stream and per reply, and twice in the reserve of an upload, fixed by an assertion | `crates/api/tests/handlers/state.rs:413`, `render.rs:39`, `firmware/esp32/src/ota.rs:110-114` |
| F9 | The widest document of `installer/measurements` is 2,811 B of the same buffer: four more topics with their readings do not fit | `crates/api/src/mqtt/resource.rs` (read) |
| F10 | A parsed settings body carried in `Call` enlarges the HTTP task pools; the schedule passes its raw body for that reason (+2,640 B measured otherwise) | `m2-schedule-boost`, probe 0.2 |
| F11 | MQTT settings are held up to three times (in force, queued, being written); two topics more cost 352 B of static memory | `crates/config/src/manager.rs`; `m2-solar-divert`, measured |
| F12 | `Keys(u8)` of the map check uses `1 << key`: key 8 does not fit | `crates/nvs-map/src/map/check.rs:55-86` |
| F12b | `topics()` pairs the topics of the MQTT record with `Quantity::ALL` in order, and `TOPIC_COUNT` is `Quantity::COUNT`. `configured_bits` is called at the start and after an MQTT store | `record.rs:210, 214`; `firmware/esp32/src/control.rs:88`, `mqtt.rs:210` |
| F13 | The published topics table holds 47 rows after `m3-mqtt-discovery`, 64 at most | `crates/api/src/mqtt/publish.rs:134-136` |
| F14 | `release esp32` is 1,350,544 B with discovery and the new storage format, before this change | measured, `main` at d8cf1f42 |
| F15 | TeslaMate publishes raw values, retained, one topic each: `battery_level` 88, `est_battery_range_km` 372.5, `charge_limit_soc` 90, but `time_to_full_charge` 1.83 in hours. Empty when the car gives none | https://docs.teslamate.org/docs/integrations/mqtt |
| F16 | How often a car reports, and what each integration does while it sleeps | unverified, differs by brand: D2 is chosen so that it does not matter for safety |
| F17 | Home Assistant converts a `distance` entity between km and mi; `battery` takes % only | Home Assistant `number/const.py`, dev branch, 2026-12-25 |
| F18 | The caps of shedding and solar are worked out from the current that the car draws | `shedding/shedder.rs:120-139, 283-359` |

## Decisions

### D1. Four more quantities in the existing path

`Quantity` gains `VehicleSoc`, `VehicleRange`, `VehicleChargeTimeLeft` and `VehicleChargeLimit`, after the eight others; `configured` becomes a `u16`. Parsing, error codes and the hand-off between cores are reused. `TOPIC_COUNT` of the MQTT record becomes the constant 8, no longer `Quantity::COUNT` (F12b). Both callers of `configured_bits` then pass the two records.

**Two revisions.** `ReadingCells` keeps `rev`, moved by every store, and gains `meter_rev`, moved by an MQTT or measurement store only.
- The session, its writes and its commands go on using `rev`: after any store the session starts again, and what is late is dropped.
- `observe_grid` receives `meter_rev`. A store of the vehicle settings clears the four vehicle readings, sets the range unit and moves `rev`, in one critical section. The meter's readings, the dynamic limit, the voltage and what shedding and solar learned stay. The meter is silent for the time of a reconnection, which the refresh delay already covers.
- `charger/vehicle.rs` follows `rev`. An MQTT or measurement store clears everything, as today.

`charger/vehicle.rs`, new in `evse-core`, turns readings into available values and judges the limits. API, MQTT and page read its result.

**Subscriptions are optional.** They are sent from the main loop once the session is `connected`, after `set/+` and `homeassistant/status`, by the mechanism of `m3-mqtt-discovery` D5: one at a time, so that a refusal is known to be that topic's (F4b). A refusal, or no answer in 10 s, keeps the session, sets `last_error` `refused` and names the topic in `installer/vehicle` until the session ends, or until a message comes on it: an answer that comes too late is not followed, but the value that arrives shows that the topic was accepted. The announcements do not wait for them.

### D2. When a value is available

A value is available when its last message is a number in range, at most **24 h** old.

| Value | Range | Also needed |
|---|---|---|
| State of charge | 0 to 100 % | |
| Range | 0 to 2,000 km or mi | |
| Car's charge limit | 0 to 100 % | |
| Remaining time | 0 to 604,800 s | live, received since the charge last started, still charging |

- **Why 24 h, one constant.** A sleeping car may be silent for a night. A shorter time hides a value that is still true; a longer one shows last week's. Stops do not rest on this age (D3). Ages saturate.
- An unreadable or out-of-range message, `unavailable` or an empty one ends the value at once. So do a restart and any store of MQTT, measurement or vehicle settings.
- **Unplugging does not clear the values.** The plan said it would. But a car that publishes only on change would then show nothing, and offer no limit, just after it is plugged in. D3 protects the stop instead.
- **Retained messages are always accepted**, whatever "use retained values": they give a value to a client that connects. Their true age is unknown, so they show a value, marked old, and offer a limit, but never stop a charge. The 24 h count from reception.
- The remaining time shown is the value less its age, and nothing once it runs out: it is useless when old.
- Values are shown rounded down to a whole number. Comparisons use thousandths: 79.9 % is shown as 79 % and does not reach 80 %.

### D3. What stops a charge

**The plug-in** is the control turn where presence becomes known present: from absent, or from unknown after a start (F6, F7).

For the state of charge and the range, `vehicle.rs` keeps two numbers:

| | Set by | Erased by |
|---|---|---|
| `live`: the last live number in range **received strictly later than the plug-in** | each such message, except a repeat of `known` while `live` is empty | a plug-in, any store that clears the vehicle readings |
| `known`: what was known without it | the plug-in: the last number received until then, of any kind; then each retained number, while `live` is empty | a store that clears the vehicle readings |

**A limit is reached when `live` is at or above its target**, in the limit's unit, while a session is open.

- A retained, unreadable or out-of-range message does not erase `live`. So a live 62, a reconnection with a retained 62, then a limit of 50 %: reached at once.
- **A repeat of the known value reaches nothing.** 90 % from yesterday, the car comes home at 40 %, the automation sends 90 again: ignored. The first different number ends this. The price: a car plugged in at 85 %, limit 80 %, stops only when it reports 86.
- Retained numbers feed `known` for the same reason after a restart of Nova, when nothing was known at the plug-in.
- **One message, no confirmation.** The next may come an hour later. A false one stops the charge early; the user resumes.
- **No age rule.** While a car charges its state of charge only rises.
- The control turn sees only the latest message of each topic: a value replaced within the same turn does not count.
- Nova cannot know which car is connected. With two cars, the topics tell about one of them only. The guide says so.

### D4. The new limits are session limits

`LimitValue` gains state of charge (1 to 100 %) and range (10 to 1,000 km, or mi). They use F5: one limit at a time, set and removed the same way, ended by unplugging, and once reached by a resume, a Boost or leaving mode Off. Solar, schedule and load shedding do not know them. They are absolute, and count nothing.

- **Setting one needs its value available**, for every client: `vehicle_value_unavailable` otherwise. A limit accepted without a source would silently never stop.
- **A reached limit asked again stays reached.** Same kind and unit, target at or below the one reached: accepted, nothing changes, no revision, no write, value available or not. Otherwise an automation that repeats "80 %" would open the gate, and with a value gone or down to 79 the charge would start again by itself. A higher target or another kind replaces it. After a resume no limit is in force: the same automation then stops the charge again, which the guide says.
- **Once set, it stays** until unplugged or removed, even with the value gone. The charge goes on, and stops if a message at or above the target arrives later.
- **It remembers whether it was set with a car connected.** After a power cut during which the car left, such a limit ends, like a time limit that has counted (`user.rs`, `end_limit_of_a_past_session`). One set before the plug-in waits for the car, as today.
- **No conversion.** The limit keeps the unit it was set in. If the installer changes the unit, the limit finds no value of its unit: same as a missing value.

Rejected: a separate limit beside the time or energy one (two gates, two sets of rules, no request for it).

### D5. Storage

- **Topics**: record `Vehicle`, key 8, fixed part = four topics of at most 52 B and the unit. About 220 B at most. Absent or unreadable: no topics, a log line, and no warning, as nothing but comfort is lost. Nothing of this kind is written before the image mark, and stores are refused as `image_not_confirmed`, like the MQTT kind: it is not in `ROLLBACK_KINDS`. The limits per kind of `evolve-nvs-config` D7 are applied here. The map gets a new map code, and `Keys` shifts by `key - 1` (F12).
- **Limit**: entry 1 of the user record: kind (state of charge, km, mi), target, reached, set with a car connected. "If dropped": the charge goes on without a limit. The fixed session limit is then empty. An entry with an invalid value makes the whole record unreadable, by the rule of `evolve-nvs-config` D2; if both limits are present and valid, the fixed one wins.
- **One job slot for both the MQTT and the vehicle records.** It saves a copy of the topics (F11), and it makes the checks between the two records safe: a store never checks against topics that another store is about to replace. The second is refused as busy.
- **Checks in both directions**: all topics are distinct across the two records, and none is under the base topic. Otherwise Nova could read its own `vehicle_soc_pct`.
- Factory reset erases the record after the MQTT one.

### D6. API

- `GET` and `PUT /api/v1/installer/vehicle`: `soc_topic`, `range_topic`, `range_unit` (`km`, `mi`), `charge_time_left_topic`, `charge_limit_topic`; `GET` adds `readings` and `mqtt_state` as in `installer/measurements`, and `refused`, the names of the topics that the broker refused. A resource of its own because of F9. The raw body goes through `Call` (F10). `PUT` answers like the measurements: 422 `invalid_field`, 409 `image_not_confirmed`, 503 `busy` (a store of this record or the MQTT one under way) or `storage_error`.
- State: `vehicle`, `null` without a topic, otherwise `soc_pct`, `range_km` or `range_mi`, `charge_time_left_s`, `charge_limit_pct`, `soc_age_s` and `range_age_s`. A member is absent without its topic, `null` when not available; an age is also `null` when its value is retained. An age that grows and a remaining time that elapses send no stream message: the digest takes whether each age exists, and the expected end of the charge instead of the time left.
- Session limit: `soc_pct`, `range_km` or `range_mi` in the command; `target_soc_pct`, `target_range_km` or `target_range_mi` with `reached` in the state, and no `used`.

### D7. MQTT and Home Assistant

| Topic | Entity key | Kind of entity | Device class | State class |
|---|---|---|---|---|
| `vehicle_soc_pct` | `vehicle_soc` | sensor, % | `battery` | `measurement` |
| `vehicle_range` | `vehicle_range` | sensor, km or mi | `distance` | `measurement` |
| `vehicle_charge_time_left_s` | `vehicle_charge_time_left` | sensor, s | `duration` | none |
| `vehicle_charge_limit_pct` | `vehicle_charge_limit` | sensor, % | none | none |
| `session_limit_soc_pct` | `session_limit_soc` | number 0 to 100, step 1 (sensor without commands) | none | none |
| `session_limit_range` | `session_limit_range` | number 0 to 1,000, step 10 (sensor without commands) | `distance` | none |

- Topic and entity exist only while their source topic is configured. They do not follow the availability minute by minute: entities that come and go break dashboards. A value not available is `None`; a limit set at that time is refused with its reason.
- The two range topics are in the chosen unit, given in the announcement. Always km was rejected: it needs conversions, and a slider in the wrong unit for miles. `session_limit_range` is `None` while a limit in the other unit is in force.
- The step of 10 is a comfort of the slider: Home Assistant may show the range in the other unit and send a fraction, so the command template rounds to a whole number.
- `session_limit_kind` gains `soc` and `range`. Commands: `set/session_limit_soc_pct` and `set/session_limit_range`, `0` removes a limit of that kind. 53 topics (F13), 13 commands.

### D8. Web page

- **Settings, "Vehicle"**: the four topics, each with its last value or a plain error. A topic that the broker refused says so on its row. The unit appears once a range topic is entered. No other text than one line and the help window.
- **Limit window**: beside duration and energy, "Battery" and "Range", each only while its value is available. Steps of the slider: 5 % and 10 km or mi; − and + move by 1 % and 10. When the car's own limit is known and lower than the target, one line says that the car will stop first. A limit in force stays removable without its value. "Counts from plug-in" is said for a time or an energy only. While a limit is reached, asking for the same or a lower target is confirmed by the reached limit in the state (`confirms` in `commands.svelte.ts` compares the target today).
- **Charge screen**: no new line, as it must not scroll. With a car connected and a state of charge available, the tile of the measured current shows it instead ("62 %"), or the range without one; the current stays in Details. With a new limit in force the tile shows the value and the target ("62 / 80 %", "– / 80 %" without a value). Older than 1 h or of unknown age, the tile uses the existing style of old values. When the value shown is at or above the target and the limit is not reached, the banner says that Nova waits for a new value from the car, in the place and with the priority of "counts from plug-in" today.
- **Details**: the four values and "updated 3 h ago".
- Nothing about vehicles appears anywhere else without a topic.

## Budgets

Estimates, from similar changes (`m2-session-limits` +9,904 B, `m2-solar-divert` +23,344 B). Task 0.2 gives the real base.

| | Estimate | Stop and ask above |
|---|---|---|
| `release esp32` | +12,000 to 16,000 B, page included | +20,000 B |
| Page, gzip | +2,500 to 3,000 B | 118,784 B in all |
| Static memory, esp32 | +700 B | +1,000 B |
| Heap of an MQTT session | +300 B | +400 B |
| `STATE_BUF` | +150 to 205 B | +224 B |

Before the first build, this change was expected to end under 1,385,928 B (discovery at its full budget, 1,365,928 B, plus 20,000 B). Static memory is taken from `MAIN_BYTES` if the main stack does not keep its floor of 32,768 B with at least 128 B to spare; the floor is never lowered.

**Measured** (tasks 0.2 and 4.1) at 28c7ef6d against `main` at d8cf1f42 [L1 size]:

| | Before | After | Difference |
|---|---|---|---|
| `release esp32`, gate 1,422,864 B | 1,350,544 B | 1,377,776 B | **+27,232 B**, 45,088 B left |
| `test esp32`, gate 1,572,864 B | 1,386,352 B | 1,412,160 B | +25,808 B |
| `test esp32s3`, gate 1,572,864 B | 1,412,096 B | 1,438,128 B | +26,032 B |
| `release esp32`, main stack above its floor | 464 B | 512 B | +48 B |
| `test esp32`, main stack above its floor | not measured | 512 B | |
| `test esp32s3`, main stack | 86,312 B | 86,376 B | +64 B |

- **Flash is over the "stop and ask" bound of +20,000 B, by 7,232 B.** The image is still under the 1,385,928 B expected and under the gate, because the new storage format made the base smaller. Accepted by the owner on 2026-12-26.
- Where it goes, `release esp32`: code +22,024 B, constants +5,736 B (about half is the page), `.data` -536 B. Largest named items: reading `installer/vehicle` 3,174 B and answering it 2,146 B, one more settings store 1,284 B, the vehicle record 1,561 B, the vehicle in the state document 610 B, the MQTT task about 3,150 B with the optional subscriptions.
- Static memory: the new statics take 656 B by name (`config` manager 256, charger 136, `VEHICLE_VIEW` 104, readings 80, task pools 80), and `.data` gives a little more back. `MAIN_BYTES` is unchanged, so the heap is too.
- The name tables of `api` (`NAMES`) are in flash. The texts `range_km` and `range_mi` are in `.data`, 16 B, and are left there.

**Measured at L2** (task 4.2), `test esp32s3` built at 28c7ef6d, on the emulator:

| | Before, `m3-mqtt-discovery` | Now | Bound |
|---|---|---|---|
| Heap of an MQTT session, four vehicle topics of 52 B | 6,536 B | 6,824 B (+288 B) | 7,056 B |
| Lowest free heap: MQTT, both options, 2 event streams and an upload | 55,184 B | 54,464 B | 32,768 B |
| Lowest free heap of the suite: 3 event streams and a held upload | | 48,656 B | 32,768 B |
| Main stack used | 22,940 B | 22,548 B | 24,576 B |
| Announcements | 61 messages in 5.0 to 5.4 s | 69 in 5.1 to 5.7 s | |
| The same on a broker that sends nothing, from the first message of the session | 9.1 s | 8.7 and 9.5 s | 30 s |
| Oldest meter value during the announcements | 0.08 s, once 1.08 s | 0.10 s | 2 s |
| Worst RAPI gap during them | 1,042 ms | 1,046 ms | 2,000 ms |
| `test_vehicle.py` | | 295 s (600 s was the estimate) | |

- **An upload beside event streams, esp32s3.** It needs 62,696 B free, 288 B more than before (`STATE_BUF` is 144 B larger, counted twice), and each stream holds 144 B more. Beside 2 streams 65,384 B are free: 2,688 B to spare, 3,120 B before. Beside 3 streams it is refused `busy`, as before; with the hold proven it is accepted, 58,632 B free for 50,408 B.
- **Classic ESP32, not measured.** `m2-schedule-boost` derived 16 to 216 B to spare beside 3 streams without a proven hold. The 288 B of the need and the 432 B of three streams use that up: such an upload is expected to answer `busy` there. No scenario requires it: the requirement is 2 streams, or 3 with the hold proven. To be checked on a board with 6.1.
- **Free heap after start with MQTT connected.** The bound of 73,728 B is for the classic ESP32, not measured here. The last figure of a board is 77,320 B beside one stream (`m2-solar-divert` 9.2); since then `MAIN_BYTES` lost 1,232 B and the MQTT session took about 830 B more. Read on the test charger (`release esp32`, build 29faabe, 2026-12-26, agent over the network, `HEAP periodic` of the console): 75,312 B free with MQTT connected and one stream, 68,560 B with two, lowest 64,104 B, main stack 17,564 of 33,216 B; both MQTT options were off and no vehicle topic was set. To be read again with them, with 6.1. The esp32s3, which has no such bound, has 72,064 B.

**Gate.** 1,572,864 − 150,000 = 1,422,864 B. The TLS size itself is not measured with the choice made for M6; 150,000 B is the owner's decision, to be checked in M6.

## Failure modes

| Step | Event | Result, and why it is safe |
|---|---|---|
| Reading the values | broker, integration or car silent | shown until 24 h, then not available; the charge goes on |
| | Nova restarts | no value until a message; a stored limit stays in force |
| | retained value replayed at a reconnection | shown and offers a limit, never stops (D3) |
| | old value sent again as live | a repeat of the known value: reaches nothing. Any other old number at or above the target: early stop, one resume ends it |
| | hostile or absurd payload | an error, or out of range: not available. In range: at worst an early stop, never a current or a start |
| | flood | the bounds of the measurement topics apply |
| | another car's value | received before the plug-in: ignored. After it: may stop early, said in the guide |
| | message received before presence is known, after a start | not `live`: it only becomes the known value |
| Subscribing | broker refuses a vehicle topic, or no answer in 10 s | the session, the meter's values and shedding go on; the topic is named in `installer/vehicle` |
| | the four vehicle topics and the two optional ones of `m3-mqtt-discovery` never answered, texts near their bounds | `minimq` keeps the unanswered requests in its 1,024 B send buffer: an announcement near 900 B may not fit. It is skipped with a line in the log, and Home Assistant gets it in the next session. Values, commands and shedding go on |
| | broker that drops the connection instead of refusing | reconnection with the backoff, shedding on its fallback, as in `m3-mqtt-discovery`; the guide says to remove the topic |
| | message above 512 B on a vehicle topic, MQTT 3.1.1 | the session ends, and every session if the message is retained: shedding falls back, which lowers or pauses. The status shows the error; the guide says to clear or remove the topic. Under MQTT 5 the broker withholds it |
| Setting a limit | value just gone, unit just changed | refused, the limit in force unchanged |
| | the same limit repeated while it is reached | accepted, nothing changes, the gate stays closed (D4) |
| | client gone after the request | applied once or not at all, visible in the state, as today |
| | two clients | the last one wins, as today |
| Limit reached | message during a pause or at a closed gate | latched; the pause stays |
| | message older than the plug-in, order changed | ignored: received not later than the plug-in |
| | restart or power cut before it is stored | the limit is back in force and stops at the next live message at or above the target; until then the charge may go on |
| | restart after it is stored | still reached, gate closed before anything is sent |
| | write error | retried like every reached limit; the gate is closed in memory meanwhile |
| | resume, Boost | the limit ends first, so the same value does not pause again |
| Unplugging | with or without a value | the limit ends; the next car is not concerned |
| | during a power cut | a limit reached, or set with a car connected, ends at the first known absence; one set before the plug-in waits |
| | car swapped while the controller link is down | Nova sees no unplug: the limit goes on for the second car, reached or not, as a time limit does today. Early stop or pause at worst; one resume ends it |
| Storing the topics | error or power cut | the old or the new record, never a mix |
| | another store of either record under way | refused as busy |
| | load shedding on | the session starts again; the meter's readings, the dynamic limit and the caps stay (D1). A reconnection longer than the refresh delay gives the existing fallback |
| | client gone during the `PUT` | the store goes on; the next `GET` shows it |
| | factory reset requested | a store under way ends, one that waits is refused, then the records are erased in order |
| | before the image mark | refused, nothing written |
| Reading the two records at the start | the same topic in both | not checked: the stores refuse it (I5), so it takes an image made by hand or with `nova-nvs`. The value goes to the measurement only, the one of the car stays not available |
| Factory reset | power cut at any step | the existing order goes on from the Off |

## Invariants

- I1. No vehicle value, for any sequence of messages, raises the permitted current, opens a gate or sends a frame other than those of a session limit reached (task 1.4).
- I2. A limit is reached only by a live number received strictly after the plug-in, that is not a repeat of the known value (tasks 1.2, 1.4).
- I3. With no message, a limit by state of charge or range never pauses a charge (task 1.3).
- I4. A new session never starts with a reached limit (task 1.3).
- I5. No topic read by Nova is under its base topic or used twice, whatever the order of the stores (task 2.3).
- I6. No item of the vehicle kind is on flash before the image mark (task 2.2).
- I7. An entity number is `None` or in the range announced (task 3.4).
- I8. A store of the vehicle settings changes no reading of the meter, no cap and no gate (task 1.1).
- I9. A reached limit asked again at the same or a lower target never opens its gate (tasks 1.3, 1.4).
- I10. No answer to a vehicle subscription ends the session (tasks 4.1, 4.2).

## Rejected

- **A limit that stops when the value is lost**: the owner's decision is that the charge goes on.
- **A maximum age set by the user**: one more setting to explain, for a value that stops nothing by its age.
- **Several cars, or one set of topics per car**: no way to know which is connected.

## Risks

- A tool that sends an old value other than the last known one can stop a charge early. Visible in the banner, and one resume ends it. The automation of the guide triggers on a change, skips `unavailable` and `unknown`, and uses `retain: true`: Nova gets the value back after a reconnection, and the message still arrives live (F3b).
- A car that reports every 30 minutes goes past the target by that much. Said in the guide; the car's own limit is the exact one.
- Many integrations give the remaining time in hours or minutes. The guide has a conversion example.
- The code of the two other changes may differ from what is written here. Task 0.2 checks it first.

## Defaults the owner can change

Each is a small edit, before group 1.

1. A value stays available 24 h without a message (one constant).
2. Unplugging does not clear the values; the plan said it would (D2).
3. A limit is refused while its value is not available, for an automation too (D4).
4. One new live message at or above the target is enough to stop (D3).
5. On the Charge screen the battery replaces the measured current, which stays in Details (D8).
