# Design: m2-load-shedding

## Context

See proposal.md for the why and the owner decisions of the explore session (2026-12-21). This design is bound by:
- `m2-mqtt-client` design, "Conditions for `m2-meter-input` and shedding" (archived, `openspec/changes/archive/2026-12-21-m2-mqtt-client/design.md:393-409`): R3, F9, the 2.7–2.9 condition, S3 on the output, S4 rev reset, S5 boot, N1, and the structural rule that only `api::mqtt::dispatch` builds a `RawReading`. Its D4 and D11 define `RawReading`/`Received`, A34 its 16 B size.
- **Prerequisite `m2-grid-voltage`: archived 2026-12-22** (`openspec/changes/archive/2026-12-22-m2-grid-voltage/`, its "Conditions for `m2-load-shedding`"). It created the `grid-measurement` capability with the voltage only, the structural test and the `$SV` re-send. What it built, and did not build, is A17. This change uses its effective voltage unchanged (owner, Q10), carries no `energy-meter` or `rapi-link` delta, and does not re-specify the structural test. Its open condition, the cap against any voltage in 80–480 V, is answered in D4.6 and by the owner in Q11.
- **Owner answers of 2026-12-21** to the open questions are recorded under each question at the end; they are folded into the decisions below (Q1 → D8, Q2 → D9 and task 0.5, Q5 → D2 and D4.7, Q9 → D6 and D7, Q6 → D11).
- Upstream facts (`.local/docs/audit-m0-existing-firmware.md` §2.3): upstream rises at once and falls slowly, and one live feed refreshed the staleness of another. Nova does the reverse (falls at once, rises through a filter) and tracks each input on its own.
- Plan M2 item 6: measurements and shedding state are volatile, never written.

Verification levels: L1 host, L2 esp-emu esp32s3, L3 hardware. "Unverified" marks a claim that a task of group 0 settles before implementation.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | `Quantity` has 5 values (`GridPower`, `GridCurrentL1..L3`, `GridVoltage`), `COUNT` = 5, indexed by declaration order. Values are thousandths: mW, mA, mV. | `crates/evse-core/src/measurement.rs:5-40` |
| A2 | `RawReading` has private fields, is built only by `live`/`retained`, read through `value_milli()` and `received()`; `Option<RawReading>` is 16 B, const-asserted. | `measurement.rs:71-141`, `:81-84` |
| A3 | `ReadingCells::snapshot()` returns `{ rev, readings: [Option<RawReading>; 5] }` in one critical section; `settings_changed()` clears every cell and bumps the rev atomically; a stored reading's time never decreases (I5, `with_time_floor`). | `crates/api/src/mqtt/dispatch.rs:52-60`, `:139-145`, `:149-154`, `:169-187` |
| A4 | `dispatch` drops a RETAIN = 1 message when `use_retained` is off or a live message of the session stored the quantity (I1, I13); otherwise stores it marked retained. The rule is the same for every quantity today. | `dispatch.rs:197-226` (rule at `:211`) |
| A5 | `MQTT_READINGS` is a cross-core static; core 1 already reads it once per control turn (A17). | `firmware/esp32/src/shared.rs:174-175`; `firmware/esp32/src/control.rs:470` |
| A6 | The MQTT task and the control task both read `embassy_time::Instant::now()` (one monotonic clock). In a control turn the snapshot is read first and every charger call then reads the clock, so a receive time is never later than the `now_ms` that judges it. At the snapshot call itself the charger's own `now_ms` is still the previous turn's: freshness must not be judged there. | `firmware/esp32/src/mqtt.rs:147-149`; `control.rs:52-54`, `:515-522`, `:220-243`; `crates/evse-core/src/charger/mod.rs:772-774` |
| A7 | Every control turn calls `handle_tick`, which resolves and sets the target. A turn runs at least every 500 ms (the publish period) and on UART bytes or `CORE1_WAKE`; the charger also asks for a tick 1000 ms after its last update. An MQTT reading does not wake core 1. | `control.rs:220-243`, `:407`, `:589-592`; `crates/api/src/state.rs:321`; `charger/mod.rs:113`, `:967-988` |
| A8 | `$GG` (EV current and controller voltage) is polled every 1000 ms while synced; a reading is `Observed { value, observed_at_ms }`. | `crates/rapi/src/link/config.rs:6-31` |
| A9 | The resolver is pure; caps are `[CapStatus; CAP_COUNT]` with `CAP_COUNT` = 5 and a tie order by declaration; a stale cap takes `min(last, 6000 mA)`. | `crates/evse-core/src/constraints.rs:20-21`, `:94-123`, `:188-205`, `:361-369` |
| A10 | A Nova gate pause resumes only after every gate other than mode Off stayed open for `resume_dwell_ms` (default 30,000 ms) and after `MIN_OFF_MS` = 30,000 ms since the relay may have opened. | `charger/types.rs:16-22`; `charger/mod.rs:926-949`, `:1144-1185`; `charger/run_state.rs:383-385` |
| A11 | `ChargerConfig.installer_phases` is 1 or 3 and today scales power and energy only, no cap. The nominal voltage is `ChargerConfig.link.voltage_mv`, already in the charger. | `charger/types.rs:38-47`; `charger/mod.rs:429-438`, `:272-274` |
| A12a | `MAX_RECORD_LEN` sizes: `RecordBytes` (`heapless::Vec<u8, 512>`, moved by value through the manager's `Op::Write` and the boot load's `Vec<(RecordKey, RecordBytes)>`), the encoder's stack payload buffer `[0u8; MAX_RECORD_LEN − 6]`, and `nvs-map`'s `MAX_FRAME_LEN` = 2 + 3 + `MAX_RECORD_LEN` and `DATA_BUFFER_LEN`, both arrays inside `RecordMap` (`buf`, `frame`). Whether a larger item still fits every page and walk rule of the map is **unverified** (task 0.5). | `crates/config/src/record.rs:23`, `:47`, `:439`, `:496`, `:520`; `crates/config/src/manager.rs:101`; `firmware/esp32/src/storage.rs:67`; `crates/nvs-map/src/map.rs:199-213`, `:476-482`, `:660` |
| A12 | The `mqtt` record is v2 (`MqttV2 { v1, use_retained }`), largest 497 B with the envelope; `MAX_RECORD_LEN` = 512 B; a topic `String<52>` costs 53 B in postcard. A sixth 52-byte topic gives 550 B: **it does not fit**. | `crates/config/src/dto.rs:78-104`; `crates/config/src/record.rs:23`, `:28-40`; m2-mqtt-client D7, A31, A32 |
| A13 | Record kinds 1–7 use the codes 0x03, 0x05, 0x06, 0x09, 0x0A, 0x0C, 0x11; `check::Keys(u8)` holds at most 7 kinds, so an 8th kind needs a wider type and a new code proved against every damage rule; an older image latches on an unknown kind's item (key-7 history: "Keys before the mark", first recovery rule exempting MQTT as not required). | `crates/nvs-map/src/map.rs:231`, module doc `:36-114`; m2-mqtt-client A8, A10, D7 |
| A14 | The installer record (`InstallerV2 { max_current_ma, phases }`) is a required kind: it gates the image mark, and when unreadable the installer maximum is 0 mA, which closes "installer configuration invalid". It applies in place through `Applier` on core 1. | `dto.rs:28-39`; `openspec/specs/config/spec.md` "Unreadable or missing records fail safe"; `crates/config/src/manager.rs:434-447`; `crates/api/src/installer.rs:169-200`, `:426-440` |
| A15 | Before the image mark an existing record is rewritten in the version it was read in, and a new version waits for the mark (409 `image_not_confirmed`). | `crates/config/src/formats.rs:1-35` |
| A16 | The nominal voltage lives in the system record (100,000–260,000 mV) and applies at restart. The effective voltage is the last live usable reading, without expiry (80,000–480,000 mV), else the nominal one. | `crates/config/src/validate.rs:19`, `:52-55`; `dto.rs:40-49`; `crates/evse-core/src/grid.rs:49-91`; `openspec/specs/grid-measurement/spec.md` |
| A17 | **What `m2-grid-voltage` built (checked by task 0.1, 2026-12-22).** There is **no per-quantity tracker**. `evse_core::grid` holds one `VoltageSelector { rev, accepted: Option<(mV, received_at_ms)> }`: the last live in-range voltage, no status, no age limit, no clock, no N1; a rev that differs drops the value first. `effective(nominal_mv)` gives `EffectiveVoltage { value_mv, source: Measured { received_at_ms } \| Nominal }`. | `crates/evse-core/src/grid.rs:15-34`, `:49-77`, `:80-91` |
| A17b | **Feed and access.** `control.rs::observe_grid_voltage` (a non-inlined plain function, so the snapshot stays on the core-1 stack) takes one `MQTT_READINGS.snapshot()` at the top of each control turn, before every input call, and passes the rev and the voltage reading alone to `Charger::observe_grid_voltage(rev, reading)`; power and currents are copied and thrown away. The charger owns the selector; `effective_voltage()` is private to it and feeds the link (`$SV`), the state and the energy. `evse-core` cannot name `api`'s `Snapshot` type. | `firmware/esp32/src/control.rs:466-477`, `:512-515`; `charger/mod.rs:166`, `:262-274`, `:681`, `:870` |
| A17c | The structural test refuses `::live`, `::retained` and `with_time_floor` in every `.rs` file under `crates/*/src/` and `firmware/esp32/src/`, inline test modules included, except `dispatch.rs` and `measurement.rs`: shedding tests that build readings live in `crates/evse-core/tests/`. G4 ("a voltage reading never changes the `$SC`, `$FS`, `$FE`, `$SB` frames") is tested on a charger without shedding. | `crates/api/tests/grid_readings_built_by_dispatch.rs`; `crates/evse-core/tests/charger_voltage_differential.rs:1-10`, `:170` |
| A18 | The embedded UI at HEAD (30f72bef) is 91,212 B on the zlib-9 size line (`app.js` 90,843 B): 948 B under the 92,160 B budget. The gate itself measures the zopfli output, not read here (a build prints it). The raised budget of 102,400 B leaves about 11,200 B. The figure 92,160 stands in `ui_pack.rs`, a host test, the size script, `build.sh`, the README, `AGENTS.md`, **and in two main specs**, `web-ui` and `http-server`. | `node web-ui/scripts/size.mjs` (2026-12-22); `firmware/esp32/ui_pack.rs:8`; `openspec/specs/web-ui/spec.md:10`; `openspec/specs/http-server/spec.md:77-81` |
| A19 | `release esp32` is 1,215,360 B at the end of `m2-grid-voltage`, against the 1,372,864 B gate: 157,504 B left. | archived `m2-grid-voltage` design "Budget"; `firmware/esp32/dist/nova-release-esp32.bin` (2026-12-21 23:49) |
| A20 | **Classic main stack:** after 0.3a, `release esp32` links with 3,936 B and `test esp32` with 3,968 B over the 32,768 B floor that the linker enforces (0 and 48 B before). New static bytes come out of that margin first, then out of the main heap (`MAIN_BYTES`). | task 0.3a (L1, 2026-12-22); `firmware/esp32/src/heap.rs`; `firmware/esp32/.cargo/esp-config.toml:4-6` |
| A20b | **Classic heap:** with MQTT connected the free heap cleared the 72 KB bar (73,728 B) by 3,028 B at worst (76,756 B, L3, test image b6b6e61, 2026-12-20). `m2-grid-voltage` took 128 B since, so about 2,900 B; **unverified** at HEAD. | archived `m2-mqtt-client` tasks 9.2; `heap.rs:57-64` |
| A20c | **Main-stack high-water, bound 24,576 B:** 18,016 B at L2 after 0.3a, in `test_scenario_readings` and `test_scenario_main_stack_after_connect_and_settings_put` (24,336 B before). The old peak was the boot, not `parse_mqtt` (6,672 B frame); the new one is probably the HTTP PUT path (not traced). **Unverified at L3** since 0.3a (24,400 B before, release a9690e7). | tasks 0.3, 0.3a; `tests/l2/mqtt_support.py:52` |
| A21 | The owner's ZLinky reports a power or current change above 100 VA within 2 s, otherwise at a user-set interval (30 s at the owner's); voltage about once a minute. Broker restart reconnected in 2.5 s. | m2-mqtt-client A25 (owner probe 0.5), task 9.1; owner 2026-12-21 |
| A22 | L2 already offers a pinned Mosquitto broker per test (`Broker`), a per-topic publisher (`Feeder`, integer lines) and the installer MQTT helpers; the simulator's EV draws a current that follows the pilot. A feeder publishing chosen values (and retained ones) on demand does not exist yet; `Broker.publish(topic, payload, retain)` does. | `tests/l2/mqtt_support.py:61-139`, `:239-276`; `../OpenEVSE_Emulator/src/emulator/ev.py:56-101` |
| A23 | A meter publishing over Zigbee/HA adds an unknown latency between measurement and receipt (seconds); Nova sees only the receive time. **One quantity of a report can be an old value sent again with a fresh receive time:** on .147, power and current of one report disagreed for several seconds (2,726 W with 5 A at 240 V), and after a drop to 499 W, L1 stayed at 7 A for about 25 s, until the next 30 s report; the same for 25 s with 8.6 A of difference later. So a current can be up to about 30 s late while its age looks fresh. Likely cause: zigbee2mqtt's `cache_state` (on by default) puts every known value in each message, so a report of one value sends the others again. | m2-mqtt-client R3; owner's chain, read only, 2026-12-22 (L3, task 0.8); task 9.4 measures the delay |
| A24 | The main spec `mqtt` says that MQTT messages never change a cap or a gate ("MQTT never acts on the charger"). It is about the MQTT client, and its structural test scans only that client's sources; but its text forbids shedding as written. The delta rewords it. | `openspec/specs/mqtt/spec.md:151-157`; `crates/api/tests/mqtt_never_acts.rs:1-13` |
| A25 | **A Home Assistant `state` trigger does not fire when a sensor reports the same value again** (MQTT sensors have `force_update` for that: "Sends update events even if the value hasn't changed"). Recipe A uses such a trigger, so a constant value, likely with whole-amp currents, reaches Nova less often than the meter's 30 s report and can look stale. The owner's own automation is not concerned: it publishes power, L1 and voltage together, on a change or every 30 s, identical values included (79 reports in 28 minutes: at most 35 s apart, but once 57 s, one periodic report missing; L3, task 0.8). | HA docs, `sensor.mqtt`; `docs/mqtt-meter-recipe.md` recipe A |
| A26 | Core 1 does not know which topics are configured, nor whether MQTT is enabled: `ReadingCells` holds the rev, the readings and counters only, and `settings_changed()` takes no argument. | `crates/api/src/mqtt/dispatch.rs:47-60`, `:139-145`; `firmware/esp32/src/mqtt.rs:186-191` |
| A27 | `$GG` gives an `i32` current (negative: unavailable). A lost poll keeps the last value and its time; it is no new reading. **Outside state C it is 0:** the controller measures only in state C, and `chargingOff()`, called on every way out of C, zeroes the value. After a `$FS` the relay opens up to 3 s later (5 s on over-temperature), and the last value stays until then. Read in the 8.2.1 and 8.2.3 sources; the line dates from 2016. | `crates/rapi/src/typed.rs:135-143`; `crates/rapi/src/link/replies.rs:470-476`; `open_evse` `J1772EvseController.cpp:520`, `:1502-1512`, `:1866-1996`, `:2040` |
| A28 | A cap of 0 mA already gives a pause: `permitted_ma` below 6000 closes "below minimum current". Nova's rules for a pause (dwell, minimum off time, hand-over note) are the same for every closed gate. | `constraints.rs` `resolve`; `charger/mod.rs:926-949`; `openspec/specs/firmware-update/spec.md:412` |
| A29 | An installer job is a commissioning (it also writes the user limits) while the accepted maximum is under 6000 mA. A failed decrease keeps running unsaved and is retried. `installer_version` tries the current version, then v1 only. | `crates/config/src/manager.rs:438`, `:800-820`, `:1614`, `:1755-1777` |

