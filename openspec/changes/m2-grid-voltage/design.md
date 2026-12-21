# Design: m2-grid-voltage

Motivation and scope: `proposal.md`. Requirements: `specs/`. Owner decisions of 2026-12-21: no age limit on a measured voltage; the measured voltage takes precedence over the nominal one for the energy meter (and later for shedding); the accepted range is the link's `$SV` range, 80–480 V; the controller receives the effective voltage with `$SV` (≥ 1 V change, ≥ 30 s apart). Verification levels: L1 host, L2 esp-emu esp32s3, L3 hardware.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | Core 1 integrates energy as `mV × mA × phases × ms` with the voltage of `Turn::voltage_mv`, today `cfg.link.voltage_mv`, the configured nominal voltage. `power_w` in the charger snapshot uses the same value. | `crates/evse-core/src/charger/energy.rs:22-24`, `:64-72`, `:138`; `crates/evse-core/src/charger/mod.rs:695-701`, `:854` |
| A2 | The counters clamp the voltage at `MAX_VOLTAGE_MV` = 260000 mV, the top of the nominal range; core 0's plausibility bound on an energy delta assumes it. | `energy.rs:13-16`, `:198`; `m2-phases-energy-meter` design D1 step 2 |
| A3 | The nominal voltage is validated to 100000–260000 mV and applies at restart (installer system resource). | `openspec/specs/config/spec.md:126`; `openspec/specs/local-api/spec.md:235-236` |
| A4 | The link sends `$SV <cfg.voltage_mv>` at resync (clamped to 80000–480000 mV) and treats a later `$GG` voltage that differs from it as a controller reboot; a voltmeter build that rejects `$SV` disables that check (`VoltageCheck::Skipped`). The link has one command in flight at a time. | `crates/rapi/src/link/config.rs:1-4`, `:40-42`, `:83`; `crates/rapi/src/link/ops.rs:80`; `crates/rapi/src/link/mod.rs:114-122`; `crates/rapi/src/link/replies.rs:317-323`; spec `rapi-link` "Lost reboot notices are detected" |
| A4b | On the controller, `$SV` only sets `m_Voltage` in RAM (no EEPROM write); a reboot restores the build default (`MV_FOR_L2` 240000 or `MV_FOR_L1` 120000 mV). | `../open_evse/firmware/open_evse/rapi_proc.cpp:605-610`; `J1772EvseController.h:646`; `J1772EvseController.cpp:779-784` |
| A5 | On boards without a voltmeter, the `$GG` voltage is the nominal value set by `$SV`. Only `OPENEVSE_2` builds measure it. | `.local/docs/audit-m0-existing-firmware.md:117`; `../open_evse/firmware/open_evse/open_evse.h:155-169` |
| A6 | `shared::MQTT_READINGS` holds the latest reading per quantity and the settings rev. `snapshot()` copies all of them and the rev in one critical section, so a settings change never falls between them (S4). It is readable from either core. | `firmware/esp32/src/shared.rs:171-175`; `crates/api/src/mqtt/dispatch.rs:54-60`, `:126-155` |
| A7 | `RawReading` has private fields. Its value is read with `value_milli()` (thousandths of a volt for `GridVoltage`, i.e. mV) and its kind with `received()` (`Live` or `Retained`, with the receive time). `live`, `retained` and `with_time_floor` are `pub` but reserved to `api::mqtt::dispatch` (`m2-mqtt-client` condition, safety review 10.12 N1). No structural test enforces it yet. | `crates/evse-core/src/measurement.rs:53-140`; `openspec/changes/archive/2026-12-21-m2-mqtt-client/design.md:403` |
| A8 | `crates/api/tests/mqtt_never_acts.rs` already scans source files with a comment stripper and an identifier scanner; the new structural test can reuse its helpers. | `crates/api/tests/mqtt_never_acts.rs:60-280` |
| A9 | The control turn runs on core 1 (single-core layout on chips before v3.0) and publishes the state snapshot that core 0 renders; it reads nothing from `MQTT_READINGS` today. | `firmware/esp32/src/main.rs:223-271`; `firmware/esp32/src/control.rs:402` |
| A10 | The state renders `measurements.voltage_mv` from the `$GG` voltage as a `MeasurementDoc {value, age_ms, stale}`; Nova-stalled snapshots mark it outdated, and the stream strips its age. | `crates/evse-core/src/charger/mod.rs:690-694`; `crates/api/src/state.rs:157-169`, `:345`, `:397`; `crates/api/src/ws.rs:276` |
| A11 | The L2 suite already runs a broker and publishes on measurement topics (`test_scenario_readings`). | `tests/l2/test_mqtt.py:546`; `tests/l2/mqtt_support.py` |
| A12 | The critical section of `MQTT_READINGS` on core 1 costs one copy of 5 × 16 B plus a `u32`, with interrupts masked for that copy. **Unverified on target**: the control turn's worst gap must not move (probe 0.1). | `crates/api/src/mqtt/dispatch.rs:126-131`; A34 of `m2-mqtt-client` |

