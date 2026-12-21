# Design: m2-load-shedding

## Context

See proposal.md for the why and the owner decisions of the explore session (2026-12-21). This design is bound by:
- `m2-mqtt-client` design, "Conditions for `m2-meter-input` and shedding" (archived, `openspec/changes/archive/2026-12-21-m2-mqtt-client/design.md:393-409`): R3, F9, the 2.7–2.9 condition, S3 on the output, S4 rev reset, S5 boot, N1, and the structural rule that only `api::mqtt::dispatch` builds a `RawReading`. Its D4 and D11 define `RawReading`/`Received`, A34 its 16 B size.
- **Scope change (owner, 2026-12-21):** the measured-voltage path moves to an earlier change, `m2-grid-voltage` (name provisional, drafted by the coordinator). It creates the `grid-measurement` capability with the voltage path only: voltage selection (the last live usable reading, no age limit, 80,000–480,000 mV, never retained, dropped at a rev change; nominal otherwise), the structural test, the `energy-meter` delta, and sending the effective voltage to the controller with `$SV` (re-sent on a change of 1 V or more, at most once per 30 s; the lost-reboot check compares `$GG` with the last accepted `$SV`). **This change depends on it**: it reuses the effective voltage (measured or nominal) for the power-to-current conversion and extends the same per-quantity tracking to power, currents and the dynamic power limit. It carries no `energy-meter` delta and does not re-specify the structural test.
- **Owner answers of 2026-12-21** to the open questions are recorded under each question at the end; they are folded into the decisions below (Q1 → D8, Q2 → D9 and task 0.5, Q5 → D2 and D4.7, Q9 → D6 and D7, Q6 → D11).
- Upstream facts (`.local/docs/audit-m0-existing-firmware.md` §2.3): upstream rises at once and falls slowly, and one live feed refreshed the staleness of another. Nova does the reverse (falls at once, rises through a filter) and tracks each input on its own.
- Plan M2 item 6: measurements and shedding state are volatile, never written.

