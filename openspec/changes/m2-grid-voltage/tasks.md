# Tasks

## 0. Probes and review gates

- [ ] 0.1 Probe A12: the cost of `MQTT_READINGS.snapshot()` once per control turn on core 1. Add the read, without using it, to a `test esp32s3` image, run `tests/l2/test_mqtt.py::test_scenario_readings` and the RAPI timing scenario, and compare `/debug/stats` worst RAPI gap and stuck turns with the same image without the read. Verify: the figures recorded in design A12; no change beyond run-to-run noise, otherwise D2 is revisited before 0.2 [L2]
- [ ] 0.2 Design review by a fresh `architect`: proposal, design, the 4 spec deltas and these tasks, against `energy-meter`, `local-api`, `web-ui`, `mqtt` and the `m2-mqtt-client` conditions. Verify: findings folded into the artifacts, or answered in the design with the reason
- [ ] 0.3 Safety review by `safety-reviewer` of the design. The scope is the groundwork reused by shedding: retained readings refused (S3), memory dropped at a rev change (S4), D5 structural test, and the `$SV` re-send with its effect on lost-reboot detection (D3). Verify: findings folded in; gate passed

## 1. `evse-core`: the voltage selector

- [ ] 1.1 `grid::VoltageSelector` and `EffectiveVoltage` (D1): `observe(rev, Option<RawReading>)` and `effective(nominal_mv)`. Verify: one test per `grid-measurement` scenario "No reading yet", "Live reading", "No expiry", "Payload error after a usable reading", "Out-of-range value", "Retained replay ignored", "MQTT settings changed", "MQTT disabled"; plus bounds 79999, 80000, 480000 and 480001 mV [L1]
- [ ] 1.2 Property test over random sequences of (rev, live / retained / error / absent, value): the effective voltage is always either the nominal one, or the value of the newest live in-range reading seen under the current rev. Verify: proptest with 10,000 cases [L1]
- [ ] 1.3 The `Charger` owns the selector: `observe_grid_voltage(rev, reading)`, the effective voltage used for `Turn::voltage_mv` and `power_w`, and handed to the link each turn (`Link::set_voltage`, task 1.5). `MAX_VOLTAGE_MV` raised to 480000 mV with `MAX_POWER_UW` following it (D1). The snapshot carries the effective voltage and its source in place of the `$GG` voltage. Verify: the `energy-meter` scenarios "Measured voltage" and "Voltage changes during a charge" (±1 Wh) and the existing energy tests unchanged; a meter test at 480000 mV × 80000 mA × 3 phases over 3000 ms accepted as plausible [L1]
- [ ] 1.4 Code review by a read-only `rust-dev` of 1.1–1.3. Verify: findings fixed or answered; `cargo fmt --all --check`, clippy `-D warnings` and `cargo test --workspace` pass [L1]
- [ ] 1.5 `rapi` link: `Link::set_voltage(mv)`, the resync `$SV` with it, the re-send rule (≥ 1000 mV from the last sent, ≥ 30000 ms after the previous `$SV`, low priority, none after a rejected resync `$SV`), and the check reference `Accepted { reference, pending }` (D3). Verify: one test per scenario of the `rapi-link` delta ("Measured voltage arrives", "Small change", "Rapid changes", "Back to the nominal voltage", "Voltmeter build", "Reading after the new value is accepted", "Reboot after a voltage change", "Timed-out SV", "Rejected SV after the resync") and the existing lost-reboot and resync tests unchanged [L1]
- [ ] 1.6 Property test on the link: over random sequences of effective-voltage changes, `$SV` answers (`$OK`, `$NK`, timeout), `$GG` readings and controller reboots without `$AB` that restore 240000 mV: no reboot is detected while the controller kept its last applied value, and every reboot is detected at the first `$GG` whose voltage differs from every matching value. Verify: proptest with 10,000 cases [L1]
- [ ] 1.7 Code review by a read-only `senior-dev` of 1.5–1.6 (safety-path state machine). Verify: findings fixed or answered, with the six-item self-check of the implementer attached [L1]

## 2. `api`: state and the structural test

- [ ] 2.1 State: `measurements.voltage_mv` from the effective voltage, with `measurements.voltage_source`; measured voltage with its receive age and never stale for its age; nominal with `age_ms` 0. Nova-stalled marking and stream age stripping unchanged (D4). Verify: handler tests for the `local-api` scenarios "Measured voltage", "Nominal voltage" and "Never-observed measurement" (temperature), and the existing state and stream tests [L1]
- [ ] 2.2 Structural test `crates/api/tests/grid_readings_built_by_dispatch.rs` (D5), with its self-test. Verify: it passes on the tree, and fails on a scratch copy that calls `RawReading::live` in `crates/evse-core/src/grid.rs` (report the failing output, then discard the copy) [L1]

## 3. Firmware glue

- [ ] 3.1 `control.rs`: one `MQTT_READINGS.snapshot()` per turn, before the input calls, passing the rev and the `GridVoltage` reading to the charger (D2). Verify: `firmware/esp32/build.sh release esp32` and `test esp32s3` build, and `NOVA_LINT=1` clippy passes for both; firmware fmt checked separately (`firmware/esp32`) [L1]
- [ ] 3.2 L2 scenario in `tests/l2/test_mqtt.py`: publish a live voltage of 236.4 and check the state's `voltage_mv` 236400 `measured`; publish `unavailable`, then 400, and check it unchanged; store new MQTT settings and check `nominal`; publish a retained 241 with the option on and check `nominal`. Verify: the scenario passes on `L2_CHIP=esp32s3` [L2]
- [ ] 3.2b L2 scenario: with a measured 236.4 V in force, check on the debug console that `$SV 236400` was sent and that the simulator's `$GG` reports 236400 mV; then reboot the simulator with its `$AB` dropped by the relay and check that Nova detects the lost reboot and resends `$SV 236400` in the resync. Verify: the scenario passes on `L2_CHIP=esp32s3` [L2]
- [ ] 3.3 Size and stack: record the `release esp32` app image size and headroom, and the main-stack and core-1 margins read from the link map (`firmware/esp32/README.md:164`), against the values before the change. Verify: figures in design "Budget"; the gate holds [L1]

## 4. Web UI and documentation

- [ ] 4.1 Charge details: voltage with "measured, N s ago" or "configured value"; installer system page: the hint under the nominal voltage field and the measured value when in use (D6). French and English. Verify: `npm run check`, `npm test` with tests for the 3 `web-ui` scenarios, `npm run build`, and `git diff --exit-code firmware/esp32/ui` clean after committing the rebuilt UI [L1]
- [ ] 4.2 User documentation: a "Voltage" section in `docs/mqtt-meter-recipe.md` for non-technical readers. It says what the voltage topic is for, that the last value stays in use, when the configured value applies, and that the value goes to the energy count only. Verify: at most about 120 words, no protocol jargon; read and accepted by the owner [L1]

## 5. Hardware

- [ ] 5.1 On the test charger (.147, owner's ZLinky publishing the voltage): the state shows the measured voltage with source `measured`, and its age resets about once a minute; the console shows `$SV` sent with it at most every 30 s and `$GG` reporting the same value; after an MQTT settings save it shows `nominal` until the next publication. No vehicle needed. Verify: owner report with the image commit and the figures [L3]

## Workflow follow-up

- Vehicle check for `v1-real-charger-validation`: during a 30 min charge with a measured voltage, Nova's session energy against an independent meter (extends task 2.8 there). Add it when this change is archived.
- `m2-load-shedding` starts from the `grid-measurement` capability created here.