## Decisions

### D1. A pure selector in `evse-core::grid`
`evse-core` gets a `grid` module (no_std) with `VoltageSelector`:
- state: the rev it last saw, and the accepted reading `(value_mv, received_at_ms)`, if any;
- `observe(rev, reading: Option<RawReading>)`:
  - a rev that differs from the last one drops the accepted reading first (S4);
  - then a reading is accepted when it is `Received::Live`, `value_milli()` is `Ok`, and the value is within 80000–480000 mV;
  - anything else changes nothing;
- `effective(nominal_mv) -> EffectiveVoltage { value_mv, source: Measured { received_at_ms } | Nominal }`.

The `Charger` owns the selector and exposes `observe_grid_voltage(rev, reading)`. It uses `effective(cfg.link.voltage_mv)` wherever it used `cfg.link.voltage_mv` for power and energy (A1), and hands it to the link for `$SV` (D3).

**The range is the link's `$SV` range, 80000–480000 mV (owner: "the controller's bounds").** A usable reading can always be sent with `$SV` unclamped, so Nova and the controller never disagree on the value.
- `MAX_VOLTAGE_MV` of the energy counters rises from 260000 to 480000 mV, and core 0's power bound `MAX_POWER_UW` follows it (`crates/evse-core/src/energy.rs:21-22`): 480000 mV × 80000 mA × 3 still fits easily in `u128`, and `energy_nj` (`u64`, wrapping) is unaffected. The configured nominal range stays 100000–260000 mV.
- *Alternatives:* upstream's 60–300 V (60 V is below every mains grid and would be clamped to 80 V by the link), the nominal range 100–260 V (rejected by the owner as less flexible).

**No age limit (owner).** The voltage moves slowly, and here it changes only the metered energy.
- *Alternatives:* a fixed bound (10 min), or a setting. Both rejected by the owner.

**Retained replays are never accepted.** Even with "use retained values" on, `m2-load-shedding` will divide a live power by this voltage. A retained voltage combined with a live power is exactly the mix that condition S3 forbids on the output. Refusing it here keeps one rule for both consumers. The cost is small: the next live voltage arrives within the meter's reporting interval.

### D2. The control turn reads the cell
At the start of each control turn, `control.rs` takes `MQTT_READINGS.snapshot()` and passes the rev and the `GridVoltage` reading to `observe_grid_voltage`, before `handle_tick` / `handle_bytes`.
- One critical section per turn (A12).
- Only the latest reading of the turn is seen. A usable reading followed, before the next turn, by an error or a retained replay is missed. The previous accepted value then stays, which is harmless.
- *Alternative:* core 0 computes the effective voltage and sends it to core 1 through a channel. Rejected: one more queue and one more owner of the rev memory, for no gain.

### D3. The controller follows the effective voltage (owner)
Why: the controller computes its own energy and power with its `m_Voltage` (LCD figures, the `$GU` total that the installer import reads). Keeping it on the nominal voltage would make them drift from Nova's.
- **Link input.** `Link::set_voltage(mv)` replaces the fixed `cfg.voltage_mv` as the value to send; the charger calls it with the effective voltage at each turn. The resync `$SV` uses it.
- **Re-send rule** (spec `rapi-link`, "The controller voltage follows the effective voltage"): while synced, `$SV` is queued when the effective voltage differs by ≥ 1000 mV from the last value sent, no sooner than 30000 ms after the previous `$SV`; low priority, after control commands. Never in a boot whose resync `$SV` was rejected. With a ZLinky publishing about once a minute, this is at most about one `$SV` per minute; a flooding publisher is bounded at one per 30 s.
- **Voltage check reference** ("The voltage check follows the accepted value"): `VoltageCheck::Accepted(mv)` becomes `Accepted { reference, pending: Option<mv> }`.
  - `$OK` makes the sent value the reference.
  - Until a final answer, both values match. A timeout keeps both until a later `$SV` is accepted, because the controller may or may not have applied it.
  - `$NK` while synced disables the check (`Skipped`) until the next resync.
  - One command in flight (A4) means a `$GG` answered after the `$OK` reflects the new value. No false detection.
