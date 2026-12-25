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
| F4 | A settings store empties every reading and starts a new session | `dispatch.rs:146` |
| F5 | A session limit is `{value, from, reached}`; `follow()` latches `reached` in the control turn, which closes the gate `session_limit`. Unplug, resume, Boost and Off to another mode end it by existing code | `charger/session_limit.rs`, `user.rs:242-269`, `mod.rs:1121, 1186, 1388` |
| F6 | The debounced presence is known each turn; an unplug and a plug-in are seen there | `charger/mod.rs:1107-1124`, `charger/energy.rs:22-34` |
| F7 | After a restart with a car connected, presence goes from unknown to present: no plug-in is seen | `charger/energy.rs:22-24` |
| F8 | The widest state document is 3,103 B for a buffer of 3,120 B. Each byte added counts once per open stream and per reply, and twice in the reserve of an upload, fixed by an assertion | `crates/api/tests/handlers/state.rs:413`, `render.rs:39`, `firmware/esp32/src/ota.rs:110-114` |
| F9 | The widest document of `installer/measurements` is 2,811 B of the same buffer: four more topics with their readings do not fit | `crates/api/src/mqtt/resource.rs` (read) |
| F10 | A parsed settings body carried in `Call` enlarges the HTTP task pools; the schedule passes its raw body for that reason (+2,640 B measured otherwise) | `m2-schedule-boost`, probe 0.2 |
| F11 | MQTT settings are held up to three times (in force, queued, being written); two topics more cost 352 B of static memory | `crates/config/src/manager.rs`; `m2-solar-divert`, measured |
| F12 | `Keys(u8)` of the map check uses `1 << key`: key 8 does not fit | `crates/nvs-map/src/map/check.rs:55-86` |
| F13 | The published topics table holds 47 rows after `m3-mqtt-discovery`, 64 at most | `crates/api/src/mqtt/publish.rs:134-136` |
| F14 | `release esp32` measured 1,334,928 B before discovery, which may add up to 31,000 B | `m3-mqtt-discovery` design A1 and its budget |
| F15 | TeslaMate publishes raw values, retained, one topic each: `battery_level` 88, `est_battery_range_km` 372.5, `charge_limit_soc` 90, but `time_to_full_charge` 1.83 in hours. Empty when the car gives none | https://docs.teslamate.org/docs/integrations/mqtt |
| F16 | How often a car reports, and what each integration does while it sleeps | unverified, differs by brand: D2 is chosen so that it does not matter for safety |
| F17 | Home Assistant converts a `distance` entity between km and mi; `battery` takes % only | Home Assistant `number/const.py`, dev branch, 2026-12-25 |

## Decisions

### D1. Four more quantities in the existing path

`Quantity` gains `VehicleSoc`, `VehicleRange`, `VehicleChargeTimeLeft` and `VehicleChargeLimit`; `configured` becomes a `u16`. Subscription, parsing, error codes, hand-off between cores and the rule of F4 are reused. The range unit travels with `configured` in `ReadingCells`, so topics, unit and revision change together. Load shedding and solar charging do not read these quantities.

A small module `charger/vehicle.rs` in `evse-core` turns readings into available values. API, MQTT and page read its result, never the readings.

Vehicle topics are subscribed after the measurement topics.

### D2. When a value is available

A value is available when its last message is a number in range, at most **24 h** old.

| Value | Range | Also needed |
|---|---|---|
| State of charge | 0 to 100 % | |
| Range | 0 to 2,000 km or mi | |
| Car's charge limit | 0 to 100 % | |
| Remaining time | 0 to 604,800 s | live, received since the charge last started, still charging |

- **Why 24 h, one constant.** A sleeping car may be silent for a night. A shorter time hides a value that is still true; a longer one shows last week's. Stops do not rest on this age (D3).
- An unreadable or out-of-range message, `unavailable` or an empty one ends the value at once. So do a restart and any store of MQTT, measurement or vehicle settings.
- **Unplugging does not clear the values.** The plan said it would. But a car that publishes only on change would then show nothing, and offer no limit, just after it is plugged in. D3 protects the stop instead.
- **Retained messages are always accepted**, whatever "use retained values": they are how TeslaMate gives a value to a client that connects. Their true age is unknown, so they show a value and offer a limit, but never stop a charge. The 24 h count from reception.
- The remaining time shown is the value less its age, and nothing once it runs out: it is useless when old.
- Values are shown rounded down to a whole number. Comparisons use thousandths: 79.9 % is shown as 79 % and does not reach 80 %.

### D3. What stops a charge