Verification levels: L1 host, L2 esp-emu esp32s3, L3 hardware. "Unverified" marks a claim that a task of group 0 settles before implementation.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | `Quantity` has 5 values (`GridPower`, `GridCurrentL1..L3`, `GridVoltage`), `COUNT` = 5, indexed by declaration order. Values are thousandths: mW, mA, mV. | `crates/evse-core/src/measurement.rs:5-40` |
| A2 | `RawReading` has private fields, is built only by `live`/`retained`, read through `value_milli()` and `received()`; `Option<RawReading>` is 16 B, const-asserted. | `measurement.rs:71-141`, `:81-84` |
| A3 | `ReadingCells::snapshot()` returns `{ rev, readings: [Option<RawReading>; 5] }` in one critical section; `settings_changed()` clears every cell and bumps the rev atomically; a stored reading's time never decreases (I5, `with_time_floor`). | `crates/api/src/mqtt/dispatch.rs:54-60`, `:136-152`, `:167-186` |
| A4 | `dispatch` drops a RETAIN = 1 message when `use_retained` is off or a live message of the session stored the quantity (I1, I13); otherwise stores it marked retained. The rule is the same for every quantity today. | `dispatch.rs:200-226` (rule at `:211`) |
| A5 | `MQTT_READINGS` is a cross-core static readable from core 1. | `firmware/esp32/src/shared.rs:171-175` |
| A6 | The MQTT task and the control task both read `embassy_time::Instant::now()` (one monotonic clock). | `firmware/esp32/src/mqtt.rs:147-149`; `firmware/esp32/src/control.rs:50-52` |
| A7 | The control turn runs at least every 1000 ms without input (`REFRESH_MS`) and on UART bytes or `CORE1_WAKE`. | `crates/evse-core/src/charger/mod.rs:109-111`, `:622`; `control.rs:560-575` |
| A8 | `$GG` (EV current and controller voltage) is polled every 1000 ms while synced; a reading is `Observed { value, observed_at_ms }`. | `crates/rapi/src/link/config.rs:6-31` |
| A9 | The resolver is pure; caps are `[CapStatus; CAP_COUNT]` with `CAP_COUNT` = 5 and a tie order by declaration; a stale cap takes `min(last, 6000 mA)`; gates are a `u8` bit set using bits 0–6, so one bit (7) is free. | `crates/evse-core/src/constraints.rs:20-21`, `:94-123`, `:188-205`, `:361-369` |
| A10 | A Nova gate pause resumes only after every gate other than mode Off stayed open for `resume_dwell_ms` (default 30,000 ms) and after `MIN_OFF_MS` = 30,000 ms since the relay may have opened. | `charger/types.rs:15-21`; `charger/mod.rs:917-933`, `:1141-1170` |
| A11 | `ChargerConfig.installer_phases` is 1 or 3 and today scales power and energy only, no cap. | `charger/types.rs:37-46`; `charger/mod.rs:407-420` |
| A12a | `MAX_RECORD_LEN` sizes: `RecordBytes` (`heapless::Vec<u8, 512>`, moved by value through the manager's `Op::Write` and the boot load's `Vec<(RecordKey, RecordBytes)>`), the encoder's stack payload buffer `[0u8; MAX_RECORD_LEN − 6]`, and `nvs-map`'s `MAX_FRAME_LEN` = 2 + 3 + `MAX_RECORD_LEN` and `DATA_BUFFER_LEN`, both arrays inside `RecordMap` (`buf`, `frame`). Whether a larger item still fits every page and walk rule of the map is **unverified** (task 0.5). | `crates/config/src/record.rs:23`, `:47`, `:439`, `:496`, `:520`; `crates/config/src/manager.rs:101`; `firmware/esp32/src/storage.rs:67`; `crates/nvs-map/src/map.rs:199-213`, `:476-482`, `:660` |
| A12 | The `mqtt` record is v2 (`MqttV2 { v1, use_retained }`), largest 497 B with the envelope; `MAX_RECORD_LEN` = 512 B; a topic `String<52>` costs 53 B in postcard. A sixth 52-byte topic gives 550 B: **it does not fit**. | `crates/config/src/dto.rs:78-104`; `crates/config/src/record.rs:23`, `:28-40`; m2-mqtt-client D7, A31, A32 |
| A13 | Record kinds 1–7 use the codes 0x03, 0x05, 0x06, 0x09, 0x0A, 0x0C, 0x11; `check::Keys(u8)` holds at most 7 kinds, so an 8th kind needs a wider type and a new code proved against every damage rule; an older image latches on an unknown kind's item (key-7 history: "Keys before the mark", first recovery rule exempting MQTT as not required). | `crates/nvs-map/src/map.rs:231`, module doc `:36-114`; m2-mqtt-client A8, A10, D7 |
| A14 | The installer record (`InstallerV2 { max_current_ma, phases }`) is a required kind: it gates the image mark, and when unreadable the installer maximum is 0 mA, which closes "installer configuration invalid". It applies in place through `Applier` on core 1. | `dto.rs:28-39`; `openspec/specs/config/spec.md` "Unreadable or missing records fail safe"; `crates/config/src/manager.rs:434-447`; `crates/api/src/installer.rs:169-200`, `:426-440` |
| A15 | Before the image mark an existing record is rewritten in the version it was read in, and a new version waits for the mark (409 `image_not_confirmed`). | `crates/config/src/formats.rs:1-35` |
| A16 | The nominal voltage lives in the system record (100,000–260,000 mV) and applies at restart. The effective voltage of `m2-grid-voltage` (measured 80,000–480,000 mV, else nominal) is what this change uses; it never takes a value outside 80,000–480,000 mV. | `crates/config/src/validate.rs:19`, `:52-55`; `dto.rs:41-49` |
| A17 | **Unverified (depends on `m2-grid-voltage`, not drafted yet):** that change adds to `evse-core` a per-quantity tracker fed each control turn by core 1 with `MQTT_READINGS.snapshot()`, resets it on a rev change, and exposes the effective voltage (mV) and its source to the charger. This design extends that tracker. Task 0.1 checks the real interface. | coordinator message 2026-12-21 |
| A18 | The embedded UI is 89,653 B (gzip -9 of `firmware/esp32/ui/app.js`, measured 2026-12-21; `index.html` adds a few hundred bytes) against the 92,160 B budget: about 2.3 KB left. | `gzip -9 -c firmware/esp32/ui/app.js \| wc -c`; `openspec/specs/web-ui/spec.md` "The UI is served from the firmware image within its size budget"; `firmware/esp32/build.rs:41-91` |
| A19 | `release esp32` is 1,211,952 B (the `dist/` file built 2026-12-21 11:33, not rebuilt at HEAD) against the 1,372,864 B gate. | `firmware/esp32/dist/nova-release-esp32.bin` (stat); `firmware/esp32/build.sh` gate |
| A20 | On the classic ESP32 every static byte is a heap byte; the measured heap on the 16 MB board, MQTT connected, cleared the 72 KB bar by 3,028–5,300 B. The L2 main-stack high-water was 24,272 B of the 24,576 B bound (304 B left); `parse_mqtt` has a 6,672 B frame on the HTTP path. | m2-mqtt-client A3, A34 |
| A21 | The owner's ZLinky reports a power or current change above 100 VA within 2 s, otherwise at a user-set interval (30 s at the owner's); voltage about once a minute. Broker restart reconnected in 2.5 s. | m2-mqtt-client A25 (owner probe 0.5), task 9.1; owner 2026-12-21 |
| A22 | L2 already offers a pinned Mosquitto broker per test (`Broker`), a per-topic publisher (`Feeder`, integer lines) and the installer MQTT helpers; the simulator's EV draws a current that follows the pilot. A feeder publishing chosen values (and retained ones) on demand does not exist yet. | `tests/l2/mqtt_support.py:1-60`, `:239-276`; `../OpenEVSE_Emulator/src/emulator/ev.py:56-101` |
| A23 | A meter publishing over Zigbee/HA adds an unknown latency between measurement and receipt (seconds); Nova sees only the receive time. | m2-mqtt-client R3; **unverified** magnitude, L3 task 9.4 observes it |

## Goals / Non-Goals

**Goals**
- A hard current cap from grid data that decreases within one control turn and rises only through the filter, and that fails to the installer's fallback whenever a needed input is not live.
- Every behaviour of the binding conditions expressed as a tested invariant (below).
- Nothing written to flash except the installer's own settings.

**Non-Goals**
- Grid input over HTTP (M3), solar divert, export reserve, battery.
- Detecting the vehicle's phase count; per-meter or per-country rules.
- The measured voltage itself (`m2-grid-voltage`).
- A configurable safety margin: the user sets limits with their own margin (owner).