- **Blind spot unchanged.** A reference equal to the controller's boot default (A4b) cannot reveal a lost reboot, as today with a 240 V nominal. With a measured voltage the reference rarely equals 240000 mV exactly. The two other detectors and the 5 s `$GC` correction stay.
- **No EEPROM wear** (A4b).
- *Alternative:* keep `$SV` nominal (the first draft). Rejected by the owner: the controller's figures would drift from Nova's.

### D4. State and stream
`measurements.voltage_mv` becomes the effective voltage. `measurements.voltage_source` is added (`measured` | `nominal`).
- **Measured:** `age_ms` is the time since the reading was received, and `stale` is false whatever the age (no expiry). A Nova-stalled snapshot still marks it outdated (A10), like every measurement.
- **Nominal:** `age_ms` 0 and `stale` false.
- The `$GG` voltage is no longer rendered: on the supported boards it only echoes `$SV` (A5).
- The stream keeps stripping ages (A10).
- `api_version` is unchanged: the API is unpublished (memory rule "no api_version bump before release").

### D5. Structural test
`crates/api/tests/grid_readings_built_by_dispatch.rs` reuses the scanner of A8. It fails when `RawReading::live`, `RawReading::retained` or `with_time_floor` appears in a non-test source file other than `crates/api/src/mqtt/dispatch.rs` and `crates/evse-core/src/measurement.rs`. It carries its own self-test, written like `the_scanner_catches_what_it_must_and_only_that`.

### D6. UI and documentation
- **Charge details:** the voltage with "measured, N s ago" or "configured value".
- **Installer system page:** a hint under the nominal voltage field, plus the measured value when one is in use.
- French and English texts, plain words; French says "firmware", never "micrologiciel" (owner).
- **Documentation:** a short "Voltage" section in `docs/mqtt-meter-recipe.md`, for non-technical readers. It says what the voltage topic does, that the last value stays in use, and when the configured value applies.

## Failure modes

| Step / event | Behaviour |
|---|---|
| No voltage topic configured, or MQTT disabled | Nominal voltage; energy exactly as today. |
| Payload error, out-of-range value | Ignored; the previous accepted value or the nominal voltage stays. |
| Retained replay (option on or off) | Ignored. |
| Broker unreachable for hours | The last accepted value stays (owner: no expiry). |
| MQTT settings stored (rev bump) | The accepted value is dropped at the next turn; nominal until the next live usable reading. |
| Upload yield (MQTT down during an update) | The value stays; no charge runs during an update anyway. |
| Nova restart | RAM only: nominal until the first live reading after boot. Energy saved before the restart is unaffected. |
| Controller reboot with `$AB` | Resync sends `$SV` with the current effective voltage; it becomes the reference. |
| Controller reboot, `$AB` lost, after a voltage change | `$GG` shows the build default (240000 or 120000 mV), which differs from the accepted reference: lost reboot detected (D3). Blind only if the reference equals that default. |
| `$SV` re-send times out | Both values match until a later `$SV` is accepted (no false detection). |
| `$SV` re-send rejected while synced | Voltage check off until the next resync; the other detectors remain. |
| Voltage flapping or a flooding topic | At most one `$SV` per 30 s; changes under 1 V are not sent. |
| Two readings between two turns | Only the latest is seen (D2); never newer than the cell. |
| Core 1 stalls | The state marks every measurement outdated as today (A10). |
| Wrong voltage published within range (e.g. 250 V on a 230 V grid) | Energy off by that ratio (+8.7 %). Accepted: the user's meter is trusted for energy, and it never moves the current in this change. |

## Budget

- Flash: selector, glue, state field and UI strings, a few KB on `release esp32`. Measured in task 3.3, against the gate's headroom.
- RAM: about 24 B in the `Charger` on core 1. No heap. No change on the core-0 main stack.
- Flash writes: none. The reading is RAM only, and no record changes.

## Risks / Trade-offs

- [A wrong but plausible voltage is kept forever] → The owner accepted this (no expiry). Its effect is bounded by the 80–480 V range, it touches only the energy figures (Nova's and the controller's), and the state shows the source and age so the user can see it.
- [The cross-core read moves the control turn's worst gap] → Probe 0.1 measures it at L2 before implementation.
- [`m2-load-shedding` later needs freshness for power and currents] → This change specifies only the voltage. Those quantities get their own rules there, against the shedding refresh delay.
- [The `$SV` re-send weakens lost-reboot detection] → The reference follows only accepted values, a pending or timed-out value also matches, and an L1 property test plus an L2 scenario check that a reboot after a voltage change is still detected. `senior-dev` reviews the link code.