A limit is reached when **one live message, received since the vehicle was plugged in**, gives a value at or above the target, in the limit's unit, while a session is open.

- "Plugged in" is the turn where presence becomes known present, the start of Nova included (F7).
- **One message, no confirmation.** The next may come an hour later. A false one stops the charge early; the user resumes.
- **No age rule.** While a car charges its state of charge only rises, so an older message of the same plug-in stays a good reason to stop.
- A value from before the plug-in may be another car's or yesterday's, and a retained one may be of any age: neither stops anything. A limit set below the present live value is reached at once.
- Nova cannot know which car is connected. With two cars, the topics tell about one of them only. The guide says so.

### D4. The new limits are session limits

`LimitValue` gains state of charge (1 to 100 %) and range (10 to 1,000 km, or mi). They use F5 unchanged: one limit at a time, set and removed the same way, ended by unplugging, and once reached by a resume, a Boost or leaving mode Off. Solar, schedule and load shedding do not know them. `from` stays 0: they are absolute, and count nothing.

- **Setting one needs its value available**, for every client: `vehicle_value_unavailable` otherwise. A limit accepted without a source would silently never stop.
- **Once set, it stays** until unplugged or removed, even with the value gone. The charge goes on, and stops if a message at or above the target arrives later.
- **No conversion.** The limit keeps the unit it was set in. If the installer changes the unit, the limit finds no value of its unit: same as a missing value.

Rejected: a separate limit beside the time or energy one (two gates, two sets of rules, no request for it).

### D5. Storage

- **Topics**: record `Vehicle`, key 8, fixed part = four topics of at most 52 B and the unit. About 220 B at most. Absent or unreadable: no topics, a log line, and no warning, as nothing but comfort is lost. Nothing of this kind is written before the image mark, and stores are refused as `image_not_confirmed`, like the MQTT kind. The limits per kind of `evolve-nvs-config` D7 are applied here. The map gets a new map code, and `Keys` becomes a `u16` (F12).
- **Limit**: entry 1 of the user record: kind (state of charge, km, mi), target, reached. The fixed session limit is then empty; if a damaged record holds both, the fixed one wins. An older image drops the entry: the charge goes on without a limit.
- **One job slot for both the MQTT and the vehicle records.** It saves a copy of the topics (F11), and it makes the checks between the two records safe: a store never checks against topics that another store is about to replace. The second is refused as busy.
- **Checks in both directions**: all topics are distinct across the two records, and none is under the base topic. Otherwise Nova could read its own `vehicle_soc_pct`.
- Factory reset erases the record after the MQTT one.

### D6. API

- `GET` and `PUT /api/v1/installer/vehicle`: `soc_topic`, `range_topic`, `range_unit` (`km`, `mi`), `charge_time_left_topic`, `charge_limit_topic`; the reading adds `readings` and `mqtt_state` as in `installer/measurements`. A resource of its own because of F9. The raw body goes through `Call` (F10).
- State: `vehicle`, `null` without a topic, otherwise `soc_pct`, `range_km` or `range_mi`, `charge_time_left_s`, `charge_limit_pct`, and `age_s`. A member is absent without a topic, `null` when not available. `age_s` is the age of the state of charge, or of the range without one; `null` when that value is retained or missing. Like the other ages, it does not trigger a stream message by itself.
- Session limit: `soc_pct`, `range_km` or `range_mi` in the command; `target_soc_pct`, `target_range_km` or `target_range_mi` with `reached` in the state, and no `used`.

### D7. MQTT and Home Assistant

| Topic | Entity key | Kind of entity |
|---|---|---|
| `vehicle_soc_pct` | `vehicle_soc` | sensor, `battery`, % |
| `vehicle_range` | `vehicle_range` | sensor, `distance`, km or mi |
| `vehicle_charge_time_left_s` | `vehicle_charge_time_left` | sensor, `duration`, s |
| `vehicle_charge_limit_pct` | `vehicle_charge_limit` | sensor, % |
| `session_limit_soc_pct` | `session_limit_soc` | number 0 to 100, step 1 (sensor without commands) |
| `session_limit_range` | `session_limit_range` | number 0 to 1,000, step 10 (sensor without commands) |

- Topic and entity exist only while their source topic is configured. They do not follow the availability minute by minute: entities that come and go break dashboards. A value not available is `None`; a limit set at that time is refused with its reason.
- The two range topics are in the chosen unit, given in the announcement. Always km was rejected: it needs conversions, and a slider in the wrong unit for miles. `session_limit_range` is `None` while a limit in the other unit is in force.
- `session_limit_kind` gains `soc` and `range`. Commands: `set/session_limit_soc_pct` and `set/session_limit_range`, `0` removes a limit of that kind. 53 topics (F13), 13 commands.