## Goals / Non-Goals

**Goals**
- A hard current cap from grid data that decreases within one control turn and rises only through the filter, and that fails to the installer's fallback whenever a needed input is not live.
- Every behaviour of the binding conditions expressed as a tested invariant (below).
- Nothing written to flash except the installer's own settings.

**Non-Goals**
- Grid input over HTTP (M3), solar divert, export reserve, battery.
- Detecting the vehicle's phase count; per-meter or per-country rules.
- The measured voltage itself, its range and its lack of expiry (`m2-grid-voltage`, owner); no rule here rejects a voltage.
- A configurable safety margin: the user sets limits with their own margin (owner).

## Decisions

### D1. Where it runs and which crates
- **Core 1, inside the `Charger`.** The cap must reach the resolver in the turn that sees the reading; the resolver already runs there. Each turn core 1 hands the charger the MQTT snapshot it already takes (A17b) and the shedding settings (a level, D8). No new task, no cross-core channel, no second snapshot.
- **Crates:**
  - `evse-core` (no_std): a new `shedding` module (settings type, grid inputs of D2, limits, EV current range, cap, fallback, rise filter, reasons), `constraints` (cap source), `charger` (wiring, state). All pure, time injected. `grid::VoltageSelector` is not touched.
  - `api`: `Quantity` sixth slot in `dispatch` with its retained rule; the installer shedding resource; state rendering; `api/openapi.yaml`.
  - `config`: installer record v3 (D8), `mqtt` record v3 (D9), validation, jobs.
  - `firmware/esp32`: glue only (subscribe the sixth topic, pass the whole snapshot, the `configured` bits, publish the shedding settings cell, route); `MAIN_BYTES` stays (D12).
  - `web-ui`, `docs/`, `tools/nova-nvs` (provision flags), `tests/l2`.
  - Not touched: `rapi`, `nvs-map` (with D8 option B).
- **One entry point.** `Charger::observe_grid(rev, configured, &[Option<RawReading>; Quantity::COUNT])` replaces `observe_grid_voltage(rev, reading)`: it feeds the voltage selector and the link as today, then the shedding inputs, all with one rev from one snapshot. `configured` says which topics Nova subscribes to, one bit per quantity (A26). `ReadingCells` keeps it: `settings_changed(configured)` sets it with the rev in one critical section, the boot sets it before core 1 starts, and it is 0 when MQTT is disabled, unconfigured or unreadable. The array is passed by reference: `evse-core` does not know `api`'s `Snapshot` (A17b).
- **Two steps, two clocks (A6).** `observe_grid` only stores readings and compares receive times with each other. Freshness, cap, filter and fallback are computed in `Charger::evaluate`, with the `now_ms` of the input call that follows. `resolve_now` stays pure: it reads the result `evaluate` stored.
- Rejected: a shedding task on core 0 publishing a cap to core 1 (an extra hop and a second staleness to bound); computing in `api` (not no_std-pure for the resolver).

### D2. Grid inputs and their states
**Shape (reworked by review 0.6).** The `shedding` module owns `[GridInput; 4]` (`GridPower`, `GridCurrentL1..L3`), the dynamic limit as one `Option<u32>` (W), the last rev and the `configured` bits. `GridInput` holds:
- `newest`: the newest valid live reading (value, receive time), with the lowest and the highest EV current around it (D4.1);
- `first_ms`: the receive time of the first reading of the current **run**, an unbroken sequence of valid live readings;
- `ended`: `None` while the run holds, else `Never`, `Stale` or `Error`;
- the retained value, if any, with its highest EV current.

About 48 B each. The status is computed, never stored:

- `missing` when its `configured` bit is 0; `error` when `ended` is `Error`; `waiting` when `Never`; `stale` when `Stale`;
- with a run in progress: `live` when `newest − first_ms` ≥ 5000 ms, else `waiting`.

A run ends as `Stale` when `now_ms − newest` exceeds the refresh delay (judged in `evaluate`), or when the next reading was received more than the refresh delay after `newest` (judged in `observe_grid`, so the outcome does not depend on when turns run). A meter that reports more slowly than the refresh delay is therefore never `live`. A new valid live reading after an ended run starts a new one with `first_ms = newest`. A reading already seen (same receive time and value) changes nothing: an ended run never restarts from the cell's old reading.

*Rejected:* one generic tracker for every quantity, the voltage included (the voltage has the opposite rules: no expiry, no N1, retained never kept; it would reopen code that passed its safety review); a second selector type per quantity (four copies of the same rules).

The snapshot is read before the clock (A6). One call evaluates with the previous turn's time (`hold_local_resume`, during a factory reset), so a receive time can be a little ahead of `now_ms`: up to 1000 ms ahead its age is 0 (counting it as stale would end the run and pause the charge for nothing), beyond that it counts as stale.

| Status | Meaning | Lifts a fallback? |
|---|---|---|
| `missing` | its topic is not configured | no |
| `waiting` | no valid live reading since boot or the last rev change; or a run in progress that does not meet N1 yet | no |
| `live` | N1 met and the newest valid live reading is at most the refresh delay old | yes |
| `stale` | the newest valid live reading is older than the refresh delay | no |
| `error` | the latest live reading is a payload error or outside the plausible range | no |

- **Valid live reading:** `Received::Live`, `value_milli` `Ok`, inside the plausible range (D-table). A new one is detected by a receive time later than the kept one, or the same time with another value (I5 allows equal times).
- **A meter that publishes only on change** stays `live` only while two messages are never further apart than the refresh delay; otherwise it falls back, and N1 then needs two changes within one delay. That is the owner's rule (freshness has no meter-specific case): the meter must also report at a fixed interval. The user documentation says so, and recipe A is corrected (A25, tasks 0.8 and 7.2).
- **N1:** after `waiting`, `stale` or `error`, an input becomes `live` only with two valid live readings whose receive times are at least `N1_SPAN_MS` = 5000 ms apart, the newer within the refresh delay. A broker or zigbee2mqtt replay burst arrives within milliseconds, so it never meets N1 alone.
- **Errors fail at once** (owner, Q4). A live payload error or implausible value on a needed input closes it (`error`) in the turn that sees it: the source says it is broken, and I2 forbids reporting the earlier value as the latest.
- **Retained power and currents lower only (owner, Q5, 2026-12-21).** A retained reading never changes an input's status: it never makes it `live`, never refreshes it, never counts toward N1, so it never lifts a fallback or a pause. It is kept beside the status as the input's *retained value* while it is the newest reading of its quantity in the rev (a later valid live reading, a rev change or a restart drops it), and feeds only the lowering term of D4.7. Readings reach the cells retained only with "use retained values" on (m2-mqtt-client I1), so with the option off nothing changes.
- **A longer refresh delay never revives an input.** A run that ended stays ended: an installer who raises the delay while the input is `stale` still waits for N1 (INV3).
- **Only the latest reading of a turn is seen** (one cell per quantity). A live reading replaced before the next turn (≤ 500 ms) is missed: the kept time is then older, which is safe. An error replaced by a valid value within a turn is missed too: accepted, the source is sending values again.
- **The dynamic power limit (`GridPowerLimit`)** is accepted live or retained, never expires and needs no N1: it can only lower (min with the configured limit). A payload error or an implausible value (outside 0..=500,000 W) keeps the last valid value (owner, Q12, 2026-12-22), so a Home Assistant restart does not lift a lowered limit; to lift it, publish a higher number. No valid reading since boot or the last settings change reads as absent: the configured limit applies.
- **Rev change (S4):** every kept value, time and status of the rev is dropped; every needed input goes back to `waiting` (fallback until N1). The cap in force stays, to lower only (safety review M3): dropped, a cap of 3 A with the fallback `min` became 6 A and lifted a pause with no fresh data.
- **Per-input independence:** refreshing one quantity never refreshes another (the upstream bug of audit §2.3).

