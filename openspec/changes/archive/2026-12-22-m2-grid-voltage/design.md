# Design: m2-grid-voltage

Motivation and scope: `proposal.md`. Requirements: `specs/`. Owner decisions of 2026-12-21: no age limit on a measured voltage; the measured voltage takes precedence over the nominal one for the energy meter (and later for shedding); the accepted range is the link's `$SV` range, 80–480 V; the controller receives the effective voltage with `$SV` (≥ 1 V change, ≥ 30 s apart). Verification levels: L1 host, L2 esp-emu esp32s3, L3 hardware.

## Assumptions

| # | Fact the design relies on | Evidence |
|---|---|---|
| A1 | Core 1 integrates energy as `mV × mA × phases × ms` with the voltage of `Turn::voltage_mv`, today `cfg.link.voltage_mv`, the configured nominal voltage. `power_w` in the charger snapshot uses the same value. | `crates/evse-core/src/charger/energy.rs:22-24`, `:64-72`, `:138`; `crates/evse-core/src/charger/mod.rs:695-701`, `:854` |
| A2 | The counters clamp the voltage at `MAX_VOLTAGE_MV` = 260000 mV, the top of the nominal range; core 0's plausibility bound on an energy delta assumes it. | `energy.rs:13-16`, `:198`; `m2-phases-energy-meter` design D1 step 2 |
| A3 | The nominal voltage is validated to 100000–260000 mV and applies at restart (installer system resource). | `openspec/specs/config/spec.md:126`; `openspec/specs/local-api/spec.md:235-236` |
| A4 | The link sends `$SV <cfg.voltage_mv>` at resync (clamped to 80000–480000 mV) and treats a later `$GG` voltage that differs from it as a controller reboot; a voltmeter build that rejects `$SV` disables that check (`VoltageCheck::Skipped`). The link has one command in flight at a time. | `crates/rapi/src/link/config.rs:1-4`, `:40-42`, `:83`; `crates/rapi/src/link/ops.rs:80`; `crates/rapi/src/link/mod.rs:114-122`; `crates/rapi/src/link/replies.rs:317-323`; spec `rapi-link` "Lost reboot notices are detected" |
| A4b | On the controller, `$SV` only sets `m_Voltage` in RAM (no EEPROM write); a reboot restores the build default (`MV_FOR_L2` 240000 or `MV_FOR_L1` 120000 mV; `MV_FOR_L2` is `#ifndef`-guarded with a commented 230000 "for most of the world", so a build may use 230000). Other build defaults are possible but unknown. | `../open_evse/firmware/open_evse/rapi_proc.cpp:605-610`; `J1772EvseController.h:646`; `J1772EvseController.cpp:779-784`; `open_evse.h:217-222` |
| A4c | The frame's value is read when the frame is taken (`Op::command(cfg)`), but the `$OK` handler sets the reference from `self.cfg.voltage_mv` again, when the reply arrives. Harmless while the value is fixed; wrong once it can move between the two (D3). | `crates/rapi/src/link/ops.rs:68`, `:80`; `crates/rapi/src/link/replies.rs:317-320` |
| A4d | While synced the scheduler picks, in order: a due `$GS`, control commands, pulses, fresh-target control commands, `$SB`, feature commands, polls, then `$GU` and the console. | `crates/rapi/src/link/mod.rs:770-820` |
| A5 | On boards without a voltmeter, the `$GG` voltage is the nominal value set by `$SV`. Only `OPENEVSE_2` builds measure it. | `.local/docs/audit-m0-existing-firmware.md:117`; `../open_evse/firmware/open_evse/open_evse.h:155-169` |
| A6 | `shared::MQTT_READINGS` holds the latest reading per quantity and the settings rev. `snapshot()` copies all of them and the rev in one critical section, so a settings change never falls between them (S4). It is readable from either core. | `firmware/esp32/src/shared.rs:171-175`; `crates/api/src/mqtt/dispatch.rs:54-60`, `:126-155` |
| A7 | `RawReading` has private fields. Its value is read with `value_milli()` (thousandths of a volt for `GridVoltage`, i.e. mV) and its kind with `received()` (`Live` or `Retained`, with the receive time). `live`, `retained` and `with_time_floor` are `pub` but reserved to `api::mqtt::dispatch` (`m2-mqtt-client` condition, safety review 10.12 N1). No structural test enforces it yet. | `crates/evse-core/src/measurement.rs:53-140`; `openspec/changes/archive/2026-12-21-m2-mqtt-client/design.md:403` |
| A8 | `crates/api/tests/mqtt_never_acts.rs` already scans source files with a comment stripper and an identifier scanner; the new structural test can reuse its helpers. | `crates/api/tests/mqtt_never_acts.rs:60-280` |
| A9 | The control turn runs on core 1 (on ESP32 chips before v3.0, in a top-priority thread on core 0) and publishes the state snapshot that core 0 renders; it reads nothing from `MQTT_READINGS` today. | `firmware/esp32/src/main.rs:223-232`; `firmware/esp32/src/control.rs:402` |
| A10 | The state renders `measurements.voltage_mv` from the `$GG` voltage as a `MeasurementDoc {value, age_ms, stale}`; Nova-stalled snapshots mark it outdated, and the stream strips its age. | `crates/evse-core/src/charger/mod.rs:690-694`; `crates/api/src/state.rs:157-169`, `:345`, `:397`; `crates/api/src/ws.rs:276` |
| A11 | The L2 suite already runs a broker and publishes on measurement topics (`test_scenario_readings`). | `tests/l2/test_mqtt.py:546`; `tests/l2/mqtt_support.py` |
| A12 | The critical section of `MQTT_READINGS` on core 1 costs one copy of 5 × 16 B plus a `u32`, with interrupts masked for that copy. **Probe 0.1 (L2, esp32s3 `test` image at 68f061ee, 4 baseline and 2 probe runs, the read `black_box`ed at the top of each control turn):** RAPI `gap_worst_ms` 1012–1047 ms without the read, 1022–1046 ms with it (limit 2000 ms); `round_trip_worst_ms` 26–48 ms in both; stuck turns 0 in all 14 reads; turn count at the end of the 130 s charge window 750–753 vs 750–754; image +112 B. No change beyond run-to-run noise: D2 stands. | `crates/api/src/mqtt/dispatch.rs:126-131`; A34 of `m2-mqtt-client`; probe 0.1 report (2026-12-21) |
| A13 | The MQTT receive time and the control turn's `now` are both `embassy_time::Instant` in ms: a reading's `at_ms` can be compared with the charger clock. | `firmware/esp32/src/mqtt.rs:147-148`; `firmware/esp32/src/control.rs:50-51`; `crates/evse-core/src/measurement.rs:53-56` |
| A14 | The controller also resets `m_Voltage` to the build default without a reboot when its service level is set (the automatic L1→L2 switch on the first charge after a POST with the vehicle plugged, the LCD setup menu, `$SL`, never sent by Nova), and in the same call sets its current back to its maximum (`SetCurrentCapacity(GetMaxCurrentCapacity(),0,1)`). Nova's volatile `$SC` is lost, as after a reboot: the voltage check is the immediate detector of it, and the detection is needed, not false. | `../open_evse/firmware/open_evse/J1772EvseController.cpp:770-791`, `:1596-1603`; `main.cpp:1305-1309`; `rapi_proc.cpp:560` |
| A15 | OpenEVSE_Emulator has no `$SV`. The relay with `--augment` (the L2 default) answers `$SV` itself and rewrites the `$GG` voltage to it; its `reboot` command forgets that voltage (the simulator's own 240000 mV shows again) but always sends `$AB`: no command reboots without `$AB` today. | `tools/nova-rapi-relay/README.md:33`, `:61`; `tools/nova-rapi-relay/nova_rapi_relay/augment.py:150`, `:203-209`; `../OpenEVSE_Emulator/src/emulator/evse.py:323` |
| A16 | `rapi::link` exports `MIN_VOLTAGE_MV` (80000) and `MAX_VOLTAGE_MV` (480000), and `evse-core` already depends on `rapi`. `MAX_POWER_UW` is computed from the counters' `MAX_VOLTAGE_MV`, so it follows it with no edit. | `crates/rapi/src/link/mod.rs:46-48`; `crates/evse-core/src/energy.rs:15`, `:22` |
| A17 | The contract shows `measurements.voltage_mv: null` for a fresh unit ("Never-observed measurement"), and the API contract check validates every example. | `api/openapi.yaml:156-158`, `:3245`; spec `local-api` "Contract published as OpenAPI" |
| A18 | Per-scenario selector tests can live outside `src/`: `evse-core` keeps its tests in `crates/evse-core/tests/`. Today only `dispatch.rs` and `measurement.rs` name `RawReading::live`, `::retained` or `with_time_floor`, and no other `::live` or `::retained` path exists in `crates/` or `firmware/` (methods named `live` exist, called with `.`). | `ls crates/evse-core/tests`; `grep -rnE '::(live\|retained)\b'` on 2026-12-21 |
| A19 | **Verified at L3 on v8.2.3 (task 5.1, 2026-12-22: 229999, 236437 and 239999 echoed exactly):** a v8 controller echoes any `$SV` value exactly in `$GG`, non-round values included. A4b is v9 source (`int32` stored as received). A controller that rounds would make every `$GG` differ from the reference: a resync loop, bounded by the loop breaker (D3). | A4b; safety review 0.3 M2; task 5.1 |
| A20 | **Unverified, not load-bearing:** the Linky's URMS1 is published in whole volts, so a 240 V or 230 V grid gives exactly a controller default. D3 "Never at a controller default" removes the dependency on it. | safety review 0.3 H1 |
| A21 | A `$NK` without a sequence id, a `$NK` for a checksum error and an unusable reply are not final answers: the attempt fails as on a timeout. Any matched reply (a poll's included) resets the consecutive-failure count, so an always-unanswered command never takes the link down while polls succeed. | `crates/rapi/src/link/replies.rs:105-112`; spec `rapi-link` "Timeout and retry with a fresh sequence id" |
| A22 | A controller that resets buffers the frames it receives from the opening of its serial port, about 1.5 s before its `$AT 00`, and runs them right after `$AB`. | `crates/rapi/src/link/mod.rs:177-181` |
| A23 | Disabling MQTT is a store of the MQTT settings like any other: `stage_mqtt`, then `Completion::MqttStored`, which bumps the rev and clears the cells. A failed store (`MqttRefused`) bumps nothing and keeps the old settings running. L1 by reading; L2 in task 3.2. | `crates/config/src/manager.rs:1224-1237`, `:1419-1426`; `firmware/esp32/src/mqtt.rs:186-190` |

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
- One pair of constants: the selector and the counters use the link's `rapi::link::{MIN_VOLTAGE_MV, MAX_VOLTAGE_MV}` (A16), so the three bounds cannot drift apart. The counters' own `MAX_VOLTAGE_MV` (260000 mV) becomes the link's 480000 mV.
- Core 0's power bound `MAX_POWER_UW` follows it with no edit (A16): 480000 mV × 80000 mA × 3 still fits easily in `u128`, and `energy_nj` (`u64`, wrapping) is unaffected. The plausibility bound on a delta loosens by 480/260; it guards against a corrupt or wrapped delta, which stays far outside it. `power_w` peaks at 115200 W, inside `i32` (the comment at `charger/energy.rs:204` is updated). The configured nominal range stays 100000–260000 mV.
- **Line to neutral.** `GridVoltage` is the voltage per phase, line to neutral (`measurement.rs` module doc), like the nominal voltage. A three-phase meter's line-to-line value (about 400 V) is inside the range and would be accepted, with the energy then 74 % high. The range cannot tell the two apart; the user documentation and the installer hint say which value to publish (D6). **No check in code (owner, 2026-12-21): the user is responsible for the topic they configure.**
- *Alternatives:* upstream's 60–300 V (60 V is below every mains grid and would be clamped to 80 V by the link), the nominal range 100–260 V (rejected by the owner as less flexible).

**No age limit (owner).** The voltage moves slowly, and here it changes only the metered energy.
- *Alternatives:* a fixed bound (10 min), or a setting. Both rejected by the owner.

**Retained replays are never accepted.** Even with "use retained values" on, `m2-load-shedding` will divide a live power by this voltage. A retained voltage combined with a live power is exactly the mix that condition S3 forbids on the output. Refusing it here keeps one rule for both consumers. The cost is small: the next live voltage arrives within the meter's reporting interval.
- A retained replay that replaces a live reading in the cell after a reconnect (`m2-mqtt-client` D11 "Reconnect") is ignored too: the accepted value and its receive time stay (design review 10.1 of that change: the consumer keeps the newest live time itself).
- A live replay (condition N1: zigbee2mqtt or Home Assistant republishing its cache at restart) is accepted like any live reading. Harmless here: it carries the last value the meter measured, and it only moves the energy. `m2-load-shedding` applies N1 wherever a reading raises a current.
- Within a rev the cell's receive time never decreases (I5 of `m2-mqtt-client`), so an accepted reading is never replaced by an older one; the property test 1.2 checks the outcome, not this mechanism.

### D2. The control turn reads the cell
At the start of each control turn, `control.rs` takes `MQTT_READINGS.snapshot()` and passes the rev and the `GridVoltage` reading to `observe_grid_voltage`, before `handle_tick` / `handle_bytes`.
- One critical section per turn (A12).
- Only the latest reading of the turn is seen. A usable reading followed, before the next turn, by an error or a retained replay is missed. The previous accepted value then stays, which is harmless.
- *Alternative:* core 0 computes the effective voltage and sends it to core 1 through a channel. Rejected: one more queue and one more owner of the rev memory, for no gain.

### D3. The controller follows the effective voltage (owner)
Why: the controller computes its own energy and power with its `m_Voltage` (LCD figures, the `$GU` total that the installer import reads). Keeping it on the nominal voltage would make them drift from Nova's.
- **Link input.** `Link::set_voltage(mv)` replaces the fixed `cfg.voltage_mv` as the value to send; `observe_grid_voltage` calls it with the effective voltage at each turn. A value outside 80000–480000 mV is ignored (it cannot occur: the nominal range is narrower and the selector refuses the rest). The resync `$SV` uses it.
- **The frame carries its value (A4c).** The value is fixed when the frame is taken, in the operation itself (for example `Op::SetVoltage(mv)`, and the resync step with its value), and every answer is judged against the value of the in-flight frame, never against the current input. Otherwise a `set_voltage` between the frame and its `$OK` would make the reference a value the controller never received, and the next `$GG` a false lost reboot.
- **Never at a controller default (safety review 0.3 H1).** A `$SV` never carries 120000, 230000 or 240000 mV, the known build defaults (A4b): such a value is sent as value − 1 mV (239999 for 240000), and the reference is the value sent. This applies to the resync `$SV` too, so a 240 V or 230 V nominal, or a whole-volt measured voltage (A20), no longer hides a reboot. The energy meter keeps the true value; the 1 mV on the wire is below every display and below the 1000 mV re-send step. A build with another default stays blind only when the reference equals it.
- **Re-send rule** (spec `rapi-link`, "The controller voltage follows the effective voltage", "Voltage re-sends are spaced and yield to control" and "A synced SV follows a matching GG"), while synced and the check is `Accepted`:
  - due when an earlier `$SV` of this boot has no final answer (it is re-sent with **that same value**), else when the effective voltage differs by ≥ 1000 mV from the reference;
  - never sooner than 30000 ms after the previous `$SV` attempt, the resync one included, whatever its answer (the resync `$SV` itself is never delayed);
  - **only as the next frame after a `$GG` reply whose voltage matched the reference or the unresolved value** (H2). Without this, a controller that reboots without `$AB` just before a synced `$SV` would accept it, and its `$OK` would make the new reference the value the rebooted controller now holds: the reboot would never be seen by the voltage check. With it, the controller was seen not rebooted one frame earlier; the residual window is the few ms between that reply and the `$SV`, covered by the `$GS` detectors and the 5 s `$GC` correction as today. The window is also bounded in time: the `$SV` goes out only while `now_ms` ≤ the reply time + 50 ms (`voltage::WINDOW_MS`, code review 1.7), so a late `poll_transmit` after a core stall sends nothing until the next matching `$GG`;
  - never in a boot whose resync `$SV` was rejected, nor after a rejection while synced (`Skipped`);
  - after 3 consecutive synced `$SV` without a final answer, none until the next resync, and the check becomes `Skipped` (safety review 0.3 L2: polls reset the failure count, A21, so the link would never go down and the retry would last forever).
  - With a ZLinky publishing about once a minute, this is at most about one `$SV` per minute; a flooding publisher is bounded at one per 30 s.
- **Priority (A4d).** In `pick_synced`, after the feature commands and before the polls, and only in the slot right after a matching `$GG` reply: every control command, pulse, `$SY` clear and `$SB` that is due goes first (then the window closes and the next `$GG` reopens it). A `$SV` already in flight delays a current change by at most one round trip (≤ 2000 ms), like a poll in flight; the 30 s spacing bounds this to once per 30 s.
- **Voltage check reference** ("The voltage check follows the accepted value"): `VoltageCheck::Accepted(mv)` becomes `Accepted { reference, unresolved: Option<mv> }`.
  - `$OK` makes the frame's value the reference and clears `unresolved`.
  - No final answer — a timeout, a `$NK` without the sequence id, a `$NK` for a checksum error or an unusable reply (A21, M3) — sets `unresolved` to the frame's value; both values match until a final answer, because the controller may or may not have applied it. Since the retry carries the same value, at most two values ever match: the set never grows.
  - `$NK` with the frame's sequence id while synced disables the check (`Skipped`) until the next resync.
  - One command in flight (A4) means no `$GG` is answered while a `$SV` waits; a `$GG` answered after the `$OK` reflects the new value. No false detection.
  - `$AB`, a detected lost reboot or a link loss reset the boot facts as today: the resync `$SV` starts a fresh reference.
  - **Frame run after a POST (A22, H2 variant).** A `$SV` received by a controller that just reset is run after its `$AB`; if Nova timed it out, its value is `unresolved` and matches what the rebooted controller holds. The `$AB` itself still reports the reboot; if the `$AB` and `$AT 00` are both lost, the H2 window makes this need a reset in the few ms after a matching `$GG`, and the other detectors remain.
- **Loop breaker (safety review 0.3 M2).** A controller that does not echo `$SV` exactly (A19, unverified on v8) would make each `$GG` look like a reboot: resync, target re-sent, again. After 2 lost reboots reported by the voltage check alone (no `$AB`, no `$GS` detector) within 60000 ms, the check is `Skipped` for every later controller boot until Nova restarts, and the warning `voltage_check_disabled` is shown. The resync still sends `$SV` (the controller's figures), no synced re-send follows (the check is not `Accepted`).
- **Service-level change (A14, M1).** A controller that switches its service level resets `m_Voltage` to its default and its current to its maximum, without rebooting. Nova's `$SC` is lost as after a reboot, so the voltage check's detection is needed: the target is re-sent and the resync re-sends `$SV`. With "Never at a controller default" the reference can never equal that default, so the detection always fires (on the known defaults). The 5 s `$GC` correction is the second line, as today.
- **Blind spot reduced.** With the H1 rule, the known defaults (120000, 230000, 240000 mV) are never a reference: the blind spot of today's 240 V nominal is gone. Only a build with an unknown default equal to the reference stays blind; the `$GS` detectors and the 5 s `$GC` correction remain.
- **No EEPROM wear** (A4b).
- *Alternative:* keep `$SV` nominal (the first draft). Rejected by the owner: the controller's figures would drift from Nova's.

### D4. State and stream
`measurements.voltage_mv` becomes the effective voltage. `measurements.voltage_source` is added (`measured` | `nominal`).
- **Snapshot.** `ChargerState::voltage_mv: Option<Value<u32>>` is replaced by the `EffectiveVoltage` of D1 (value and source, with the receive time when measured). It is always present: the nominal voltage exists from boot, so `voltage_mv` is never null any more. Core 1 copies it into the snapshot at each publish; core 0 renders it.
- **Measured:** `age_ms` is `now − received_at_ms` at serve time (same clock, A13), and `stale` is false whatever the age (no expiry).
- **Nominal:** `age_ms` 0 and `stale` false.
- **Nova stalled:** a snapshot older than its maximum age marks the voltage `stale: true` like every measurement, whatever its source (A10, spec `local-api` "Nova stalled"). That is the only way it becomes stale.
- The `$GG` voltage is no longer rendered: on the supported boards it only echoes `$SV` (A5). It stays in the link snapshot, for the voltage check. A voltmeter build (`OPENEVSE_2`, not a supported board) keeps the nominal voltage for energy, as today; using its `$GG` voltage as a source is out of scope.
- **Stream (A10).** For the "state changed" test, the receive time is stripped like the other observation times, so a new reading of the same value sends nothing; a new value or source does. The forced refresh every 5000 ms carries the age.
- **Contract.** `api/openapi.yaml` gets `voltage_source` (required enum) and `voltage_mv` non-null; the fresh-unit example shows the nominal voltage (A17).
- `api_version` is unchanged: the API is unpublished (memory rule "no api_version bump before release").

### D5. Structural test
`crates/api/tests/grid_readings_built_by_dispatch.rs` reuses the scanner of A8. Integration test files cannot import each other: the helpers move to a module both files include (`crates/api/tests/scan/mod.rs`), and `mqtt_never_acts.rs` keeps passing unchanged.
- **Scope.** Every `.rs` file under `crates/*/src/` and `firmware/esp32/src/`, recursively, except `crates/api/src/mqtt/dispatch.rs` and `crates/evse-core/src/measurement.rs`. Test files under `tests/` directories are not scanned, so the selector's tests live in `crates/evse-core/tests/` (A18). An inline `#[cfg(test)]` module in a scanned file is scanned too, to keep the rule simple.
- **Rule.** After comment stripping, it fails on the path segments `::live` and `::retained` and on the identifier `with_time_floor` anywhere. Path segments rather than `RawReading::live`, so an alias (`use ...::RawReading as R; R::live(..)`) is caught too; method calls named `live` (`.live(`) stay allowed (A18).
- **Not scanned (safety review 0.3 L3):** `build.rs` files, `tools/`, `spikes/`, files pulled in by `include!` or `#[path]` from outside the scope, and paths built by macros. None builds a reading today; a consumer added there is a review matter, and D5 says so in its doc comment.
- **Self-test**, written like `the_scanner_catches_what_it_must_and_only_that`: the direct call, an alias, a `with_time_floor` method call and a call inside a `#[cfg(test)]` module are caught; `.live(`, `Received::Live` and the words in a comment are not.

### D6. UI and documentation
- **Charge details:** the voltage with "measured, N s ago" or "configured value".
- **Installer system page:** a hint under the nominal voltage field, plus the measured value when one is in use.
- French and English texts, plain words; French says "firmware", never "micrologiciel" (owner).
- **Documentation:** a short "Voltage" section in `docs/mqtt-meter-recipe.md`, for non-technical readers. It says what the voltage topic does, that the last value stays in use, when the configured value applies, and that the topic carries the voltage of one phase (about 230 V in Europe), not the 400 V between two phases (D1 "Line to neutral"). The installer hint says the same in one line.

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
| Controller reboot with `$AB` | Resync sends `$SV` with the current effective voltage (minus 1 mV at a known default, D3); it becomes the reference. |
| Controller reboot, `$AB` lost, after a voltage change | `$GG` shows the build default (120000, 230000 or 240000 mV), which is never the reference (D3 H1): lost reboot detected at the next `$GG`. Blind only for a build with an unknown default equal to the reference. |
| `$SV` re-send times out | Both values match until a final answer; the next `$SV`, 30 s later, carries the same value (D3), so no third value appears (no false detection). |
| Effective voltage changes while a `$SV` is in flight | The answer is judged against the frame's value (D3, A4c); the new value is sent 30 s later. |
| `$AB` or link loss while a `$SV` is in flight | The command fails as today; the boot facts reset; the resync sends the current effective voltage. |
| `$SV` re-send rejected while synced (`$NK` with its sequence id) | Voltage check off until the next resync; the other detectors remain. |
| Bare `$NK`, checksum-error `$NK` or unusable reply to a `$SV` | Not a final answer: as a timeout, the value is `unresolved` (A21, M3). |
| `$SV` never answered while polls succeed | Retried with the same value every 30 s, 3 times; then no `$SV` and the check `Skipped` until the next resync (D3, L2 of 0.3). |
| Controller reboots without `$AB` just before a synced `$SV` | The `$SV` goes only right after a `$GG` that matched (H2): a reboot before that `$GG` shows in it and is detected, no `$SV` is sent. Residual: a reset in the few ms between that reply and the `$SV`; the `$GS` detectors and the 5 s `$GC` correction remain. |
| `$SV` buffered by a controller in its POST, run after `$AB`, timed out by Nova (A22) | The `$AB` reports the reboot. If `$AT 00` and `$AB` are both lost, the value is `unresolved` and matches: the H2 window makes this a reset within ms of a matching `$GG`; other detectors remain. |
| Controller does not echo `$SV` exactly (A19) | Each `$GG` looks like a reboot; after 2 such detections within 60 s, the check is off until Nova restarts and `voltage_check_disabled` is shown (D3 loop breaker). Before that: two resyncs with the target re-sent, the safe direction. |
| Voltage flapping or a flooding topic | At most one `$SV` per 30 s; changes under 1 V are not sent. |
| Two readings between two turns | Only the latest is seen (D2); never newer than the cell. |
| Core 1 stalls | The state marks every measurement outdated as today (A10). |
| Wrong voltage published within range (e.g. 250 V on a 230 V grid) | Energy off by that ratio (+8.7 %). Accepted: the user's meter is trusted for energy, and it never moves the current in this change. |
| Line-to-line voltage published on a three-phase meter (about 400 V) | Accepted (in range): energy 74 % high, and the controller's figures too. Prevented only by the documentation and the installer hint (D1, D6); no check in code (owner: the user is responsible for the topic). |
| Hostile or careless publisher with broker access | Any value in 80–480 V: energy between 0.35 and 2.1 times the true value, and one `$SV` per 30 s at most. Never the current. The state shows the source. |
| Controller changes its service level (A14) | `m_Voltage` resets to its default and the current to its maximum: Nova's `$SC` is lost. The voltage check reports it at the next `$GG` (the reference is never a default, H1), the target is re-sent and the resync follows. Needed, not false. |
| Nova restarts, controller keeps running | The resync sends the nominal voltage; the controller's figures use it until the first live reading plus at most 30 s. |

### The one acting step: `$SV`

| `$SV` × | Resulting state | Why it is safe |
|---|---|---|
| Error: `$NK` with its sequence id | At resync: check `Skipped`, no `$SV` this boot (as today). While synced: `Skipped` until the next resync. | Fewer detections, no false one; the `$GS` detectors and the 5 s `$GC` correction remain. |
| Error: bare `$NK`, checksum-error `$NK`, unusable reply | As a timeout (next row). | The controller may or may not have applied it: both values match. |
| Error: timeout | `unresolved` holds the value; retried with it after 30 s, at most 3 times, then `Skipped` until the next resync; 3 consecutive failures of any kind make the link down as today. | Both possible controller values match; no false detection; the retry ends. |
| Power cut | Controller: reboots with its default, `$AB` then resync. Nova: restarts, resync with the nominal voltage. | RAM only on both sides; no record written. |
| Restart request (Nova) | As a power cut of Nova alone; nothing to save. | No persisted voltage. |
| Concurrent request | One command in flight; control commands, pulses, `$SY` clears and `$SB` go first (D3 priority). | A `$SV` in flight delays a current change by at most one round trip (≤ 2000 ms), like a poll, at most once per 30 s. |
| Client gone or cancelled | No client: the input is the selector's output. | — |
| Silent controller reboot around the `$SV` | Sent only right after a matching `$GG` (H2), never at a default (H1). | A reboot before that `$GG` is detected; the residual window is ms wide and the other detectors remain. |
| Stale or reordered input | A late reply to an abandoned attempt is discarded by its sequence id (as today); the answer is judged against the in-flight frame's value. A stale MQTT reading cannot be newer than the cell (D2). | The reference is always a value the controller was sent. |

### Invariants (each has a test)

- **G1.** A retained reading, a payload error or an out-of-range value never changes the effective voltage. Task 1.1, 1.2.
- **G2.** After a rev change, the effective voltage is the nominal one until a live usable reading of the new rev. Task 1.1, 1.2.
- **G3.** The effective voltage is always the nominal one or the newest live usable reading seen under the current rev. Task 1.2.
- **L1.** No `$SV` outside 80000–480000 mV is ever sent. Task 1.6.
- **L2.** Every `$SV` sent while synced comes at least 30000 ms after the previous `$SV`. Task 1.6.
- **L3.** A `$GG` voltage equal to the reference or to the unresolved value never reports a reboot. A silent reboot or service-level change that restores a known default (120000, 230000, 240000 mV) is reported at the first `$GG` after it, unless it falls between a matching `$GG` reply and the `$SV` that directly follows it (the residual window, D3). Task 1.6.
- **L4.** The reference is the value of the frame the controller accepted, whatever `set_voltage` did while it was in flight. Task 1.5.
- **L5.** No `$SV` is sent after a `$SV` rejected with its sequence id, or after 3 synced `$SV` without a final answer, until the next resync. Task 1.5, 1.6.
- **L6.** No `$SV` carries 120000, 230000 or 240000 mV. Task 1.5, 1.6.
- **L7.** Every `$SV` sent while synced is the next frame after a `$GG` reply whose voltage matched the reference or the unresolved value, at most 50 ms after it. Task 1.6.
- **L8.** No `$SV` is sent while a control command, a pulse, a `$SY` clear or a `$SB` is due. Task 1.6 (link output invariant proptest).
- **L9.** After 2 lost reboots reported by the voltage check alone within 60000 ms, the check stays off until Nova restarts and `voltage_check_disabled` is shown. Task 1.5.
- **G4.** For any sequence of voltage readings, the `$SC`, `$FS`, `$FE` and `$SB` frames the charger emits are the same, in order, as with no reading, with a controller model that answers each frame at once. Task 1.6b.
- **S1.** Only `api::mqtt::dispatch` (and `measurement.rs` itself) builds or re-times a reading. Task 2.2.

## Budget

- Flash: selector, glue, state field and UI strings, a few KB on `release esp32`. Measured in task 3.3, against the gate's headroom.
- RAM: about 24 B for the selector and about 40 B in the link (unresolved value, last `$SV` time, input value, unanswered count, the `$GG` window flag, the loop breaker's last detection time), in the `Charger` on core 1. `ChargerState` grows by about 8 B (the source); it is copied into the snapshot, into each stream's last shown state and onto core-0 stacks when rendered, a few tens of bytes in all. No heap. Measured in task 3.3.
- Flash writes: none. The reading is RAM only, and no record changes.
- **Measured (task 3.3, 2026-12-21).**
  - `release esp32` app image: 1,211,952 B before (68f061ee) → 1,215,360 B at the end of the change (+3,408 B, web UI strings included); gate 1,372,864 B, headroom 157,504 B.
  - `release esp32` main stack (link map, `_stack_start − _stack_end`): 32,768 B before and after. The statics grew by 112 B in `control::CHARGER` (selector + link fields, the three `Option<u64>` times about 48 B of it) and a few bytes in `SNAPSHOT`; `MAIN_BYTES` (`src/heap.rs`) gives back 128 B of the `release esp32` main heap so the stack stays at the 32 KB floor (the floor itself unchanged). `test esp32` keeps 32,816 B with no change. Shrinking the link's `u64` times is the next lever if more room is needed.
  - Runtime high-water (`/debug/stats`, L2, `test esp32s3`, `test_scenario_readings`): main stack 24,288 → 24,336 of 92,216 → 92,088 B; control (core 1) 2,824 → 2,728 of 7,936 B (run-to-run noise); `rapi.gap_worst_ms` 1,043 → 1,031–1,042 ms (limit 2,000).

## Risks / Trade-offs

- [A wrong but plausible voltage is kept forever] → The owner accepted this (no expiry). Its effect is bounded by the 80–480 V range, it touches only the energy figures (Nova's and the controller's), and the state shows the source and age so the user can see it.
- [The cross-core read moves the control turn's worst gap] → Probe 0.1 measures it at L2 before implementation.
- [`m2-load-shedding` later needs freshness for power and currents] → This change specifies only the voltage. Those quantities get their own rules there, against the shedding refresh delay.
- [`m2-load-shedding` turns power into current with this voltage] → A voltage above the true one gives a current below the true one, i.e. a higher charging cap. With no expiry (owner) and a range of 80–480 V, a stuck or wrong value (a line-to-line 400 V on a 230 V phase) is not bounded by "±10 %" as that change's design assumes (its D4 step 6). Carried there as a condition, below.
- [The `$SV` re-send weakens lost-reboot detection] → The reference follows only accepted values, the one unresolved value also matches and is retried unchanged, answers are judged against the frame's value, and an L1 property test plus an L2 scenario (with a relay reboot that drops `$AB`, task 3.2a) check that a reboot after a voltage change is still detected. `senior-dev` reviews the link code.

## Conditions for `m2-load-shedding`
- It uses the effective voltage unchanged (owner), and the S3 output property of `m2-mqtt-client` holds with it.
- Its safety review checks the cap against a voltage anywhere in 80–480 V, not only within ±10 % of the nominal one, and decides with the owner whether a bound is needed on that path (for example, the lower of measured and nominal for the power-to-current conversion). That decision belongs to shedding: it does not change the energy rules of this change.
- It does not re-specify the structural test (D5); its new consumers fall under it.
- Any later feature that acts on energy (for example a session energy limit that pauses the charge) lets the voltage act on the run state: that change must treat the effective voltage as an input of the safety path, with the same review (safety review 0.3 L4).

## Design review 0.2 (2026-12-21)
Folded in: the reply judged against the frame's value (A4c, D3); one unresolved value, retried unchanged (D3); the priority slot (A4d); the service-level reset (A14); the snapshot shape and the stall rule for the voltage (D4, spec `local-api`); the contract update (A17); one pair of range constants (A16); line-to-neutral (D1, D6); the structural test's scope, rule and shared helpers (D5); retained replay after a live reading (spec `grid-measurement`); the L2 oracle that published 400 V, inside the range (task 3.2); the relay's missing reboot without `$AB` (A15, task 3.2a); the shedding condition.
Kept, with the reason:
- ~~No "newer than the accepted reading" check in the selector~~: implemented anyway in task 1.1 (an older receive time never replaces the accepted reading; a tie keeps it), as a cheap guard on the spec's "until a newer usable reading replaces it"; the 1.2 property test draws non-monotonic times to cover it (code review 1.4).
- No filter for A14's detection: it would also hide a real reboot, and the detection is needed (safety review 0.3 M1: the current returns to the maximum).
- No use of a voltmeter build's `$GG` voltage: not a supported board; energy stays on the nominal voltage there, as today.
- The MODIFIED blocks carry every scenario of their main requirement (`energy-meter` "Power uses every phase" 3 of 3, `local-api` "State resource" 2 of 2 with the voltage example moved to temperature since the voltage is never null, `rapi-link` "Lost reboot notices are detected" 6 of 6 and "Resync sequence" 3 of 3). After safety review 0.3, "Lost reboot notices are detected" keeps its 6 ("Voltage check is blind at the controller default" now describes an unknown build default) plus 2, and "NAK with sequence id is a final answer" is MODIFIED with its 3 scenarios, only to show the resync `$SV 229999`.

## Safety review 0.3 (2026-12-21)
Verdict: pass with conditions (H1, H2, M1–M4 before task 1.5). Folded:
- **H1. Blind spot at 240000 mV becomes common** (whole-volt URMS1, A20). No `$SV` carries a known default (120000, 230000, 240000 mV): value − 1 mV is sent, and is the reference; resync too (D3, A4b, spec "The voltage sent is never a controller default", scenario "Controller default is never the reference", L6, tasks 1.5, 1.6).
- **H2. A synced `$SV` can mask a silent reboot.** A synced `$SV` is only the next frame after a matching `$GG` reply; the POST-buffered variant (A22) is a failure-mode row; the residual ms window is stated (D3, spec "A synced SV follows a matching GG", L3, L7, task 1.6 model: "reboot just before `$SV`", "frame run after POST").
- **M1. A14 is not a false detection:** the service-level change also restores the maximum current. A14, D3 and the table reworded; task 1.6 models it and requires its detection.
- **M2. Exact echo unverified on v8** (A19). Loop breaker: 2 voltage-only detections within 60 s → check off until Nova restarts, warning `voltage_check_disabled` (D3, spec "Voltage check loop breaker", L9, tasks 1.5, 2.1); L3 task 5.1 sends 236437 mV and 239999 mV and reads `$GG` back.
- **M3. Which `$NK` is final.** Only `$NK` with the sequence id; bare, checksum-error and unusable replies are as a timeout (A21, D3, spec, task 1.5).
- **M4. Invariant gaps.** G4 differential test on the `Charger` (task 1.6b); L8 priority in the link output-invariant proptest; task 1.6 models the 3 defaults, checksum errors and bare `$NK`; L3 reworded after H2.
- **Low.** L1: the "never delays" claim corrected (≤ one round trip). L2: 3 unanswered synced `$SV` end the retries (D3, L5). L3: D5's non-scanned places listed. L4: a condition for any later energy-acting feature. MQTT disable: checked in code (A23), L2 check added to task 3.2.
Owner, same day: no code check for a line-to-line voltage (D1, failure-mode table).

## Final safety review (2026-12-21)
Verdict OK, no blocker or high finding; release image allowed on the bench for task 5.1; archive once 5.1 confirms its checks.
- M1 (the A19 echo dependency starts at the first resync `$SV`, e.g. 229999): folded into task 5.1 (resync echo, no false `lost_notice`, no `voltage_check_disabled` for 10 min, no default value ever sent).
- Low: the breaker also counts real silent reboots and A14 changes (accepted by design; the warning shows it); `heap.rs` figure corrected to 32,768 B; G4 does not measure an in-flight `$SV` delaying a control frame (bounded by D3 to one round trip per 30 s, accepted).
- Implementer self-checks (six items: check-then-use, awaits, cancellation/drop, partial failure, time/ordering, invariants) for tasks 1.5–1.6 (link), the code-review 1.7 fixes (50 ms window), 1.3/1.6b (Charger) and 3.1 (firmware glue) were reported with each hand-off on 2026-12-21: all synchronous, sans-IO, RAM-only, one monotonic `now_ms`; invariants L1–L9, G1–G4 and S1 covered by the tests named in tasks 1.1–2.2.