## Decisions

### D1. Where it runs and which crates
- **Core 1, inside the `Charger`.** The cap must reach the resolver in the turn that sees the reading; the resolver already runs there. Each turn core 1 hands the charger the MQTT snapshot (the `m2-grid-voltage` feed, A17) and the shedding settings (a level, D8). No new task, no cross-core channel.
- **Crates:**
  - `evse-core` (no_std): the input tracking extension (`grid` tracker of A17, extended), a new `shedding` module (limits, house estimate, skew rule, fallback, rise filter, reasons), `constraints` (cap source and gate), `charger` (wiring, state). All pure, time injected.
  - `api`: `Quantity` sixth slot in `dispatch` with its retained rule; the installer shedding resource; state rendering; `api/openapi.yaml`.
  - `config`: installer record v3 (D8), `mqtt` record v3 (D9), validation, jobs.
  - `firmware/esp32`: glue only (subscribe the sixth topic, publish the shedding settings cell, route).
  - `web-ui`, `docs/`, `tools/nova-nvs` (provision flags), `tests/l2`.
  - Not touched: `rapi`, `nvs-map` (with D8 option B).
- Rejected: a shedding task on core 0 publishing a cap to core 1 (an extra hop and a second staleness to bound); computing in `api` (not no_std-pure for the resolver).

### D2. Input states (extends the `m2-grid-voltage` tracker)
For `GridPower`, `GridCurrentL1..L3` and the new `GridPowerLimit`, the tracker keeps per quantity, per rev: the newest valid live value and its receive time, an N1 arming time, and a status. Each turn reads the snapshot **then** the clock (A6), so a receive time is never in the future; one in the future anyway counts as stale.

| Status | Meaning | Lifts a fallback? |
|---|---|---|
| `unused` | not needed by an active limit | n/a |
| `missing` | needed, but its topic is not configured | no |
| `waiting` | no valid live reading since boot, the last rev change or the last fallback of this input; or one, but N1 not met | no |
| `live` | N1 met and the newest valid live reading is at most the refresh delay old | yes |
| `stale` | was live, newest valid live reading older than the refresh delay | no |
| `error` | the latest reading is a payload error or outside the plausible range | no |

- **Valid live reading:** `Received::Live`, `value_milli` `Ok`, inside the plausible range (D-table). A new one is detected by a receive time later than the kept one, or the same time with another value (I5 allows equal times).
- **N1:** after `waiting`, `stale` or `error`, an input becomes `live` only with two valid live readings whose receive times are at least `N1_SPAN_MS` = 5000 ms apart, the newer within the refresh delay. A broker or zigbee2mqtt replay burst arrives within milliseconds, so it never meets N1 alone.
- **Errors fail at once** (owner, Q4). A payload error or an implausible value on a needed input closes it (`error`) in the turn that sees it: the source says it is broken, and I2 forbids reporting the earlier value as the latest.
- **Retained power and currents lower only (owner, Q5, 2026-12-21).** A retained reading never changes an input's status: it never makes it `live`, never refreshes it, never counts toward N1, so it never lifts a fallback or a pause. It is kept beside the status as the input's *retained value* while it is the newest reading of its quantity in the rev (a later live reading, a rev change or a restart drops it), and feeds only the lowering term of D4.7. Readings reach the cells retained only with "use retained values" on (m2-mqtt-client I1), so with the option off nothing changes.
- **The dynamic power limit (`GridPowerLimit`)** is accepted live or retained, never expires and needs no N1: it can only lower (min with the configured limit). A payload error, an implausible value (outside 0..=500,000 W) or no reading reads as absent: the configured limit applies.
- **Rev change (S4):** every kept value, arming time and status of the rev is dropped; every needed input goes back to `waiting` (fallback until N1).
- **Per-input independence:** refreshing one quantity never refreshes another (the upstream bug of audit §2.3).

### D3. Limits, activity and needed inputs
- **Power limit** (W): active when the configured value is set (non-zero) and the power topic is configured. Effective limit = min(configured, dynamic when present). Unit: whatever the power topic carries (VA or W); Nova treats it as power. Power semantics: total house grid power including the EV, positive import, negative export (m2-mqtt-client D4).
- **Current limit per phase** (mA): active when the value is set and at least one needed current topic is configured. Needed: L1 for a single-phase charger (L1 means "the phase the charger is on", owner), L1–L3 for a three-phase charger. A needed topic left empty marks its input `missing` (fallback, reason `input_missing`), so a half-configured three-phase limit is visible, not silently off.
- **Shedding enabled with no active limit**, or MQTT disabled, or the MQTT record absent or unreadable: fallback with reason `no_source` (the 2.7–2.9 condition: stale data, safe behaviour, visible fault).
- A phase-count change changes the needed set at once; inputs already tracked keep their status (the tracker follows every quantity whether needed or not).

### D4. The cap computation
Integer, i64 intermediates, every division rounded toward the lower cap. `n` = installer phase count (1 or 3); `V_mV` = effective voltage from `m2-grid-voltage` (measured or nominal).