### D3. Limits, activity and needed inputs
- **A limit that is set needs its topics (owner, F1, 2026-12-22).** A limit that cannot be checked is not ignored: an installer who typed one relies on it. A needed topic that is not configured makes its input `missing`: fallback, reason `input_missing`, even when the other limit is checked by live readings. The live inputs still lower the cap meanwhile (D5). A limit that is not set needs nothing. The first rule took a limit as active only with a topic, and dropped the other in silence.
- **Power limit** (W): needs the power topic. Effective limit = min(configured, dynamic when present). Unit: whatever the power topic carries (VA or W); Nova treats it as power. Power semantics: total house grid power including the EV, positive import, negative export (m2-mqtt-client D4). A dynamic limit without a configured power limit is not used: it only lowers one that is set, and needs nothing by itself.
- **Current limit per phase** (mA): needs L1 on a single-phase charger (L1 means "the phase the charger is on", owner), L1 to L3 on a three-phase charger.
- **No topic at all for the limits that are set**: fallback with reason `no_source` (the 2.7–2.9 condition: stale data, safe behaviour, visible fault), with no input shown and `power_limit_w` null. It covers MQTT disabled and the MQTT record absent or unreadable, whose `configured` bits are 0.
- A phase-count change changes the needed set at once; inputs already followed keep their status (every quantity is followed, needed or not), and the cap is recomputed from the kept readings with the new count.

### D4. The cap computation
Integer, i64 intermediates, every division rounded toward the lower cap. `n` = installer phase count (1 or 3); `V_mV` = the effective voltage in force this turn (measured or nominal, A17).

1. **EV current range.** A reading includes the EV current of when the meter measured it. `$GG` may lead it (meter, Zigbee and HA delay, A23) or lag it (block means of about 1.1 s and 1 s polling, about 3.3 s at worst). So each reading keeps a range:
   - what Nova records at every turn: `min($GG, commanded current)`, where the commanded current is what Nova last decided: 0 during a pause and its dwell, 6 A from the moment the link is down (D7), although the link keeps the older target. With no `$GG` value in the last 2500 ms (`$GG` silent), the lowest is 0 and the highest is `min(last valid $GG, commanded current)`, 0 if there never was one;
   - `I_low` = the lowest value recorded from 10 s before the receipt until the next reading; `I_high` = the highest from 7 s before the receipt until the next reading;
   - memory: the lowest and highest value of each second over 10 s, about 100 B.