### D8. Web page

- **Settings, "Vehicle"**: the four topics, each with its last value or a plain error. The unit appears once a range topic is entered. No other text than one line and the help window.
- **Limit window**: beside duration and energy, "Battery" and "Range", each only while its value is available. Steps of the slider: 5 % and 10 km or mi; − and + move by 1 % and 10. When the car's own limit is known and lower than the target, one line says that the car will stop first. A limit in force stays removable without its value.
- **Charge screen**: no new line, as it must not scroll. With a state of charge available, the tile of the measured current shows it instead ("62 %"), or the range without one; the current stays in Details. With a new limit in force the tile shows the value and the target ("62 / 80 %", "– / 80 %" without a value). Older than 1 h, the tile uses the existing style of old values.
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
| `STATE_BUF` | +130 to 180 B | +192 B |

With discovery at its full budget the image is at most 1,365,928 B, so this change ends under 1,385,928 B: at least 36,900 B stay under the new gate for what follows. Static memory is taken from `MAIN_BYTES`, so that the main stack keeps its margin.

**Gate.** 1,572,864 − 150,000 = 1,422,864 B. The TLS size itself is not measured with the choice made for M6; 150,000 B is the owner's decision, to be checked in M6.

## Failure modes

| Step | Event | Result, and why it is safe |
|---|---|---|
| Reading the values | broker, integration or car silent | shown until 24 h, then not available; the charge goes on |
| | Nova restarts | no value until a message; a stored limit stays in force |
| | retained value replayed at a reconnection | shown and offers a limit, never stops (D3) |
| | hostile or absurd payload | an error, or out of range: not available. In range: at worst an early stop, never a current or a start |
| | flood | the bounds of the measurement topics apply |
| | another car's value | received before the plug-in: ignored. After it: may stop early, said in the guide |
| Setting a limit | value just gone, unit just changed | refused, the limit in force unchanged |
| | client gone after the request | applied once or not at all, visible in the state, as today |
| | two clients | the last one wins, as today |
| Limit reached | message during a pause or at a closed gate | latched; the pause stays |
| | message older than the plug-in, order changed | ignored: receive time against plug-in time |
| | restart or power cut before it is stored | the limit is back in force and stops at the next live message at or above the target; until then the charge may go on |
| | restart after it is stored | still reached, gate closed before anything is sent |
| | write error | retried like every reached limit; the gate is closed in memory meanwhile |
| | resume, Boost | the limit ends first, so the same value does not pause again |
| Unplugging | with or without a value | the limit ends; the next car is not concerned |
| Storing the topics | error or power cut | the old or the new record, never a mix |
| | another store of either record under way | refused as busy |
| | load shedding on | the readings restart from empty: the existing fallback until the meter's next message, as after any MQTT store |
| | before the image mark | refused, nothing written |
| Factory reset | power cut at any step | the existing order goes on from the Off |

## Invariants

- I1. No vehicle value, for any sequence of messages, raises the permitted current, opens another gate or sends a frame other than those of a session limit reached (task 1.4).
- I2. A retained message, or one received before the plug-in, never makes a limit reached (tasks 1.3, 1.4).
- I3. With no message, a limit by state of charge or range never pauses a charge (task 1.3).
- I4. A new session never starts with a reached limit (task 1.3).
- I5. No topic read by Nova is under its base topic or used twice, whatever the order of the stores (task 2.3).
- I6. No item of the vehicle kind is on flash before the image mark (task 2.2).
- I7. An entity number is `None` or in the range announced (task 3.4).

## Rejected

- **A limit that stops when the value is lost**: the owner's decision is that the charge goes on.
- **A maximum age set by the user**: one more setting to explain, for a value that stops nothing by its age.
- **Several cars, or one set of topics per car**: no way to know which is connected.

## Risks

- A tool that sends again an old value as a live message can stop a charge early. Visible in the banner, and one resume ends it. Said in the guide.
- A car that reports every 30 minutes goes past the target by that much. Said in the guide; the car's own limit is the exact one.
- Many integrations give the remaining time in hours or minutes. The guide has a conversion example.
- The code of the two other changes may differ from what is written here. Task 0.2 checks it first.

## Defaults the owner can change

Each is a small edit, before group 1.

1. A value stays available 24 h without a message (one constant).
2. Unplugging does not clear the values; the plan said it would (D2).
3. A limit is refused while its value is not available, for an automation too (D4).
4. One live message at or above the target is enough to stop (D3).
5. On the Charge screen the battery replaces the measured current, which stays in Details (D8).