1. **EV current term, skew rule.** The meter reading includes the EV current of when it was measured, before its receive time `t_r` (A23); `$GG` may be newer and higher while the EV ramps up. Nova therefore uses `I_ev_min_mA` = the minimum `$GG` current observed in `[t_r − EV_SKEW_WINDOW_MS, t_r]`, `EV_SKEW_WINDOW_MS` = 10,000 ms. An absent, stale, negative or implausible `$GG` reading, or none in the window, counts as 0 mA. A lower EV term can only lower the cap. Memory: one minimum per second over the window, 11 × u32.
2. **House estimate, taken once per new valid live reading** (so a later `$GG` drop is never subtracted twice, which would make the cap spiral down between readings):
   - power: `P_house_mW = P_grid_mW − V_mV × n × I_ev_min_mA / 1000`;
   - current, per needed phase x: `I_house_x_mA = max(0, |I_x_mA| − I_ev_min_mA)` (a breaker sees the magnitude; clamping keeps the cap ≤ the limit when a meter's sign is unknown).
3. **Caps, recomputed every turn** from the kept estimates and the current limits and voltage:
   - `cap_P_mA = (P_lim_mW − P_house_mW) × 1000 / (V_mV × n)`;
   - `cap_I_mA = min over needed x of (I_max_mA − I_house_x_mA)`;
   - computed cap = min of the active limits' caps, clamped to 0..=u32::MAX.
4. **Why the house estimate:** the computed cap does not depend on whether the EV draws now, so pausing or resuming the EV does not move it: no self-induced thrash (INV11).
5. **Single-phase vehicle on a three-phase charger** (owner decision 6): the `× n` overstates the EV's power, so one step under-reduces; the next reading sees the remaining excess and the cap falls again. The error shrinks by a factor 2/3 per new reading; it converges, as tested by INV10 on a simulated plant. On L2/L3 the current estimate subtracts an EV current not drawn there: those phases get a too-high cap, which is harmless because the EV does not draw on them.
7. **Retained lowering term (Q5).** For each active limit whose needed inputs all have a value (a retained value where there is one, else the live value) and at least one retained value, Nova computes the same cap with those values: a retained power or current gets its house estimate at its receipt with the same EV term rule (D4.1). The pre-filter cap is then `min(normal result, every retained lowering cap)`, where the normal result is the computed cap or the fallback value (D5). Consequences:
   - S3 holds by construction (a minimum), whatever the EV term: the effective current with retained readings is at most the one with them treated as absent (INV2);
   - at boot with the option on, a retained high load lowers the cap at once while the fallback still applies (S5 unchanged);
   - a retained low load leaves the normal result (fallback included) untouched: it never raises or lifts anything;
   - after a reconnect while charging, the replayed value usually contains the EV's own current; the skew rule subtracts the EV current of the 10 s before its receipt, so a fresh replay does not pause the charge by itself. An old replay can lower too much until the next live reading of that quantity replaces it (R8).
6. **Voltage:** using the effective voltage is the best estimate; a ±10 % voltage error changes the cap far less than any user margin. Never a fallback (owner).

### D5. Fallback, cap state, gate and reasons
| Situation | `LoadShedding` cap | Gate `load_shedding` | Reason |
|---|---|---|---|
| Shedding disabled | absent | open | none |
| Every needed input `live` | `Fresh { filtered }` | open | `limit` when binding |
| Fallback `min` (any needed input not `live`, or `no_source`) | `Stale { min(last applied, 6000) }`, 6000 if none | open | `no_source`, `input_missing`, `input_stale`, `input_error`, `waiting_readings` |
| Fallback `stop` (same causes) | `Stale { 0 }` | closed | same |
| Any of the above, with a retained lowering term (D4.7) lower | its value, same state (`Fresh` or `Stale`) | as above | as above, plus `retained` on the input |

- A computed cap below 6000 mA closes the existing "below minimum current" gate: Nova pauses and resumes by its own rules (A10). Together with the fallback `stop`, this is a **shedding stop**: the pre-filter cap is below 6000 mA.
- The stale value never exceeds the last applied cap, so ageing never raises the result (resolver invariant).
- Fallback `stop` also closes "below minimum current" (cap 0); both are reported; the binding cap is `load_shedding`, so the UI leads with shedding.
- The fallback applies within the refresh delay + 1000 ms of the last valid live reading (A7); an error within 1000 ms of its receipt.

### D6. Rise filter (owner Q9, 2026-12-21: a restart never waits for it)
- Rule: while charging, the applied cap = the minimum of the pre-filter cap over the last W s, the current value included. A decrease is therefore applied in the same turn; a rise only to a value every pre-filter cap of the window allowed. W = 0: the applied cap is the pre-filter cap.
- The pre-filter cap is the computed cap, or the fallback value (0 for `stop`, `min(last applied, 6000)` for `min`).
- **Shedding stop** (pre-filter cap below 6000 mA: fallback `stop`, or a computed or `min` cap below the J1772 minimum): the applied cap is the pre-filter cap and the ring is cleared. At the first turn whose pre-filter cap is 6000 mA or more, the ring restarts with that value: the window starts at the end of the stop. So the restart is gated only by N1 (after a fallback) and Nova's dwell and minimum off time (D7), at the cap computed from fresh data, never by W. Between the end of the stop and the actual resume (the dwell, at least 30 s), the filter runs: the resume current is the lowest pre-filter cap since the stop ended (at most W back), which is at most the fresh cap. Rises after the resume wait W from the end of the stop.
- Fallback `min` at 6000 mA or more is not a stop: the charge continues at 6 A and, when data returns, rises through the filter.
- **Bounded memory:** a ring of 9 buckets (bucket number u32, minimum u32: 72 B), each `W × 1000 / 8` ms wide; the window minimum is the minimum of the buckets of the last 9 numbers. A rise therefore waits between W and 1.125 × W, never less. Rejected: an exact monotonic deque (memory bound by the reading rate, unbounded under a flood); a one-value "stepped" filter (up to 2 × W lag, a setting that does not mean what it says).
- A change of W refills every bucket with the current applied cap (no rise sooner than the new W). Enabling shedding starts an empty filter (it only lowers). Disabling clears it.

### D7. Resolver integration and anti-thrash
- `CapSource::LoadShedding`, last in tie order (existing ties unchanged), `CAP_COUNT` 6. `Gate::LoadShedding`, bit 7 (the last free bit of the `u8` set; the next gate widens it). API names `load_shedding`.
- `Inputs` gains `load_shedding: Option<CapState>` and `load_shedding_stop: bool`, set by the charger from the shedder like `firmware_update` today (`charger/mod.rs:937-948`).
- **Thrash bounds (re-checked for Q9):** a shedding pause is a Nova gate pause. A resume needs every gate open for the dwell (30,000 ms) and `MIN_OFF_MS` (30,000 ms) since the relay may have opened; both run in parallel from the pause, so a full pause-resume cycle lasts at least 30 s, not 60 s as the first draft claimed (INV12). The dwell is the hysteresis: a load that crosses the limit more often than every 30 s keeps the charge paused rather than cycling it. The house estimate removes self-induced cycling (D4.4). The rise filter no longer delays restarts (D6). If 30 s cycles prove too frequent at L3, a longer dwell for shedding pauses is a later, separate decision.
- **Pause at low load (m2-mqtt-client S6):** a pause can bring the house below a meter's report threshold, so it reports only at its periodic interval. The default refresh delay (60 s) exceeds the owner's 30 s interval with margin; the user owns the setting (owner). Tested at L1 and L3 (INV13).

### D8. Settings: storage and apply
Owner decision: required, installer-only shedding settings, never in the `mqtt` record (except the dynamic topic, D9), stored then applied without a restart. **Decided (owner, Q1, 2026-12-21): option B, the installer record v3.**
- **Option A, a new record kind 8.** Costs: a new map code proved against every damage rule (A13), `Keys` widened past `u8`, `ROLLBACK_KINDS` extended, and a required kind with no item yet re-opens the first-recovery-rule residual that m2-mqtt-client solved for MQTT only by exempting it (A13): a required kind can be neither exempted (a double fault would silently lose shedding) nor required before its first item (a cut in the first collection after the mark latches the unit). It needs a probe like m2-mqtt-client 0.4 plus new map rules. Risk: flash-format safety path.
- **Option B, installer record v3 (chosen).** `InstallerV3 { v2: InstallerV2, shedding: SheddingV1 }` (postcard nests inline, A31 of m2-mqtt-client), about 20 B more. It is the kind the 2.7–2.9 condition itself named ("a required kind (the installer record)"). Costs: none in `nvs-map`; the installer record is already required, gates the mark, and when unreadable gives 0 mA, so charging is already blocked (A14). Two resources (limits and shedding) write one record, serialised by the existing installer job (a second PUT while one is staged: 503 `busy`). Before the mark a v2 record is rewritten in v2 (A15), so a shedding PUT before the mark is 409 `image_not_confirmed`.
- **Chosen: B** (owner, Q1). Option A is not built.
- **Fields (`SheddingV1`):** `enabled` bool, `power_limit_w` u32 (0 = none), `current_limit_ma` u32 (0 = none), `refresh_delay_s` u16, `fallback` u8 (`stop` 0, `min` 1), `rise_filter_s` u16. Bounds in the table below.
- **Absent installer record** (fresh unit): shedding disabled; charging is blocked anyway until commissioning. **v1/v2 record:** shedding disabled, no warning. **Unreadable:** the existing fail-safe (0 mA, gate closed) plus the shedding status `settings_unreadable`.
- **Apply:** after a successful store, the config task writes the settings and a revision into a cross-core cell (`SHEDDING_SETTINGS`, one critical section); core 1 reads it at the start of every turn (a level, like the update hold). Applied within 1000 ms of the store (A7). A failed store applies nothing (503 `storage_error`). A limits PUT keeps the stored shedding fields and a shedding PUT keeps the stored maximum and phase count.
- **Wear:** writes only on installer PUTs, as the installer record today: a few per year. Readings and shedding state: 0 writes (INV9).

### D9. MQTT: the sixth topic
- `Quantity::GridPowerLimit` (W, thousandths: mW), `COUNT` 6. Topic field `grid_power_limit_topic`, optional, in the `mqtt` record (owner).
- **Record v3:** `MqttV3 { v2: MqttV2, grid_power_limit_topic: String<52> }`. v1 and v2 read the topic as empty. With every field at its bound the record is 550 B (A12).
- **Record size (owner, Q2, 2026-12-21: raise the limit if there is margin, else a combined bound).** Two outcomes, chosen by probe 0.5:
  - *Raise:* `MAX_RECORD_LEN` 512 → 560 B (550 B + 10 B reserved for M6's TLS fields). Each topic keeps 52 B with no combined rule. Costs: +48 B per `RecordBytes` value (manager write op, the boot load's 7 records on the heap), +48 B on the encoder's stack frame, +48 B in each of `RecordMap`'s two buffers (A12a), and a larger largest item for the map (wear figures and power-cut tests rerun).
  - *Combined bound:* `MAX_RECORD_LEN` stays 512 B; the six measurement topics together hold at most 264 B (each still ≤ 52 B). Largest record: 497 − 265 (five topics with their length bytes) + 6 + 264 = 502 B, 10 B left for M6. A breach is 422 `invalid_field` naming the dynamic-limit topic.
  - **Decision rule:** raise if probe 0.5 shows (a) the L2 main-stack high-water at least 128 B under its 24,576 B bound and every classic main-stack margin at least 32 B with the raise and the rest of this change's statics (0.3), (b) no `nvs-map` page, frame or walk rule broken by a 560 B record (its exhaustive damage tests and the random power-cut property pass at 560 B), and (c) the wear figures stay under the test bound of 0.011 erases per write. Otherwise, the combined bound. The spec deltas carry the combined bound; task 0.5 replaces it with the plain 52 B rule if the raise wins.
  - Rejected: shorter per-topic bounds (the owner kept 52 B in Q5 of m2-mqtt-client); the topic in the installer record (couples the MQTT task to a second record, and contradicts the owner).
- **PUT semantics:** an absent `grid_power_limit_topic` keeps the stored one (as the password), an empty string clears it: a client that does not know the field never removes a limit that only lowers.
- **Retained rule:** a retained message on the power-limit topic always reaches its cell, marked retained, whatever `use_retained` (I1 amended for this quantity only); I13 still applies. It can only lower the effective limit.
- Cost: one more cell (16 B) and one more `live_stored` counter (4 B), one more live-seen bit; one more SUBSCRIBE at connect.

### D10. API
- `GET`/`PUT /api/v1/installer/shedding` (installer session): the `SheddingV1` fields as `enabled`, `power_limit_w` (null = none), `current_limit_ma` (null = none), `refresh_delay_s`, `fallback` (`stop` | `min`), `rise_filter_s`. PUT is the whole document (an absent field is 400 `invalid_body`). 422 per field, 409 before the mark, 503 `busy`/`storage_error`.
- State: `limits.caps.load_shedding`; `closed_gates` may hold `load_shedding`; a `shedding` object: `state` (`off`, `active`, `fallback`), `fallback` (`stop`/`min`, when in fallback), `reason`, `cap_ma`, `computed_ma`, `power_limit_w` (effective, dynamic included, or null), `inputs` (per used quantity: `status` of D2, `value_milli`, `age_ms`, and `retained` when its retained value is in use). `installer.shedding_rev` like `limits_rev`; the configured settings stay off the stream.
- The installer MQTT resource reports the sixth topic and its reading.
- To keep `api::state::Snapshot` small on the main stack (A20), the per-input view lives in its own cross-core cell written by core 1 at publish and rendered by its own non-inlined function; `Snapshot` grows by the cap entry and a few status bytes only. Task 0.3 measures it.
- Additive within v1 (`api_version` unchanged before release).

### D11. UI and user documentation
- Settings → "Load shedding" replaces the placeholder (installer, PIN): the settings with one-line help and examples; the live status: each input with its value and age, the cap, the fallback and its reason in plain words.
- The MQTT section gains "Power limit (optional)"; on a single-phase unit the L1 field is labelled "Phase the charger is on".
- Charge screen: the banner names load shedding when it binds or pauses ("Paused: no recent meter data" rather than "input_stale").
- `docs/load-shedding.md`, for a non-technical reader: what it does, the settings with worked examples, what happens when data stops, how to choose the refresh delay. `docs/mqtt-meter-recipe.md` gains the dynamic-limit topic.
- A readability review by a fresh agent briefed as a non-technical reader, then the owner (tasks 7.x).
- **UI budget (owner, Q6, 2026-12-21):** raised from 92,160 B to 102,400 B (the `web-ui` delta and `build.rs`); about 12.7 KB left before this change (A18).
- **User documentation in English only** (owner, Q7). UI texts stay in the EN and FR locale files, as every UI text.

### D12. Budgets
| Item | Estimate | Check |
|---|---|---|
| `release esp32` flash | +20 to +30 KB (shedding module, resource, UI strings); change cap +30,000 B via `NOVA_SIZE_GATE` | tasks 4.5, 8.1 |
| Record size (Q2) | raise: +48 B × (records held at boot + write ops in flight) on the heap, +48 B encoder frame, +96 B in `RecordMap`; combined bound: 0 B | task 0.5 |
| Statics, classic chip (each = a heap byte, A20) | `Charger` +~450 B (tracker extension ~120 B, EV window 44 B, filter 72 B, estimates and settings ~80 B, state ~100 B); `MQTT_READINGS` +20 B; config copies of `MqttSettings` +2 × 56 B and of the shedding settings +2 × 24 B; `SHEDDING_SETTINGS` ~32 B; per-input view cell ~120 B; total about 800 B | task 0.3 (probe), 8.1 |
| Main stack | `parse_mqtt` (6,672 B) gains a 52 B topic per DTO copy; state render gains the shedding object in its own frame; L2 margin 304 B | task 0.3 decides the render layout before group 5 |
| Charger build at boot | `Charger::new` returns by value (moved into a `StaticCell`): +~450 B on the boot frame | task 0.3 |
| UI | within the raised budget of 102,400 B (Q6) | task 6.5 |
| Flash writes | installer PUTs only, a few per year; readings 0 per day | INV9, task 4.6 |

### D13. Later work is not blocked
- **M3 HTTP grid input:** the tracker takes readings by quantity with a kind and a receive time; an API cell beside the MQTT cell feeds the same statuses. Source selection per quantity is M3's.
- **Solar divert:** reuses the signed `GridPower`, the tracker and a second `CapSource`; the house estimate is reusable.
- **OCPP 1.6J** (M6): a charging profile is one more `CapSource`, min-combined.
- **TLS** (M6): 10 B left in the `mqtt` record for its flag (D9).

## Defaults and bounds (owner Q3, 2026-12-21: accepted as proposed)

| Setting or constant | Default | Bounds | Why |
|---|---|---|---|
| Refresh delay | 60 s | 5–600 s | above the owner's 30 s periodic report with margin (A21); 5 s for meters reporting every second |
| Rise filter | 60 s | 0–900 s (0 = off) | rides out appliance cycles; upstream smoothed with τ 60 s |
| Fallback | `stop` | `stop`, `min` (6000 mA) | owner |
| Power limit | none | 1,000–500,000 W | within the power plausibility range |
| Current limit per phase | none | 6,000–1,000,000 mA | at least the J1772 minimum |
| N1 span (constant) | 5000 ms | — | longer than a replay burst, shorter than any periodic report |
| EV skew window (constant) | 10,000 ms | — | covers Zigbee + HA + broker latency (A23, unverified) |
| Plausible grid power | −500,000 to 500,000 W | — | any home or small business, 120 V or 230 V |
| Plausible grid current | magnitude ≤ 1,000 A | — | idem |
| Plausible dynamic limit | 0 to 500,000 W | — | 0 means "no power available": stop |
| Voltage | `m2-grid-voltage` | — | not this change |

## Invariants (each has a test task)
- **INV1** A power or current reading older than the refresh delay never contributes to the cap: with a needed input not `live`, the cap is the fallback value. (task 3.3)
- **INV2 (S3 on the output)** For any mix of live, retained and absent readings of every quantity, the effective current is at most the one computed with every retained reading treated as absent. (task 3.7)
- **INV2b (Q5)** A retained reading never changes an input's status, never counts toward N1 and never ends a fallback or a pause; a retained high load lowers the cap in the turn that reads it, fallback included. (task 3.9)
- **INV3 (S5, N1)** After boot, a rev change, or a fallback, no fallback ends before two valid live readings of every needed input with receive times at least 5000 ms apart. (task 3.4)
- **INV4** A reading that lowers the computed cap lowers the resolver's permitted current in the same turn that first reads it. (task 3.6)
- **INV5** While no shedding stop has occurred in the last W s, the applied cap never exceeds any pre-filter cap of the last W s; otherwise never any of those since the stop ended. With W = 0 it equals the pre-filter cap. (task 3.5)
- **INV5b (Q9)** After a shedding stop, the gates closed by shedding reopen in the first turn whose pre-filter cap is 6000 mA or more with every needed input live; the rise filter never delays them. (task 3.5)
- **INV6** Enabling shedding, a shedding cap, or any shedding input never raises the permitted current. (task 3.7)
- **INV7 (S4)** No reading received before a rev change affects the cap after it. (task 3.4)
- **INV8** A payload error or an implausible value on a needed input gives the fallback in the turn that reads it. (task 3.3)
- **INV9** Readings and shedding state cause no flash write. (task 4.6, L2)
- **INV10** With a simulated single-phase vehicle on a three-phase charger and a constant house load, the grid power falls below the limit within 10 readings and never rises above the start. (task 3.8)
- **INV11** With a constant house load, the computed cap does not change by more than 1000 mA between the EV paused and the EV charging (skew rule aside). (task 3.8)
- **INV12** Shedding alone causes at most one pause-resume cycle per 30 s, and a house load that crosses the limit more often than every 30 s keeps the charge paused. (task 3.8)
- **INV13** At low load with periodic reports every 30 s and the default refresh delay, no fallback occurs. (task 3.8, L3 task 9.3)
- **INV14** The EV current term of a cap never exceeds any `$GG` current observed in the 10,000 ms before the meter reading's receipt. (task 3.2)

## Failure modes, by step

Steps that act: T1 read the snapshot into the tracker; T2 take a house estimate; T3 compute and filter the cap; T4 the resolver sets the target (`$SC`, `$FS`, resume); T5 store shedding settings; T6 apply them on core 1; T7 store or decode the `mqtt` v3 record; T8 dispatch a dynamic-limit message.

| Step | Error | Stale input | Retained replay | Reconnect burst | Settings change mid-computation | Nova restart | Controller reboot | MQTT yield (upload) | Clock |
|---|---|---|---|---|---|---|---|---|---|
| T1 | Payload error or implausible: input `error`, fallback at once (INV8) | Past the refresh delay: `stale`, fallback (INV1) | Power, currents: kept as retained value, status unchanged (INV2b); limit: lowers only (INV2) | Readings within ms: N1 not met alone (INV3); a live burst without a gap updates values (R3) | A rev change: every input to `waiting` in the same turn (INV7) | RAM lost: every input `waiting`, fallback (S5) | No effect on inputs | Readings age: `stale` after the delay, fallback (uploads are already held while charging) | Snapshot read before the clock: no future time; a future time counts as stale |
| T2 | No `$GG` in the window: EV term 0 (lower cap) | Not taken for an invalid reading | Taken for the lowering term only, same EV rule (D4.7) | Each valid live reading gives a new estimate; the latest wins | Phase count change: next estimate uses the new `n` | Lost | `$GG` absent during resync: EV term 0 | none taken | Window by receive time; monotonic |
| T3 | Overflow impossible (i64, clamped) | Fallback value; with `stop` the ring is cleared | min with the lowering term, fallback included; never above the normal result (INV2) | While charging, a higher cap passes the filter (W); after a stop the ring restarts at the fresh cap | Limits and W read at the turn start; a raise passes the filter, a lowering applies at once; W change refills the ring | Filter empty: the fresh cap after N1 (boot fallback first) | Cap unchanged; comms loss cap 6 A while down | Fallback | Bucket numbers from monotonic ms |
| T4 | Link refuses or is down: comms loss 6 A, controller heartbeat fallback | Pause (`stop`) or ≤ 6 A (`min`) | n/a | Resume needs N1 + dwell 30 s + min off 30 s (in parallel), never the rise filter | Lowering: next `$SC` at once | Boot: fallback until N1, then dwell | Resync re-sends the current target | Charge held by the update gate | Existing link rules |
| T5 | 503 `storage_error`, running settings unchanged | n/a | n/a | n/a | Second PUT while staged: 503 `busy` | Power cut: old or new record (atomic) | n/a | Store still runs (the yield is MQTT's) | n/a |
| T6 | n/a | Core 1 stalled: no new target, heartbeat pulses stop after the target TTL, controller falls to 6 A | n/a | n/a | One critical section: a turn sees old or new, never a mix | Cell rebuilt from the record at boot | n/a | n/a | n/a |
| T7 | Total topics over 264 B: 422; decode of v4+: `NewerVersion`, MQTT disabled (`mqtt_config_unreadable`) → shedding `no_source` fallback | n/a | n/a | n/a | MQTT store: rev bump → every input `waiting` (INV7), shedding fallback until N1 | v1/v2 read with no dynamic topic | n/a | PUT during yield stored, applied on resume | n/a |
| T8 | Error or implausible: absent, configured limit applies | Never expires (lowers only) | Stored even with `use_retained` off | Latest wins | Rev bump clears it: configured limit until a new message | Lost: configured limit | n/a | Kept | n/a |

Power cut at any step: nothing of shedding is persisted except the installer record (atomic write, `config-storage`). Client gone or cancelled: a staged store completes; its result is dropped. Concurrent request: installer writes are serialised (503 `busy`).

Why it is safe: every path that lacks data lands on the installer's fallback, which is ≤ 6000 mA and never above the last applied cap; every decrease is applied in the turn that reads it; every rise while charging passes the filter, and every restart after a gap passes N1 and the dwell; with the ESP32 dead or stalled, the controller holds its heartbeat fallback (6 A).

## Risks / Trade-offs
- **R1. Blind window (owner decision 2).** A silent meter means "no change" or "broken chain" until the refresh delay passes; during it Nova charges at the last cap. The user sets the delay and the margin. Accepted, stated in the UI help and the user doc.
- **R2. Receive time is not measurement time (R3 of m2-mqtt-client).** A delayed live burst after a reconnect, inside the refresh delay, can update the estimate with older values. Mitigations: errors and staleness per input, the skew rule (D4.1), the rise filter. Residual, accepted.
- **R3. An MQTT settings change pauses a shedding charge** (S4 + N1): every input goes back to `waiting`. Shown in the UI help of the MQTT form when shedding is on.
- **R4. Convergence is iterative** for a single-phase vehicle on a three-phase charger: each step needs a new meter report (D4.5).
- **R5. Restarts are not filtered (owner Q9).** A restart takes the fresh cap after N1 and the dwell; a load that returns right after the resume is caught by the next reading (decreases are immediate). Cycles are bounded by the 30 s dwell and minimum off time (INV12).
- **R8. An old retained replay lowers too much** (option on, publisher dead or slow): the cap stays low, or the charge pauses, until a live reading of that quantity replaces it or the rev changes. Safe direction; the state marks the input `retained`, and the UI says the value is a stored one.
- **R6. Budget.** Main-stack margin 304 B at L2 (task 0.3 decides the render layout; task 0.5 the record size).
- **R7. Dependency.** `m2-grid-voltage` must land first; its interfaces are unverified here (A17, task 0.1).

## Migration Plan
- Installer records v1/v2 read with shedding disabled; the first shedding PUT after the mark writes v3. `mqtt` v1/v2 read with no dynamic-limit topic; the next MQTT PUT writes v3.
- Rollback before the mark: no v3 record exists (A15). Downgrade after the mark: an older image reads installer v3 as `NewerVersion`, unreadable: installer maximum 0 mA, charging blocked until the installer stores the limits again (fail-safe); `mqtt` v3 reads unreadable, MQTT disabled. No downgrade below this change is supported (as for keys 6 and 7).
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