2. **Cap of one input**, for an EV current `I`:
   - power: `I + floor((P_lim_mW − P_grid_mW) × 1000 / (V_mV × n))`: the EV's own current plus the power headroom turned into current. Exported power (negative) adds headroom;
   - current of a phase: `I_max_mA − max(0, |I_x_mA| − I)` (a breaker sees the magnitude; clamping keeps the cap ≤ the limit when a meter's sign is unknown), with no voltage in it.
3. **The cap in force** is one number that lasts, and every turn moves it only as far as the readings prove. `low` and `high` are the lowest cap of the needed inputs, with `I_low` and with `I_high`:
   - **fall at once:** to the cap with `I_high` of any input whose newest reading is over its limit now (grid power above the effective power limit, a phase above the current limit). While Nova holds the charge paused (commanded current 0), every fall is at once: the EV current is known;
   - **fall after 7 s:** to the highest `high` of the last 7 s (nothing is overloaded then; `$GG` has the time to catch up). While `$GG` is silent, `high` uses at least the commanded current here, so a vehicle that ramps unseen loses nothing;
   - **rise:** to the lowest `low` of the last max(W, 7 s), W the rise filter (D6), and only with every needed input `live`. A fall wins over a rise;
   - it starts without a value (no cap) when Nova starts or shedding is enabled; the fallback `min` or `stop` lowers it to 6000 mA at most (D5); nothing else resets it. Until it has a value (at most 8 s, after enabling only) the `LoadShedding` cap is absent.
   - With a steady vehicle `low` = `high`, and the cap is the plain formula.

   *Why this shape.* The first draft used the lowest EV current for falls too: a vehicle starting at its cap paused itself without end at a constant house load (review 0.6: up to 12 pauses in 400 s). Review 0.6 answered with a range, plus a pending and a settled reading per input. The safety review found that rule wrong in three ways, all confirmed by a new simulation: a `$GG` value too high, or a vehicle above its pilot, left the house over the limit for ever (H2: 98 % of the runs with `$GG` 10 % high); a vehicle that stopped while `$GG` was lost gave a cap up to its whole current too high (H1); each partial decrease reopened the 10 s wait (M1). This rule replaces it: recording `min($GG, commanded)` settles H2, the bounds without `$GG` settle H1, the shorter window for falls settles M1 without the extra timer. The two readings per input, the start case and the separate filter stage are gone.

   *Comparison* (host simulation, a script, not the code: single-phase, limit 9,000 W, rise filter 0 and 60 s, `$GG` as block means polled each second, vehicle reaction 0.2 to 3 s, ramps from 0.5 A/s to instant, 300 runs per cell). "Several" = four house changes within a minute; the time runs from the last change until the grid stays under the limit, mean / worst in seconds:

   | Meter, delay | Pauses at a constant load, both | One change, review 0.6 | One change, this rule | Several, review 0.6 | Several, 0.6 + the proposed fixes | Several, this rule |
   |---|---|---|---|---|---|---|
   | on change, else 30 s; 2 s late | 0 | 7 / 13 | 7 / 13 | 26 / 50 | 15 / 43 | 12 / 57 |
   | same, 10 s late | 0 | 15 / 22 | 15 / 22 | 23 / 82 | 10 / 41 | 9 / 27 |
   | every 1 s, 2 s late | 0 | 6 / 12 | 6 / 11 | 11 / 38 | 6 / 20 | 6 / 20 |
   | every 10 s, 2 s late | 0 | 11 / 19 | 11 / 19 | 20 / 68 | 9 / 16 | 9 / 16 |
   | every 15 s, 2 s late | 0 | 14 / 25 | 14 / 25 | 15 / 51 | 12 / 21 | 12 / 21 |

   | Disturbance (on-change meter, 2 s late) | Review 0.6 | This rule |
   |---|---|---|
   | `$GG` 10 % or 0.6 A high | over the limit without end in 98 % or 69 % of the runs | as with an exact `$GG`; with a meter 10 s late, over in brief steps |
   | `$GG` 10 % low | about 1.8 A less charge; near 6 A it can pause and resume | same |
   | vehicle 0.6 A above its pilot | over without end in 68 % | at most 138 W over; near 6 A it can pause and resume |
   | vehicle at 10 A at most | no pause | same |
   | `$GG` lost for 3 to 9 s | no pause | same |
   | controller reboot with `$GG` lost for 12 s | over the limit for up to 42 s at a constant load | never over |
   | no `$GG` at all, constant load | 5 pauses in 400 s | no pause; rises are smaller, and each overload pauses the charge |
   | vehicle at 10 A, `$GG` silent, one overload | not run | under the limit after 9 s on average, 37 s at worst (140 s on average with the commanded current as the highest, safety re-check N1) |

   *The price.* Pauses after a large house change are a little more frequent (0.05 against 0 per change at 2 s of delay, 0.23 at 5 s, 0.45 at 10 s): Nova lowered too much, and resumes after the dwell. A second change hidden by the vehicle's own decrease waits for the next report, up to 30 s with an on-change meter: no rule can see it earlier. The slowest vehicle ramps (about 1 A/s) can cost up to 3 A until the filter lets the cap rise again, more when `$GG` is lost during the ramp (INV16).

   **Worst times for the owner's kind of meter** (a change above 100 VA reported within 2 s, else every 30 s; 0.3 to 2 s late; filter 60 s; 4,000 runs per line, over the limit after the last change):

   | | Mean | 95 % of the cases | Worst |
   |---|---|---|---|
   | Power limit, one appliance | 5.5 s | 8.4 s | 12.4 s |
   | Power limit, four changes within a minute | 12 s | 40 s | 57 s |
   | Current limit with currents that arrive late (A23), one appliance | 35 s | 38 s | 42 s |
   | Current limit with late currents, four changes | 36 s | 40 s | 78 s |

   *Formulas* (P = the longest time to the report that shows the change, D = the meter chain's delay, F = the time the vehicle takes to follow, 2 to 10 s): one appliance and a steady vehicle, at most P + D + F + 1 s (held in 60,000 runs). Several changes close together, about P + 3 × (D + F) + 40 s at most: an envelope found by simulation (the re-check saw 21 of 20,000 runs above + 20 s, by up to 17 s), not a proof. A dead meter: the refresh delay + 1 s with `stop`, plus the vehicle's reaction.
   - **Meters more than 5 s late.** Beyond 7 s of delay a decrease can count twice (a needless pause); beyond 10 s a rise can be too high, by up to the vehicle's own current, until a right reading arrives. The rise filter covers it while W is longer than the delay: at 30 s of delay, no overload to speak of with W = 60 s (95 W), up to 3,700 W with W = 0.
   - **Late currents (A23)** are that case, with a fresh age that hides it. Compared with the power limit of the same meter: over the limit for 35 s instead of 5.5 s after one appliance, 83 s instead of 12 s in 340 s of random appliances, and more needless pauses (0.37 against 0.01 per run); with W = 0, a rise up to 5,000 W too high. When both limits are set, the lower cap wins, so late currents also pause a charge that the power limit allows. No meter-specific rule: the user documentation recommends the power limit alone when the meter updates currents later than power, and a rise filter longer than the meter's delay.
   - Rejected: the 0.6 rule with a gap rule, a clamp and an "over for 10 s" timer (same results, two more states per input); the highest current as the commanded one alone (a vehicle under its pilot then needs several readings to come down); a window under 5 s for falls (more pauses); keeping `P_house = P_grid − V × n × I_ev` (a voltage change between two power readings then also scales the EV's own current, up to 11.8 A from 400 V to 230 V at 16 A).
4. **Why the EV term is added back:** with the voltage right, the computed cap does not depend on whether the EV draws now, so pausing or resuming the EV does not move it: no self-induced thrash (INV11). With a wrong voltage it moves by `I_ev × (1 − V_true / V_used)` (D4.6).
5. **Single-phase vehicle on a three-phase charger** (owner decision 6): the `× n` overstates the EV's power, so one step under-reduces; the next reading sees the remaining excess and the cap falls again. The error shrinks by a factor 2/3 per new reading received once the vehicle has been steady for 7 s, and each step removes at least 1 A since the target is floored to whole amps; it converges, as tested by INV10 on a simulated plant. On L2/L3 the current estimate subtracts an EV current not drawn there: those phases get a too-high cap, which is harmless because the EV does not draw on them.
6. **Voltage (archived condition: any value in 80–480 V).** Shedding uses the effective voltage unchanged (owner, Q10), never rejects one and never falls back because of it. The "±10 %" of the first draft was wrong: with no expiry and an 80–480 V range, the voltage used can be far from the true one. What it does, with `r = V_true / V_used`:
   - It scales the headroom only. At zero headroom the cap is the EV's own current at any voltage (INV15), and the current limit never uses it. Each new power reading then corrects the previous step: an error `e` against the limit becomes `e × (1 − r)`.
   - **Voltage too high (`r` < 1): slower, never over the limit by itself.** A reduction is too small and is finished by the next readings; a rise is too small. A charge can stay paused although there is room.
   - **Voltage too low (`r` > 1): the dangerous side.** A rise goes too far, by `(r − 1)` times the headroom, until the next power reading. Near `r` = 2 the correction is as large as the error, or falls under 6 A and pauses the charge: it no longer settles. The rise filter does not help after a stop (Q9), so the charger can alternate between a pause and an overload, about one cycle per 30 s dwell.

   Host simulation of the formula (2026-12-22, a script, not the code: single-phase 230 V, house 5,000 W, limit 9,000 W, 32 A maximum, one step per meter reading, each more than 10 s after the vehicle's last change, no rise filter; task 3.12 repeats it on the code):

   | Voltage used | Reduction from 32 A, 3,360 W over the limit: excess after each reading | Restart from a pause: grid power against the limit |
   |---|---|---|
   | 230 V (right) | under after 1 reading | 17 A, 90 W under |
   | 400 V (line to line) | 1,290, 370, 140 W, then under at the 4th reading | 10 A, then up to 16 A; never over |
   | 253 V (stuck 10 % high) | 140 W, then under at the 2nd | 15 A, then 17 A; never over |
   | 207 V (stuck 10 % low) | under after 1 | 19 A: 370 W over for one reading, then 17 A |
   | 120 V or 80 V | pause | 32 A: 3,360 W over for one reading, pause, and again, without end |

   How the low side can happen: a US split-phase site (240 V charger) whose meter topic carries the 120 V of one leg, which our own "line to neutral" advice suggests; a topic that stopped during a supply sag (no expiry); a wrong topic. A single live replay (Home Assistant restart) of such a value also raises the cap without N1, because the voltage has no N1.

   **Rule (owner, Q11, 2026-12-22): the measured voltage alone, whatever the configured one.** Taking the lower of the caps computed with both was proposed and rejected: the real voltage often falls well under the configured value (220 V on a 240 V setting), and Nova would then calculate with the configured value instead of the measured one. The low side of the table stays an accepted risk (R9): the user is responsible for the topic, the state shows the voltage and its source, and the user documentation warns about it (task 7.1). Also rejected: the lower of the two voltages, which gives a higher cap for a rise.
7. **Retained lowering term (Q5).** Each needed input that has a retained value gives its own cap (D4.2), with the highest EV current recorded in the 7 s before its receipt. The `LoadShedding` cap is `min(cap in force, every retained cap)`: the cap in force itself never sees a retained reading. Consequences:
   - S3 holds by construction, at every turn (a minimum on the output). The voltage does not break it: a retained voltage never becomes the effective one (A17);
   - at boot with the option on, a retained high load lowers the cap at once while the fallback still applies (S5 unchanged);
   - a retained low load leaves the cap in force (fallback included) untouched: it never raises or lifts anything;
   - after a reconnect while charging, the replayed value usually contains the EV's own current, which the term adds back, so a fresh replay does not pause the charge by itself. An old replay can lower too much until the next live reading of that quantity replaces it (R8);
   - the live reading that replaces it lowers the cap in force on its own, even while its input is still `waiting` (D5), and in the same turn during a pause (D4.3), so one live message never lifts the pause that a retained high load held, not even for a Resume press that skips the dwell (safety review M2, re-check L2). Only a valid live reading replaces a retained value: a live error leaves it.

### D5. Fallback, cap state and reasons
| Situation | `LoadShedding` cap | Reason |
|---|---|---|
| Shedding disabled | absent | none |
| Every needed input `live` | `Fresh { cap in force }` | none |
| Fallback `min` (any needed input not `live`, or `no_source`) | `Stale { cap in force }`, lowered to 6000 mA at most | `no_source`, `input_missing`, `input_stale`, `input_error`, `waiting_readings`, `settings_unreadable` |
| Fallback `stop` (same causes) | `Stale { 0 }` on the output; the cap in force is lowered to 6000 mA at most | same |
| Any of the above, with a retained cap (D4.7) lower | its value, same state (`Fresh` or `Stale`) | as above, plus `retained` on the input |

- **One mechanism to pause (review 0.6).** Every shedding pause is a cap below 6000 mA, which closes "below minimum current"; the binding cap is `load_shedding`, so the state and the UI lead with shedding. The first draft also closed a `load_shedding` gate for the fallback `stop`: a second way to say the same pause (A28), in the last free bit of the gate set. Removed.
- **Shedding stop:** the output before the retained term is below 6000 mA: a cap in force below 6000 mA, or the fallback `stop`.
- **The fallback only lowers the cap in force,** to at most 6000 mA. The 0 mA of `stop` is on the output only, so an installer who changes `stop` to `min` while the meter is dead gets 6 A, not 0 for ever (re-check N2). The cap in force holds across a rev change, so neither ageing nor a new MQTT setting raises the result.
- **During a fallback the cap cannot rise, but it still falls** (D4.3) from the inputs with a run in progress, `waiting` ones included: the first live reading of a high load holds the pause (M2). Such a cap stays until every needed input is `live`: with `min` and a meter slower than the refresh delay, or one that died, a single high reading keeps the charge paused instead of at 6 A. Safe; the UI then says that the last readings left no room and that Nova waits for the meter (re-check L3).
- With several causes, the reason reported is the first of: `settings_unreadable`, `no_source`, `input_missing`, `input_error`, `input_stale`, `waiting_readings`.
- The fallback applies within the refresh delay + 1000 ms of the last valid live reading (A7: a turn at least every 500 ms); an error within 1000 ms of its receipt.

### D6. Rise filter (owner Q9, 2026-12-21: a restart never waits for it)
- Rule: the cap in force rises only to the lowest `low` (D4.3) of the last W s, and of the last 7 s when W is shorter: a value that every reading of the window allowed. Falls never wait for it. With W = 0 a rise still takes 7 to 9 s, the time `$GG` needs to catch up.
- **Shedding stop:** the ring is cleared at each turn. While every needed input is `live`, the cap in force is `low`, up or down, so the stop ends at the first turn that allows 6000 mA or more. The restart is gated only by N1 (after a fallback) and Nova's dwell and minimum off time (D7), at the cap computed from fresh data, never by W. The relay is open, so the EV current is known (0) and `low` is exact. During the dwell (at least 30 s) the cap still falls as in D4.3; rises after the resume wait W from the end of the stop.
- Fallback `min` at 6000 mA is not a stop: the ring takes the cap in force at each turn, the charge continues at 6 A and, when data returns, rises through the filter.
- **Bounded memory:** a ring of 9 buckets (bucket number u32, minimum u32: 72 B), each `max(W, 7) × 1000 / 8` ms wide; the window minimum is the minimum of the buckets of the last 9 numbers. A rise therefore waits between W and 1.125 × W, never less. The highest `high` of the last 7 s uses 8 buckets of 1 s (36 B); a bucket not reached yet counts as no limit. Rejected: an exact monotonic deque (memory bound by the reading rate, unbounded under a flood); a one-value "stepped" filter (up to 2 × W lag, a setting that does not mean what it says).
- A change of W restarts the ring with the cap in force (no rise sooner than the new W). Disabling shedding drops the cap and both rings.

### D7. Resolver integration and anti-thrash
- `CapSource::LoadShedding`, last in tie order (existing ties unchanged), `CAP_COUNT` 6, API name `load_shedding`. `Inputs` gains `load_shedding: CapState`, set by the charger from the shedder like `firmware_update` today (`charger/mod.rs:953-965`). No new gate (D5).
- **Thrash bounds (re-checked for Q9):** a shedding pause is a Nova gate pause. A resume needs every gate open for the dwell (30,000 ms) and `MIN_OFF_MS` (30,000 ms) since the relay may have opened; both run in parallel from the pause, so a full pause-resume cycle lasts at least 30 s, not 60 s as the first draft claimed (INV12). The dwell is the hysteresis: a load that crosses the limit more often than every 30 s keeps the charge paused rather than cycling it. Adding the EV term back removes self-induced cycling (D4.3, INV16), with a voltage not far below the true one (D4.6). The rise filter no longer delays restarts (D6). If 30 s cycles prove too frequent at L3, a longer dwell for shedding pauses is a later, separate decision.
- **Pause at low load (m2-mqtt-client S6):** a pause can bring the house below a meter's report threshold, so it reports only at its periodic interval. The default refresh delay (90 s) exceeds the owner's 30 s interval with margin; the user owns the setting (owner). Tested at L1 and L3 (INV13).

- **With the other pauses** (review 0.6; existing rules of `charge-control`, tested in task 3.10):
  - *User pause, mode Off:* both stay on top of a shedding stop. A resume command during the stop is refused (409 `gate_closed`) and the user pause stays: the user resumes once shedding allows it. Off then Normal during the stop is accepted, and Nova resumes its own pause after the stop and the dwell.
  - *Debug console:* an installer's console `$FE` during a shedding stop can close the relay for a moment before Nova pauses again (at the next state reading). It is the existing rule of `debug-console` for every gate, for an installer at the unit only.
  - *A resume decision not yet sent* is cancelled by a shedding stop, as by any closing gate; an external stop it had ended stays.
  - *Comms loss:* the minimum of both caps. A long cut can lower the shedding cap too: the commanded current becomes 6 A while the controller keeps its own (say 26 A) until its heartbeat fallback, so a reading over the limit in that time gives about 6 A. After the resync the cap rises again after W. No pause comes from the cut alone. A stop cannot be sent while the link is down: the controller holds its heartbeat fallback, 6 A.
  - *Update hold:* its gate and shedding both pause. The upload stops MQTT, so after a failed upload the inputs may be stale: fallback, N1, dwell.
  - *Hand-over note:* a shedding stop confirmed by the controller qualifies like any closed gate; after the update Nova resumes after N1 and the dwell.
  - *A restart without a note* (installer restart, crash, power cut of Nova alone) during a stop finds the controller asleep: an external stop, resumed only by the user (R10).

### D8. Settings: storage and apply
Owner decision: required, installer-only shedding settings, never in the `mqtt` record (except the dynamic topic, D9), stored then applied without a restart. **Decided (owner, Q1, 2026-12-21): option B, the installer record v3.**
- **Option A, a new record kind 8.** Costs: a new map code proved against every damage rule (A13), `Keys` widened past `u8`, `ROLLBACK_KINDS` extended, and a required kind with no item yet re-opens the first-recovery-rule residual that m2-mqtt-client solved for MQTT only by exempting it (A13): a required kind can be neither exempted (a double fault would silently lose shedding) nor required before its first item (a cut in the first collection after the mark latches the unit). It needs a probe like m2-mqtt-client 0.4 plus new map rules. Risk: flash-format safety path.
- **Option B, installer record v3 (chosen).** `InstallerV3 { v2: InstallerV2, shedding: SheddingV1 }` (postcard nests inline, A31 of m2-mqtt-client), about 20 B more. It is the kind the 2.7–2.9 condition itself named ("a required kind (the installer record)"). Costs: none in `nvs-map`; the installer record is already required, gates the mark, and when unreadable gives 0 mA, so charging is already blocked (A14). Two resources (limits and shedding) write one record, serialised by the existing installer job (a second PUT while one is staged: 503 `busy`). Before the mark a v2 record is rewritten in v2 (A15), so a shedding PUT before the mark is 409 `image_not_confirmed`.
- **Chosen: B** (owner, Q1). Option A is not built.
- **Fields (`SheddingV1`):** `enabled` bool, `power_limit_w` u32 (0 = none), `current_limit_ma` u32 (0 = none), `refresh_delay_s` u16, `fallback` u8 (`stop` 0, `min` 1), `rise_filter_s` u16. Bounds in the table below.
- **Absent installer record** (fresh unit): shedding disabled; charging is blocked anyway until commissioning. Residual, accepted: if a flash fault ever makes the map lose the item itself, the next boot reads it as absent, so the installer who stores the limits again must also turn shedding on again, with no warning. Charging stays at 0 mA until then. **v1/v2 record:** shedding disabled, no warning.
- **Unreadable record** (review 0.6): the existing 0 mA, and shedding reads as **enabled with no limit set**, fallback `stop`. Validation refuses that value in a PUT, so it only means "settings lost"; the reason is `settings_unreadable`. Without it, storing the limits again after the damage would write shedding disabled, and the charge would run unprotected with no sign of it. A limits PUT stores it as it is: charging stays paused, across restarts, until the installer stores the shedding settings again. Before the image mark that limits PUT is refused (409), as the v1 fallback format could not carry it.
- **Order:** a shedding PUT with no installer maximum accepted yet is refused with 409 `limits_not_set`, a new error code: an installer write in that state is a commissioning, which also writes the user limits (A29).
- **Installer jobs:** each write carries the accepted maximum and phase count (an unsaved decrease included, which it then saves) and the shedding settings in force. Before the mark, a job is written in the version read, 1 or 2; today's code tries only the current version and v1, so with v3 a three-phase unit would refuse a decrease of its maximum (A29).
- **Apply:** after a successful store, the config task writes the settings and a revision into a cross-core cell (`SHEDDING_SETTINGS`, one critical section); core 1 reads it at the start of every turn (a level, like the update hold). Its initial value is "enabled with no limit" (fallback `stop`); `control::build` writes the boot value from the `ConfigManager` before core 1 starts, so no turn ever runs with shedding silently off. Applied within 1000 ms of the store (A7). A failed store applies nothing (503 `storage_error`). A limits PUT keeps the stored shedding fields and a shedding PUT keeps the stored maximum and phase count.
- **Wear:** writes only on installer PUTs, as the installer record today: a few per year. Readings and shedding state: 0 writes (INV9).
- **Phase count not chosen by the installer** (found by group 2, main spec `config` "A phase count not chosen by the installer is marked defaulted"): a shedding PUT is refused with 409 `limits_not_set` while the count is defaulted (v1 record), as while no installer maximum is accepted. A limits PUT always carries a count, so it lifts the refusal, and a v3 record always holds a chosen count (the encoder refuses a defaulted one). So shedding with a limit never runs on a defaulted count, and `n` of D4 is always the chosen one. The "settings lost" value has no limit: it gives the fallback whatever `n` is.

### D9. MQTT: the sixth topic
- `Quantity::GridPowerLimit` (W, thousandths: mW), `COUNT` 6. Topic field `grid_power_limit_topic`, optional, in the `mqtt` record (owner).
- **Record v3:** `MqttV3 { v2: MqttV2, grid_power_limit_topic: String<52> }`. v1 and v2 read the topic as empty. With every field at its bound the record is 550 B (A12).
- **Record size: `MAX_RECORD_LEN` 512 → 560 B** (owner, Q2, 2026-12-21: raise the limit if there is margin; probe 0.5, 2026-12-22: there is). 550 B with every field at its bound, 10 B reserved for M6's TLS fields. Each topic keeps 52 B with no combined rule.
  - Costs [L1]: `RecordBytes` 516 → 564 B (manager write op, the boot load's slots on the heap, freed after boot), about +96 B on the encoder's stack, +96 B in `RecordMap`, +432 B of statics in all over 0.3's layout P.
  - Map [L1]: no `nvs-map` source change; seven records at the limit take 4,032 of a page's 4,088 B (holds up to 570 B); damage and power-cut tests pass at 560 B; wear 0.0103 erases per write at worst, as at 497 B, for a bound of 0.011.
  - Downgrade: see Migration.
  - Rejected: a combined bound of 264 B for the six topics at 512 B (the fallback, not needed); shorter per-topic bounds (the owner kept 52 B in Q5 of m2-mqtt-client); the topic in the installer record (couples the MQTT task to a second record, and contradicts the owner).
- **PUT semantics:** an absent `grid_power_limit_topic` keeps the stored one (as the password), an empty string clears it: a client that does not know the field never removes a limit that only lowers.
- **Retained rule:** a retained message on the power-limit topic always reaches its cell, marked retained, whatever `use_retained` (I1 amended for this quantity only); I13 still applies. It can only lower the effective limit.
- **Spec `mqtt`, "MQTT never acts on the charger"** is reworded (A24): the client still never acts; the control turn does, on readings, by the rules of `grid-measurement` and `load-shedding`. Its structural test stays as it is.
- Cost: one more cell (16 B) and one more `live_stored` counter (4 B), one more live-seen bit; one more SUBSCRIBE at connect.

### D10. API
- `GET`/`PUT /api/v1/installer/shedding` (installer session): the `SheddingV1` fields as `enabled`, `power_limit_w` (null = none), `current_limit_ma` (null = none), `refresh_delay_s`, `fallback` (`stop` | `min`), `rise_filter_s`. PUT is the whole document (an absent field is 400 `invalid_body`). 422 per field, 409 before the mark and before the installer limits are set, 503 `busy`/`storage_error`.
- State: `limits.caps.load_shedding` holds the cap (its only place); a `shedding` object: `state` (`off`, `active`, `fallback`), `fallback` (`stop`/`min`, when in fallback), `reason`, `power_limit_w` (effective, dynamic included, or null), `inputs` (per needed quantity: `status` of D2, `value_milli`, `age_ms`, and `retained` when its retained value is in use). `installer.shedding_rev` like `limits_rev`; the configured settings stay off the stream. Removed by review 0.6: `cap_ma` (a copy of the cap) and `computed_ma`.
- The installer MQTT resource reports the sixth topic and its reading.
- To keep `api::state::Snapshot` small on the main stack (A20), the per-input view lives in its own cross-core cell written by core 1 at publish and rendered by its own non-inlined function; `Snapshot` grows by the cap entry and a few status bytes only. Task 0.3 measures it.
- Additive within v1 (`api_version` unchanged before release).
- State buffer 2,048 → 2,688 B (task 4.3): the widest document is 2,613 B (every input retained, all warnings, type-wide values); the per-input view stays in the state. The buffer is on the heap, once per open stream and once per reply; an event-stream upgrade takes no reply buffer beside the session's (D12, "Uploads beside streams").
- Settled with the contract (4.1): `inputs` holds only the needed inputs; `value_milli` and `age_ms` are those of the newest reading of the input, so the retained one while `retained` is present, and null without a value or on an error; `retained` is only ever `true`; before the image mark, `image_not_confirmed` wins over `limits_not_set`.

### D11. UI and user documentation
- Settings → "Load shedding" replaces the placeholder (installer, PIN): the settings with one-line help and examples; the live status: each input with its value and age, the cap, the fallback and its reason in plain words.
- The MQTT section gains "Power limit (optional)"; on a single-phase unit the L1 field is labelled "Phase the charger is on".
- Charge screen: the banner names load shedding when it binds or pauses ("Paused: no recent meter data" rather than "input_stale").
- `docs/load-shedding.md`, for a non-technical reader: what it does, the settings with worked examples, what happens when data stops, how to choose the refresh delay, and that the meter must send its value at a fixed interval even when it does not change. `docs/mqtt-meter-recipe.md` gains the dynamic-limit topic, and loses two sentences that become false: that readings other than the voltage are only displayed, and that the voltage "never changes the charging current". It says to publish the voltage the charger itself is supplied with (240 V on a US 240 V charger, not the 120 V of one leg). The UI hints `installer.voltage_hint` and `mqtt.use_retained_hint` follow.
- A readability review by a fresh agent briefed as a non-technical reader, then the owner (tasks 7.x).
- **UI budget (owner, Q6, 2026-12-21):** raised from 92,160 B to 102,400 B (the `web-ui` and `http-server` deltas, `ui_pack.rs`; task 6.0); about 11,200 B left before this change at the zlib-9 line (A18). The main spec `http-server` states the same budget, so it gets a delta too.
- **User documentation in English only** (owner, Q7). UI texts stay in the EN and FR locale files, as every UI text.

### D12. Budgets
| Item | Estimate | Check |
|---|---|---|
| `release esp32` flash | 1,215,360 B now (A19); +20 to +30 KB (shedding module, resource, UI strings); change cap +30,000 B, i.e. `NOVA_SIZE_GATE` = 1,245,360 | tasks 4.4, 8.1 |
| Record size (Q2) | 560 B: +432 B of statics, about +96 B on the encoder's stack, +48 B per record held at boot | measured, 0.5 |
| Statics, classic chip | `Charger` +~500 B (grid inputs ~192 B, EV window ~100 B, two rings ~108 B, settings ~24 B, cap and state ~80 B; 450 B were probed); `MQTT_READINGS` +20 B; config copies of `MqttSettings` +2 × 56 B and of the shedding settings +2 × 24 B; `SHEDDING_SETTINGS` ~32 B; per-input view cell ~120 B; total about 850 B, about 950 B with the raise | task 0.3 (probe), 4.4, 8.1 |
| Classic main-stack margin | `release esp32` 1,088 B and `test esp32` 1,104 B over the 32,768 B floor at the end of 4.4 (3,936 / 3,968 after 0.3a), once 1,280 B are given back to the heap for two streams of the larger state buffer. Kept at 1,000 B or more: a new static comes with the same number of bytes off `MAIN_BYTES` | measured, 4.4; 8.1; heap re-read at L3 in 9.1 |
| Main stack (bound 24,576 B) | L2, `test esp32s3`: 19,360 B with load shedding wired (18,016 after 0.3a); core 1 2,728 of 7,936 B. Layout P (plain) | measured, 4.4; L3 on the classic chip in 9.1 |
| Core-1 stack | the snapshot copy grows from 84 B to 100 B | 0.3 (control high-water) |
| Boot | since 0.3a the large boot values are built outside main's poll frame (6,800 B, was 17,504 B); it relies on `StaticCell::init_with` building in place, which the L2 stack bound watches | 0.3a |
| UI | 91,212 → 98.2 KB (zlib-9, load shedding included) under the raised budget of 102,400 B (Q6) | 6.5, measured 2026-12-22 |
| Flash writes | installer PUTs only, a few per year; readings 0 per day. L2: 0 `nvs` erases in 10 minutes of readings every second and a cap changing every minute (only `Energy` stores) | INV9, measured, 5.8 |
| Six topics, L2 (5.8) | main stack 19,360 B, 17,644 B in the flood (bound 24,576); core 1 2,728 of 7,936 B; flood with shedding active: RAPI gap 1,088 ms, an Off stored after 53 ms, 584 of 584 state requests answered 200, heap never under 61,480 B free | measured, 5.8 |
| State buffer (heap) | `STATE_BUF` 2,048 → 2,688 B (task 4.3, D10: the widest state document is 2,613 B): +640 B of session buffer per open stream (1,280 B at 2 streams, 2,560 B at 4) and +640 B per reply buffer in flight; the upgrade peak, the read cache's HTTP headroom and both upload reserves grew by 1,280 B (undone after the nightly of 2026-12-22, see below the table). Task 4.4 gives 1,280 B back to the main heap from the main-stack margin won by 0.3a | 4.3 (main-stack margin after it: `release esp32` 2,544 B, `test esp32` 2,560 B; `release esp32` image 1,238,944 B) [L1 size]; 4.4; heap at L3 in 9.1 |

**Uploads beside streams (nightly 51063002920 on 4ead4478, 2026-12-22: 503 `busy` beside 2 streams on the esp32s3 L2 image).** The larger state buffer was paid twice: less free heap (+640 B per open stream) and a larger need (+1,280 B, the upgrade peak held the state document in the reply buffer and in the session's buffer). An upload checks `free ≥ work block 5,544 B + reserve` in `Block::take`, once its own connection holds 4,432 B (request buffer 2,048 B, upload future about 2,384 B).

| At `Block::take`, B | Before (abd47617) | 4ead4478 | After the fix |
|---|---|---|---|
| Hot reserve / held need / full need | 42,981 / 49,485 / 61,773 | 44,261 / 50,765 / 63,053 | 42,752 / 49,256 / 61,544 |
| L2 esp32s3, 2 streams, hold not proven, MQTT off or yielded: free, margin | 63,544, +1,771 | 62,072, **−981** | 63,352, +1,808 |
| L2 esp32s3, 3 streams, hold proven, nothing else in flight: free, margin | 58,008, +8,523 | 55,896, +5,131 | 57,176, +7,920 |
| Classic, dual core, MQTT connected (yields), 1 stream, full need: free, margin | 80,128, +18,355 | 80,440, +17,387 | 80,440, +18,896 |
| Classic, same, 2 streams, full need | 74,592, +12,819 | 74,264, +11,211 | 74,264, +12,720 |
| Classic, same, 3 streams, full need | 69,056, +7,283 | 68,088, +5,035 | 68,088, +6,544 |

- L2 rows: derived from the measured `/debug/stats` rows, which are read while the stats request holds its own buffers (2,048 B and `STATE_BUF`). Classic "before" is the release image a9690e7, not abd47617: derived from its `HEAP periodic` lines on .147 (L3, 2026-12-21: 74,584, 69,048 and 63,512 B with the upload running, its work block back). The other classic columns are derived, not measured: `MAIN_BYTES` +1,152 B, 640 B less per stream, 200 B less for the rest (the L2 delta). The classic chip was never under its need; the single-core 4 MB board has more heap still.
- Fix: `http.rs` takes no reply buffer for an event-stream upgrade (it answers 101 or an error envelope), so the read cache's headroom is now two plain requests with their replies (9,472 B) plus 512 B, which also covers an upgrade and an Off (8,293 B). The 32 KiB HTTP floor does not move. `MAIN_BYTES` of esp32s3 takes the 1,280 B the classic images got in 4.4, from a main stack of about 94 KB. The held reserve (43,712 B) is asserted at compile time: the next change of `STATE_BUF` stops the build until these rows are worked out again.
- After the fix, measured at L2 (esp32s3 `test` image, `/debug/stats`): idle 75,400 B, 2 streams 63,048 B, 3 streams 56,872 B; an upload running beside 2 streams 53,072 B, the same with MQTT yielded and with MQTT off; a held upload beside 3 streams 46,896 B, its lowest too. An Off behind a collecting store with MQTT and 2 or 3 streams: stored within 569 ms, lowest free heap 36,816 B (floor 32,768 B). Link (L1): `release esp32` 1,242,528 B, main-stack margin 1,088 B; `test esp32` margin 1,120 B.
- Not changed: beside 3 streams a held upload is still not promised under other traffic (`firmware-update` spec), and an unproven one is still refused.

If the margin of a classic image goes under 1,000 B, in this order: `u32` offsets instead of `u64` times in `GridInput` and the filter; the per-input view rendered from fewer fields; then the owner decides on the bar.

### D13. Later work is not blocked
- **M3 HTTP grid input:** `observe_grid` takes readings by quantity with a kind, a receive time and a `configured` bit; an API cell beside the MQTT cell feeds the same inputs (and joins the structural test's allowlist). Source selection per quantity is M3's.
- **Solar divert:** reuses the signed `GridPower`, the grid inputs and a second `CapSource`; the EV current range is reusable.
- **OCPP 1.6J** (M6): a charging profile is one more `CapSource`, min-combined.
- **TLS** (M6): 10 B left in the `mqtt` record for its flag (D9).

## Defaults and bounds (owner Q3, 2026-12-21: accepted as proposed)

| Setting or constant | Default | Bounds | Why |
|---|---|---|---|
| Refresh delay | 90 s (owner, 2026-12-22; was 60) | 5–600 s | three times the owner's 30 s periodic report (A21), so that one missing report does no harm: a gap of 57 s was seen on their chain (A25); 5 s for meters reporting every second |
| Rise filter | 60 s | 0–900 s (0 = off) | rides out appliance cycles; upstream smoothed with τ 60 s |
| Fallback | `stop` | `stop`, `min` (6000 mA) | owner |
| Power limit | none | 1,000–500,000 W | within the power plausibility range |
| Current limit per phase | none | 6,000–1,000,000 mA | at least the J1772 minimum |
| N1 span (constant) | 5000 ms | — | longer than a replay burst, shorter than any periodic report |
| EV window for rises (constant) | 10 s | — | covers Zigbee + HA + broker latency; a longer delay needs W above it (D4.3) |
| EV window for falls, and hold time (constant) | 7 s | — | `$GG` lags by about 3.3 s at worst; 5 s let slow vehicle ramps lower the cap more often, 10 s made close changes slower (D4.3) |
| `$GG` freshness for the range (constant) | 2500 ms | — | polled every 1000 ms: two missed polls |
| Plausible grid power | −500,000 to 500,000 W | — | any home or small business, 120 V or 230 V |
| Plausible grid current | magnitude ≤ 1,000 A | — | idem |
| Plausible dynamic limit | 0 to 500,000 W | — | 0 means "no power available": stop |
| Voltage | `m2-grid-voltage`: last live reading, 80–480 V, no expiry | — | not this change; its effect on the cap is D4.6 |

## Invariants (each has a test task)
- **INV1** A power or current reading older than the refresh delay never moves the cap in force: with a needed input not `live`, the cap is at most the fallback value. (task 3.7)
- **INV2 (S3 on the output, amended by safety review 3.13)** At every control turn, for the same live readings, controller current readings, commanded currents, voltage and settings, the shedding cap with retained readings is at most the cap with every retained reading treated as absent. A retained reading never enters the cap in force, the rise filter or an input's status. A pause it causes can change what follows: a later shedding stop then ends as any other, at the cap that live readings alone allow. (task 3.11)
- **INV2b (Q5)** A retained reading never changes an input's status, never counts toward N1 and never ends a fallback or a pause; a retained high load lowers the cap in the turn that reads it, fallback included. (task 3.9)
- **INV3 (S5, N1)** After boot, a rev change, or an input's stale or error period, that input is not `live` before two valid live readings received after it, at least 5000 ms apart; a change of the refresh delay is no exception. The cap in force does not rise meanwhile. (tasks 3.2, 3.7)
- **INV4** In every turn where the newest reading of an input is over its limit, the cap in force is at most that input's cap with `I_high`; the turn that first reads it included. With all readings within their limits, the cap in force is at most the highest `high` of the last 8 s. (tasks 3.6, 3.10)
- **INV5** Outside a shedding stop, a rise never takes the cap in force above any `low` of the last max(W, 7) s, or since the end of the last stop when that is more recent. (task 3.8)
- **INV5b (Q9)** After a shedding stop, "below minimum current" reopens (shedding the only cause) in the first turn whose `low` is 6000 mA or more with every needed input live; the rise filter never delays it. (task 3.8)
- **INV6** For any readings, the voltage included, the permitted current with shedding enabled is at most the one with shedding disabled. (task 3.11)
- **INV7 (S4)** No reading received before a rev change moves the cap after it. One exception, to lower only: the cap in force itself stays (M3). (tasks 3.2, 3.7)
- **INV8** A payload error or an implausible value on a needed input gives the fallback in the turn that reads it. (task 3.7)
- **INV9** Readings and shedding state cause no flash write. (task 5.8, L2)
- **INV10** With a simulated single-phase vehicle on a three-phase charger, a constant house load and readings at least 15 s apart, the grid power falls below the limit within 10 readings and never rises above the start. (task 3.12)
- **INV11** With a constant house load and the effective voltage equal to the true one, the computed cap does not change by more than 1000 mA between the EV paused and the EV charging, both steady. (task 3.12)
- **INV12** Shedding alone causes at most one pause-resume cycle per 30 s, and a house load that crosses the limit more often than every 30 s keeps the charge paused. (task 3.12)
- **INV13** At low load with periodic reports every 30 s and the default refresh delay, no fallback occurs. (task 3.12, L3 task 9.3)
- **INV14** Every rise uses, for each needed input, an EV current no higher than any `$GG` value, any commanded current of the 10 s before the reading's receipt, and 0 when 2500 ms passed there without a `$GG` value. Every fall uses one no higher than the highest commanded current of the 8 s before the receipt, and no lower than any `min($GG, commanded)` of the last 7 s: the range is kept per second, so its oldest second is taken whole (a fall can be up to 1 s less strict, never blind to a real draw). While `$GG` is silent, a reading over its limit uses at most the last valid `$GG`, 0 if none; a reading within its limits at least the commanded current. (tasks 3.4, 3.6)
- **INV15** The voltage only scales the headroom: with the grid power equal to the limit and a steady vehicle, the power cap is the EV current at any effective voltage from 80,000 to 480,000 mV; the current cap never depends on it; and with an effective voltage from the true one up to 480,000 mV, a constant house load and a vehicle that follows the pilot, no reading brings the grid power from under the limit to over it. (tasks 3.6, 3.12)
- **INV16 (amended by code review 3.13 and final safety review 8.2)** With a constant house load whose true cap is 7000 mA or more and an effective voltage equal to the true one, a vehicle that starts, ramps up at any speed or follows a new cap never causes a shedding pause, never takes the grid over the limit, and never takes the cap more than 3 A under the true one, for a `$GG` at most 3300 ms behind and up to 10 % or 0.6 A too high, or lost for any time, and a meter up to 5000 ms late. One exception, to lower only: a vehicle that is still ramping up when `$GG` is lost, and stops drawing before `$GG` is back (it stops by itself, or the controller reboots). The cap can then be under the true one by what the vehicle added since the last `$GG` value (its ramp × 2.65 s, plus the time from the loss to the stop), until the next reports and the rise filter; with a true cap near 6 A this can pause the charge once. The grid is never over the limit there.
  **A vehicle that slows down by itself, then goes back to full current,** can take the cap too high, and the grid over the limit until the next reports. Not seen in simulation when all of these hold: `$GG` exact, a rise filter of 12 s or more and not shorter than the time between two reports, and reports at least 2 s apart. Otherwise:
  - with such a filter, the cap is over the true one by at most the `$GG` error (at + 10 %, the commanded current / 11: 2.9 A at 32 A, 7.3 A at 80 A), plus 8 A·s / W with one report per second or faster;
  - with a filter shorter than the time between two reports, the vehicle can draw up to the installer maximum until the next report is followed: at most P + D + F + 1 s;
  - once the grid is over the limit, the fall at once can go further under the true cap than 3 A, by up to the ramp × 2.65 s, and pause the charge once.

  Causes and figures: final safety review 8.2. (task 3.12)
- **INV17 (safety review M5)** After one change of the house load that leaves a true cap of 7000 mA or more, the vehicle steady and the meter at most 5000 ms late, the grid is back under the limit within P + D + F + 1 s (D4.3). After several changes, within P + 3 × (D + F) + 40 s of the last one: an envelope, kept as a regression bound. With a `$GG` that reads too high this holds for a vehicle that takes all it is told (the command clamps the error). A vehicle under its command needs more reports: each report over the limit lowers the command by at least 1 A, so about the error in A, rounded up, plus 1; after the first report the grid is over by at most the `$GG` error. (task 3.12)
- **INV18 (safety review M5)** While the `LoadShedding` cap is below 6000 mA, no command, button press, mode change, controller reboot or boot-lock path sends `$FE` or `$SB`; an installer's console `$FE` is the one exception (D7). (task 3.10)

## Failure modes, by step

Steps that act: T1 read the snapshot into the grid inputs; T2 take the reading with its EV current range; T3 compute and filter the cap (T3v: the voltage it uses); T4 the resolver sets the target (`$SC`, `$FS`, resume); T5 store shedding settings; T6 apply them on core 1; T7 store or decode the `mqtt` v3 record; T8 dispatch a dynamic-limit message.

| Step | Error | Stale input | Retained replay | Reconnect burst | Settings change mid-computation | Nova restart | Controller reboot | MQTT yield (upload) | Clock |
|---|---|---|---|---|---|---|---|---|---|
| T1 | Payload error or implausible: input `error`, fallback at once (INV8) | Past the refresh delay: `stale`, fallback (INV1) | Power, currents: kept as retained value, status unchanged (INV2b); limit: lowers only (INV2) | Readings within ms: N1 not met alone (INV3); a live burst without a gap updates values (R3) | A rev change: every input to `waiting` in the same turn (INV7) | RAM lost: every input `waiting`, fallback (S5) | No effect on inputs | Readings age: `stale` after the delay, fallback (uploads are already held while charging) | Snapshot read before the clock; a time ahead of the evaluation's counts as age 0 (D2) |
| T2 | No `$GG` value for 2500 ms (lost, unavailable, link down): lowest EV current 0, so no rise from it (H1); highest the last valid `$GG` within the commanded current for a reading over its limit, so a vehicle under its pilot is lowered too (N1); no fall from a reading within its limits | Not taken for an invalid reading | Taken for the lowering term only (D4.7) | The newest reading replaces the one before; a rise needs 7 s of agreement | Phase count change: the next turn uses the new `n` | Lost; the window and the last valid `$GG` start at 0 | The relay opens while `$GG` is silent: lowest EV current 0, no rise | none taken | Window by receive time; monotonic |
| T3 | Overflow impossible (i64, clamped). `$GG` too high or a vehicle above its pilot: clamped to the commanded current, so each reading over the limit lowers (H2) | Cap lowered to the fallback value, no rise. **A value more than 10 s late but fresh to Nova** (A23): a rise can be too high by up to the EV's current; W above the delay covers it | min on the output; never above the cap in force (INV2) | While charging, a rise waits max(W, 7 s); after a stop the cap follows the readings directly | Limits and W read at the turn start; a raise passes the filter, a lowering applies at once; W change restarts the ring at the cap in force; a rev change keeps the cap in force, to lower only (M3) | No cap: the fallback at the first turn, then the fresh cap after N1 | Cap unchanged; comms loss cap 6 A while down | Fallback | Bucket numbers from monotonic ms |
| T3v | Error or out-of-range voltage: the last usable one stays; slower or wider steps per D4.6, never a fallback | No expiry: a stuck value stays; same effect | Retained voltage never used (A17) | A live replay is taken without N1: it can raise the cap within the headroom scaling (accepted, Q11) | MQTT rev change: nominal voltage from that turn; power inputs `waiting` anyway | Nominal until the first live voltage | No effect; `$SV` rules unchanged | Value kept; power and currents age | A change of voltage between two power readings moves only the headroom term; a rise passes the filter |
| T4 | Link refuses or is down: comms loss 6 A, controller heartbeat fallback | Pause (`stop`) or ≤ 6 A (`min`) | n/a | Resume needs N1 + dwell 30 s + min off 30 s (in parallel), never the rise filter | Lowering: next `$SC` at once | Boot: fallback until N1, then dwell | Resync re-sends the current target | Charge held by the update gate | Existing link rules |
| T5 | 503 `storage_error`, running settings unchanged | n/a | n/a | n/a | Second PUT while staged: 503 `busy` | Power cut: old or new record (atomic) | n/a | Store still runs (the yield is MQTT's) | n/a |
| T6 | Cell never written, or the record unreadable: "enabled with no limit", fallback `stop` | Core 1 stalled: no new target, heartbeat pulses stop after the target TTL, controller falls to 6 A | n/a | n/a | One critical section: a turn sees old or new, never a mix | Cell rebuilt from the record at boot | n/a | n/a | n/a |
| T7 | A topic over 52 B: 422; decode of v4+: `NewerVersion`, MQTT disabled (`mqtt_config_unreadable`) → shedding `no_source` fallback | n/a | n/a | n/a | MQTT store: rev bump → every input `waiting` (INV7), shedding fallback until N1; the topic of a set limit removed: `input_missing`, fallback until it is back, then N1 and the dwell (D3) | v1/v2 read with no dynamic topic | n/a | PUT during yield stored, applied on resume | n/a |
| T8 | Error or implausible: the last valid value stays (Q12); absent before any | Never expires (lowers only) | Stored even with `use_retained` off | Latest wins | Rev bump clears it: configured limit until a new message | Lost: configured limit | n/a | Kept | n/a |

Power cut at any step: nothing of shedding is persisted except the installer record (atomic write, `config-storage`). Client gone or cancelled: a staged store completes; its result is dropped. Concurrent request: installer writes are serialised (503 `busy`).

Why it is safe: every path that lacks data lands on the installer's fallback, which is ≤ 6000 mA and never above the last applied cap; every reading over a limit lowers in the turn that reads it, by at least what is certain; every rise while charging needs readings that agree for max(W, 7 s), and every restart after a gap passes N1 and the dwell; a meter later than the rise filter, and a voltage far below the true one, are the two inputs that can still give a cap too high for a time (R12, R9, Q11); with the ESP32 dead or stalled, the controller holds its heartbeat fallback (6 A).

## Risks / Trade-offs
- **R1. Blind window (owner decision 2).** A silent meter means "no change" or "broken chain" until the refresh delay passes; during it Nova charges at the last cap. The user sets the delay and the margin. Accepted, stated in the UI help and the user doc.
- **R2. Receive time is not measurement time (R3 of m2-mqtt-client).** A delayed live burst after a reconnect, inside the refresh delay, can update the estimate with older values. Mitigations: errors and staleness per input, the EV current range (D4.1), the rise filter. Residual, accepted.
- **R3. An MQTT settings change pauses a shedding charge** (S4 + N1): every input goes back to `waiting`. Shown in the UI help of the MQTT form when shedding is on.
- **R4. Convergence is iterative** for a single-phase vehicle on a three-phase charger: each step needs a new meter report received once the vehicle is steady (D4.5). In the simulation of review 0.6 the worst cases stayed over a 12,000 W limit by at most about 820 W, and for at most 41 s; task 3.12 records the figures of the present rule.
- **R5. Restarts are not filtered (owner Q9).** A restart takes the fresh cap after N1 and the dwell; a load that returns right after the resume is caught by the next reading (decreases are immediate). Cycles are bounded by the 30 s dwell and minimum off time (INV12).
- **R8. An old retained replay lowers too much** (option on, publisher dead or slow): the cap stays low, or the charge pauses, until a live reading of that quantity replaces it or the rev changes. Safe direction; the state marks the input `retained`, and the UI says the value is a stored one.
- **R6. Budget.** After 0.3a about 2,530 B of main-stack margin stay on the classic images (D12); the L3 high-water is still to read (task 9.1).
- **R9. A voltage far below the true one makes shedding overshoot**, and from half of it, alternate between a pause and an overload (D4.6). The user is responsible for the topic (owner) and no value is rejected; the state shows the voltage and its source. Accepted by the owner (Q11).
- **R10. A restart during a shedding stop** that is not a Nova update leaves an external stop: the charge waits for the user (D7). Existing rule, safe direction, but shedding makes pauses common, so a crash at night can leave the car uncharged. If it shows up at L3, a later change can extend the hand-over note.
- **R11. A meter chain that does not repeat unchanged values** (A25) goes stale at a steady load and pauses the charge for nothing. Safe, but it would look like a fault: recipe A is corrected, and task 0.8 checks the owner's chain.
- **R12. Meters more than 10 s late** (A23, M4) make the current limit slow and, with a rise filter shorter than the delay, let the cap rise too high for a time (D4.3). Nova cannot see it: the receive time is fresh. The user documentation asks for values at most 10 s old, recommends the power limit alone when currents come later than power, and a rise filter above the delay; task 9.4 measures the owner's chain.
- **R13. Near 6 A** a small error (`$GG` 10 % low, a vehicle above its pilot, a house load that moves) makes the charge pause and resume, at most once per 30 s (INV12). Existing trade-off of the dwell (D7).
- **R7. Closed.** `m2-grid-voltage` landed; its interfaces are A17 to A17c.

## Migration Plan
- Installer records v1/v2 read with shedding disabled; the first shedding PUT after the mark writes v3. `mqtt` v1/v2 read with no dynamic-limit topic; the next MQTT PUT writes v3.
- Rollback before the mark: no v3 record exists (A15). Downgrade after the mark: an older image reads installer v3 as `NewerVersion`, unreadable: installer maximum 0 mA, charging blocked until the installer stores the limits again (fail-safe); `mqtt` v3 reads unreadable, MQTT disabled. With a 560 B record limit (D9), a `mqtt` record of 515 B or more is worse for an image built with 512 B: the item exceeds its buffer, the map reads as corrupted and latches (probe 0.5, L1; `crates/nvs-map/src/map/check.rs:634`), so every record is unreadable (0 mA, mode Off, PIN recovery, uploads refused) until a newer image runs again. Fail-safe, nothing is written; it needs nearly every MQTT field at its bound. No downgrade below this change is supported (as for keys 6 and 7). What happens after one, then an upgrade: storing the limits on the older image writes an installer record v2, which this image reads with shedding disabled and no warning, so the installer must turn shedding on again. No Nova image is published yet, so every published image will read 560 B.
- `nova-nvs provision` gains the shedding flags and `--mqtt-topic grid_power_limit=<topic>`.

## Open questions for the owner
- **Q1. Storage (D8).** A new record kind costs a flash-format change on the safety path; the installer record v3 costs nothing there and inherits its fail-safe. *Recommendation: installer record v3.*
  - *Owner (2026-12-21):* OK, installer record v3 (D8).
- **Q2. Sixth topic (D9).** With six 52-byte topics the `mqtt` record exceeds 512 B. *Recommendation:* a combined bound of 264 B for the six topics.
  - *Owner (2026-12-21):* raise the record size limit if there is margin; the combined bound only if not. Folded into D9 as probe 0.5 with a decision rule.
- **Q3. Defaults and bounds** (table above). *Owner (2026-12-21):* OK as proposed.
- **Q4. A payload error or an implausible value** on a needed input gives the fallback at once. *Owner (2026-12-21):* OK.
- **Q5. Retained power and currents** for shedding. The dynamic limit is accepted retained, even with "use retained values" off.
  - *Owner (2026-12-21):* retained power and current readings are used in the safe direction only: they may lower the cap at once (boot, reconnect), never raise the current, never lift a pause or a fallback, never count as fresh (N1 unchanged); S3 holds as a property test. Folded into D2, D4.7, D5, INV2b, the failure table and R8.
- **Q6. UI budget.** *Owner (2026-12-21):* raise to 102,400 B (D11, `web-ui` delta).
- **Q7. User doc language.** *Owner (2026-12-21):* English only.
- **Q8.** An MQTT settings change during a charge with shedding on pauses it until two fresh readings (S4 + N1). *Owner (2026-12-21):* OK, with the warning in the MQTT form.
- **Q9.** Should the restart after a stop wait for the rise filter? *Owner (2026-12-21):* no. D6: the ring restarts at the end of the stop; the restart is gated by N1 and the dwell and minimum off time only; INV5b, INV12 re-checked.
- **Q10. Answered (owner, 2026-12-21):** the measured voltage has no age limit; `m2-grid-voltage` owns the rule (last live usable reading, 80,000–480,000 mV, never retained, dropped at a rev change, sent to the controller with `$SV`). Shedding uses that effective voltage unchanged.
- **Q11. Power limit with a wrong voltage** (raised by task 0.1; the archived condition asked for it). *Proposed:* the lower of the power caps computed with the measured and with the configured voltage. **Answer (owner, 2026-12-22): no.** The measured voltage is used alone: it often falls to 220 V where 240 V is configured, and it is the right value then. Folded in D4.6 and R9; the user documentation warns about a wrong voltage topic.
- **Q12. An error on the dynamic power limit** (raised by review 0.6; not blocking). `unavailable` on that topic made the limit absent, so the configured, higher one applied again: a Home Assistant restart could lift a lowered limit. **Answer (owner, 2026-12-22): keep the last valid value,** as for the voltage. Folded in D2.
- **Q13. Decreases in two steps** (raised by review 0.6). The owner's rule is that decreases apply at once. **Answer (owner, 2026-12-22): accepted** that within 10 s of a change of the vehicle's current only the certain part applies at once, and the next meter report does the rest (D4.3); with a steady vehicle a decrease stays immediate and whole. (The safety review shortened the wait to 7 s, D4.3.) Measured on the owner's chain the same day (.147, L3): power and current of one report can disagree for several seconds (2,726 W with 5 A, then 485 W with 2 A 5 s later; 499 W with 7 A).

## Design review 0.6 (2026-12-22)
Folded, by severity:
1. **High. The charge paused itself without end at a constant house load** (skew rule applied to decreases). EV current range: D4.1 to D4.3, INV4, INV14, INV16. The rule of that day was replaced after the safety review 0.7.
2. **High. Core 1 could not tell a missing topic or a disabled MQTT.** `configured` bits: D1, A26.
3. **Medium. Damaged installer record, then new limits: shedding silently off.** "Enabled with no limit": D8.
4. **Medium. A retained stop cleared the rise filter** and so broke S3 over time. Retained term after the filter: D4.7.
5. **Medium. Before the mark, installer v3 would have refused a decrease on a three-phase unit**; a shedding PUT before commissioning was not defined: D8.
6. **Medium. Recipe A does not repeat unchanged values:** A25, R11, tasks 0.8, 7.2, 9.1.
7. **Low.** A receive time ahead of the clock ended a run (D2); the combinations with the other pauses were not written (D7, R10); stale notes on the main-stack margin (tasks).

Removed: the `load_shedding` gate, the status `unused`, `cap_ma`, `computed_ma`, the `Option` of the settings cell, task 2.6 (measured by probe 0.5).
Kept, with the reason: the two fallbacks, the rise filter and the retained lowering (owner); the 9-bucket ring (a simpler filter does not mean what the setting says, D6); the reasons of D5 (each one has its own sentence in the UI). The MODIFIED blocks carry every scenario of their main requirement (checked by script against `openspec/specs/`).

## Safety review 0.7 (2026-12-22): pass with conditions
Folded; every finding was reproduced by a separate simulation or a small state model first:
- **H1, H2, M1:** one new cap rule instead of three fixes (D4.1 to D4.3, D6): a lasting cap in force, `min($GG, commanded)`, bounds when `$GG` is silent, 7 s for falls, 10 s for rises. Two readings per input, the start case and the separate filter stage are gone.
- **M2, M3:** the cap in force lasts across a fallback and a rev change, and still falls from `waiting` inputs (D2, D4.7, D5, INV7).
- **M4:** D4.3 "Meters more than 5 s late" and "Late currents", A23, R12, failure rows T2 and T3, tasks 7.1, 7.2, 9.4.
- **M5:** INV17, INV18, tasks 3.10, 3.12.
- **L1:** INV1 and INV4 reworded; no reading outlives the refresh delay any more. **L2:** "over its limit" is judged every turn on the newest reading. **L3:** enabling shedding starts with no cap, which only falls. **L4:** 7 s of hold for a lag of 3.3 s at worst. **L5:** ahead of the clock by more than 1000 ms is `stale`.
- **Re-check (same day), pass with two conditions, folded:** N1, the last valid `$GG` as the highest EV current when `$GG` is silent, at once rather than after 10 s (D4.1; one overload with a 10 A vehicle: 9 s on average instead of 140 s, no pause at a constant load); N2, the 0 mA of `stop` on the output only (D5); L1, INV17 at + 40 s; L2, falls at once during a pause, instead of a timer on the retained term (D4.3, D4.7); L3, L4, texts of D5 and D7. L5, the default refresh delay, is with the owner.
- **D7:** the console `$FE` case. **Docs:** the dynamic limit published retained.

## Safety review 3.13 (2026-12-22)
- **INV2** reworded, an amendment of S3 of `m2-mqtt-client`: across the closed loop the literal rule cannot hold. A retained value lowers the command, the vehicle follows, and the same live reading can then stop one run only; a stop ends without the rise filter (Q9). No code change.
- **INV17** with a `$GG` too high and a vehicle under its command: a documented limit.
- **Commanded current during a link cut:** Nova's own decision, 6 A (D4.1, D7).
- **H1, closed: not a defect.** The review reported that `$GG` keeps the last charge current after a pause, an unplug or a vehicle stop. The source zeroes it when the relay opens (`chargingOff()`, A27), and has since 2016 (`open_evse` f022667, ae7d695); 8.2.1 and 8.2.3 checked by the coordinator. The two reproductions then do not occur (tests in `charger_shedding.rs`, with a fake controller that does the same). No extra rule: a defence would only cost a fall too far when the `$AT` of a charge start is lost.

## Code review 3.13 (2026-12-22)
Pass once the INV16 bound is right; no defect in the cap rule.
- **INV16: 2 A was wrong.** A reading that shows the vehicle at `I`, with a highest `$GG` of `G`, gives the true cap less `I − G`. While `$GG` is heard, later values make up for it within the 7 s of the fall: at most 4.6 A/s (32 A in 7 s) × 0.65 s = 3 A (1.8 A at most in 200,000 random plants). When the vehicle leaves before `$GG` is back, `G` stays: 27,259 mA for a true cap of 29,608 mA in the review's case. A biased search then found up to 4.8 A, and a pause at a true cap of 7,021 mA. Both err low; the grid was never over the limit. Not corrected: that would change the cap rule, for a rare case that errs low.
- **Core-1 stack:** the disabled branch resets the cap fields in place, instead of building a second `Shedder` at each turn.
- **`$SC` and the cap:** the harness now checks every `$SC` against the shedding cap. One exception is by design of the link (`m1-rapi-link-and-constraints` D8): when Nova learns of a controller reboot in the turn that also lowers the cap, the first `$SC` is the target of the turn before, and the new one follows in the same resync.

## Final safety review 8.2 (2026-12-22)
Gate passed. The refactor 88e43350 was compared with the old shedder over 1,600,000 random turns with no difference.
- **F1: a set limit without its topic was ignored in silence** when the other limit had one: 9000 W and 60 A set, no power topic, L1 live gave `active` on the current limit alone. **Decision (owner, 2026-12-22): a limit that is set needs its topics,** else the fallback with `input_missing` (D3). Compared with the old shedder on 800,000 random turns where no set limit is without all its topics while the other has one: the same cap, state and inputs at every turn. In 76,992 turns of the changed case: always `input_missing`, never above 6000 mA.
- **F2 (Low): INV16 also errs high; reproduced.** A reading that shows the vehicle at `I`, with a lowest `$GG` of `G`, gives the true cap plus `G − I`. When the vehicle slows down by itself, that is above the true cap, and the cap rises if every reading of the filter time is wrong. INV16 is reworded; the cap rule does not change. The review's threshold ("never over with a filter of 10 s or more") does not hold: the filter must also cover the time between two reports. Three causes (host simulation, random plants, meter 0.3 to 5 s late):
  1. **One wrong report, and a filter shorter than the time to the next one,** `$GG` exact. The report measures a dip that `$GG`, a mean of 1.1 s, never shows whole. The size has no other ceiling than the installer maximum less the true cap, until the next report is followed (P + D + F + 1 s). 8,000 runs per cell, the dip at any moment between two reports, each cell "runs over, worst power, longest":

     | Filter, report every | Dip at once, 0.2 to 4 s | Slowdown of 0.5 to 6 A/s |
     |---|---|---|
     | 7 s, 10 s | 178, 6,828 W, 15.6 s | 69, 1,898 W, 13.0 s |
     | 7 s, 30 s | 52, 7,386 W, 28.9 s | 19, 491 W, 23.0 s |
     | 10 s, 15 s | 110, 7,885 W, 20.2 s | 46, 1,158 W, 20.0 s |
     | 20 s, 30 s | 56, 6,838 W, 10.2 s | 19, 3,211 W, 10.0 s |
     | 10 and 10, 12 and 10, 15 and 15, 20 and 20, 30 and 30, 60 and 30 s | 0 | 0 |

     The cap was up to 23.3 A too high. For a slow dip `G − I` is at most 1.65 s × its rate; that and the time held in all these runs.
  2. **`$GG` late, one report per second or faster,** and a slowdown that lasts the whole filter time. Bound, derived for a filter of 12 s or more: 8 A·s / W (0.13 A with 60 s). Seen in a search for this case, about 2,800 runs per filter with one report per second: 191 W at 10 s, 115 W at 12 s, 31 W at 30 s, 15 W at 60 s, for 2 to 4 s.
  3. **`$GG` too high, and a vehicle that draws less than its command for longer than the filter: any filter, the default of 60 s included.** No reading shows the error before the vehicle is back at full current. Then the grid is over by that error at most (the commanded current / 11 at 10 %, about 2,000 W at 32 A on three phases; or 0.6 A), until the reports correct it, as in INV17: 42 s at worst in the runs below, 62 s in an earlier search. It is the existing limit of a `$GG` that reads too high (INV17), reached without a change of the house load.
  - **Threshold found:** a rise filter of 12 s or more, and not shorter than the time between two reports. 180,000 random plants within it, the slowdown at any moment between two reports, at once or 0.5 to 6 A/s, for 0.2 to 150 s, reports from every 500 ms to every 30 s: none over the bounds of INV16 in size or time, all under the limit with the right cap at the end. With an exact `$GG`: none of 90,224 over the limit. With a `$GG` too high: 7,513 of 89,776 over it, by 1,894 W at worst; 36 of them paused the charge, once each. Kept as a property with a fixed seed. An earlier search of 260,000 plants always started the slowdown at the meter delay + 0.4 s after a report every 10 or 30 s (found by the reviewer); its one other result is 3 runs over with an exact `$GG` and one report per second, in 86,773, half of them made for cause 2, within its bound.
  - **Ruling of the safety reviewer:** the cap rule stays, causes 2 and 3 are accepted. The reviewer's own simulations of cause 3, 1,200 single-phase plants whose vehicle slows down again and again for 30 minutes (`$GG` + 10 %, filter 60 s): it comes once per slowdown longer than the filter and does not grow; 528 W at worst, 43.5 s at the longest, 165 to 335 s in all of 1,800 s, no pause. No simple change of the rule removes it: scaling `$GG` down makes every healthy unit settle about 9 % low, and no rise while the vehicle is under its command strands the vehicles that always draw a little less. If L3 shows a `$GG` that reads wrong, its scale is corrected instead, a separate decision.
  - **Cause 1 in the UI:** the page shows a notice when the rise filter is under a third of the refresh delay. The API refuses nothing: 0 stays "off", and a meter that sends on change is fine with a short filter.
- **F3 (Low): a downgrade, then an upgrade,** turns shedding off without a warning: Migration Plan.
