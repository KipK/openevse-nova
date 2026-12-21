# Tasks

Levels: [L1] host, [L2] esp-emu esp32s3, [L3] hardware (owner only; agents never tick them). Every task runs `cargo fmt`, `clippy -D warnings` and the host tests before it is ticked; firmware tasks also check `firmware/esp32` fmt separately. Tests are named after their scenario. Shedding settings live in the installer record v3 (D8, owner Q1).

## 0. Preconditions, probes and review gates

- [ ] 0.1 Precondition: `m2-grid-voltage` is archived. Agent: `architect`. Read its archived design and code, and check A17: the tracker's type and where it lives, how core 1 feeds it the MQTT snapshot each turn, the rev reset, the effective voltage accessor and its source. Verify: A17 is rewritten with file:line evidence, and D1, D2 and D12 name the real types; any mismatch changes the design before 0.6
- [x] 0.2 Owner answers Q1–Q10 of design.md, all given 2026-12-21 and folded (D2, D4.7, D6, D8, D9, D11, `web-ui` budget delta).
- [ ] 0.3 Probe statics and stacks (D10, D12, A20). Agent: `esp-firmware-dev`, on a throwaway branch never merged. Add a sixth `Quantity`, a sixth `String<52>` to `MqttSettings` and its input DTO, 450 B of dummy state to `Charger`, and a 120 B cross-core cell rendered by a non-inlined function. Record for `release esp32`, `test esp32` and `test esp32s3`:
  - the statics delta (`nm -S`) and the classic main-stack margin (`_stack_start_cpu0` − `_stack_end_cpu0` − 32,768 B);
  - the frames of `parse_mqtt`, the state render and `control::build` (disassembly entry frames);
  - the L2 main-stack high-water of `test_scenario_main_stack_after_connect_and_settings_put`.
  Decision rule: if the L2 high-water exceeds 24,448 B (128 B under the bound) or a classic margin falls below 32 B, `parse_mqtt` parses topics in place and the state render takes the per-input view from its cell only (D10), before group 4. Verify: figures and the outcome recorded in D12 and A20 [L1 size, L2 stack]
- [x] 0.4 Not needed (owner, Q6, 2026-12-21): the UI budget becomes 102,400 B; task 6.5 measures the real size.
- [ ] 0.5 Probe the record size (D9, owner Q2). Agent: `senior-dev` (with `esp-firmware-dev` for the target figures), throwaway branch. Set `MAX_RECORD_LEN` to 560 B (six 52 B topics, `mqtt` v3 at 550 B, 10 B reserve) on top of 0.3's branch, and record:
  - every buffer sized by it on both cores and its new size (A12a): `RecordBytes` values held at boot and in write ops, the encoder's stack buffer, `RecordMap`'s `buf` and `frame`;
  - the L2 main-stack high-water and the classic main-stack margins of `release esp32` and `test esp32`, with 0.3's additions;
  - the `nvs-map` exhaustive damage tests, the random power-cut property and the collection tests with a 550 B record and a 560 B item;
  - `tools/nova-nvs/tests/wear.rs` figures with the largest records.
  Decision rule (D9): raise if the L2 high-water stays ≥ 128 B under 24,576 B, every classic margin ≥ 32 B, every `nvs-map` test passes and wear stays under 0.011 erases per write; otherwise keep 512 B and the 264 B combined topic bound. Verify: the figures and the outcome recorded in D9 and D12; if the raise wins, the `config` delta's combined rule and scenario "Topics too long together" are replaced by the per-topic rule, and task 2.4 is adjusted [L1, L2 stack]
- [ ] 0.6 Design review by a fresh `architect`, after 0.1, 0.3 and 0.5: coherence with `m2-grid-voltage`, the plan and M3; the cap formula, skew rule and filter; RAM, stack, flash and UI feasibility against the measured figures; missing cases. Verify: findings folded into the design, specs and tasks
- [ ] 0.7 Safety review gate by `safety-reviewer`: the binding conditions of m2-mqtt-client (R3, F9, 2.7–2.9, S3, S4, S5, N1), the failure-mode table, INV1–INV14 (with INV2b and INV5b), the fallback mapping to caps and gates (D5), the thrash bounds (D7), the storage choice (D8). Verify: findings folded, gate passed before any group 1 code

## 1. `evse-core`: grid inputs for shedding

- [ ] 1.1 `Quantity::GridPowerLimit` (W, thousandths), `COUNT` 6, `ALL` and the module doc's units; every per-quantity array follows. Verify: the 16 B const assertion of `RawReading` still builds on host and esp32; existing `measurement` and `dispatch` tests pass [L1]
- [ ] 1.2 Extend the `m2-grid-voltage` tracker (D2) for power, L1–L3 and the dynamic limit: statuses `unused`, `missing`, `waiting`, `live`, `stale`, `error`; plausibility ranges of the defaults table; error at once; retained power and currents ignored; per-quantity independence; snapshot read before the clock, a future time counts as stale. Verify: tests "Reading within the refresh delay", "Reading past the refresh delay", "Live current does not refresh power", "Implausible power", "Source unavailable", "Boot with only retained readings", "Replay after a reconnect", "Live reading after a retained one"; a proptest that no retained reading changes a status or counts toward N1 (INV2b) [L1]
- [ ] 1.3 N1 arming (5000 ms span) and the rev reset (D2). Verify: tests "Boot with readings arriving", "Replay burst after a source restart", "Error then recovery", "Topic changed during a charge"; a proptest that no input is `live` without two valid live readings ≥ 5000 ms apart since the last rev change or non-live period (INV3, INV7) [L1]
- [ ] 1.4 Dynamic limit rules (D2). Verify: tests "Retained limit at connection", "Old limit kept", "Unavailable limit", plus 0 W and 500,001 W [L1]
- [ ] 1.5 Code review of group 1 by a read-only `senior-dev` (safety path: freshness and N1). Verify: findings fixed or answered, then the group is committed

## 2. `config`: installer record v3 and `mqtt` record v3

- [ ] 2.1 `SheddingV1` and `InstallerV3 { v2, shedding }` (D8); `current_version(Installer)` = 3; v1 and v2 decode with shedding disabled and no warning; unreadable gives the existing 0 mA plus `settings_unreadable`. Verify: golden largest v3 record, decode, CRC-damage and arbitrary-bytes tests; "Installer record from before shedding", "Damaged installer record" [L1]
- [ ] 2.2 `validate_shedding` (defaults table). Verify: one test per rule, "Enabled without a limit", "Refresh delay too short" [L1]
- [ ] 2.3 The shedding job in `ConfigManager`: stage, store, then publish settings and revision for core 1; serialised with the installer limits job (503 `busy`); each job keeps the other's stored fields; 409 before the mark; failed store applies nothing. Verify: "Store fails", "Limits changed after shedding was set", "Before the image mark", and a limits write failure that keeps the stored shedding fields [L1]
- [ ] 2.4 `MqttV3 { v2, grid_power_limit_topic }`, `current_version(Mqtt)` = 3, the 264 B total rule. Verify: golden largest record of 502 B (≤ 512 B); "Record stored before the dynamic power limit topic", "Topic stored", "Topics too long together"; the existing m2-mqtt-client record tests pass [L1]
- [ ] 2.5 `nova-nvs provision`: `--shedding-*` flags and `--mqtt-topic grid_power_limit=<topic>`; `inspect` names the new versions. Verify: `tools/nova-nvs` tests, and a provisioned image that decodes [L1]
- [ ] 2.6 Wear figures: rerun `tools/nova-nvs/tests/wear.rs` with the largest installer v3 and `mqtt` v3 records. Verify: worst-case write/erase calls and erases per write recorded in D8; the test bound holds [L1]
- [ ] 2.7 Code review of group 2 by a read-only `rust-dev`. Verify: findings fixed or answered, then committed

## 3. `evse-core`: shedding and the resolver

- [ ] 3.1 `constraints`: `CapSource::LoadShedding` (last in tie order, `CAP_COUNT` 6), `Gate::LoadShedding` (bit 7), `Inputs` fields, the cap states of D5. Verify: "Load shedding below the user limit", "Load shedding stop", "Fallback min after a low cap", "Tie with the user limit"; the existing resolver proptests extended with the new cap and gate (never panics, never raised by a stale input) [L1]
- [ ] 3.2 EV current window (D4.1): per-second minima over 10,000 ms from `$GG` readings; absent, stale, negative or implausible counts as 0. Verify: "EV ramping up after the meter reading", "No EV current reading", and a proptest of INV14 against a brute-force oracle over random `$GG` histories [L1]
- [ ] 3.3 Limits, needed inputs, house estimates and caps (D3, D4); fallback and reasons (D5). Verify: "Both limits active", "Three-phase with one current topic missing", "Dynamic limit lowers", "Dynamic limit above the configured one", "Single-phase headroom", "Three-phase current limit", "Single-phase charger on the phase it uses", "Shedding on with MQTT disabled"; INV1 and INV8 as tests; arithmetic proptest with extreme values (no overflow, no panic) [L1]
- [ ] 3.4 Fallback timing on the charger (S5, S4). Verify: "Meter feed stops, fallback stop", "Meter feed stops, fallback min", "Boot", and a rev change after live readings giving the fallback in the same turn [L1]
- [ ] 3.5 Rise filter (D6): 9-bucket ring, cleared during a shedding stop and restarted at its end, W change refill, enable and disable. Verify: "Load drops", "Filter off", "Meter back after a stop", "Load drops after a below-minimum pause", "Rise after the restart"; a proptest of INV5 against an exact sliding-minimum oracle restarted at each stop end (never above it, rises within 1.125 × W); INV5b as a test (the gates closed by shedding reopen in the first turn with a fresh cap ≥ 6000 mA, whatever W) [L1]
- [ ] 3.6 `Charger` wiring: shedding settings as a level read each turn, the per-turn computation, `ChargerState` fields; decreases in the same turn. Verify: "Oven switched on" (INV4: the target falls in the turn that reads the reading), "Power limit lowered during a charge", "Shedding enabled" [L1]
- [ ] 3.7 S3 on the output and no raise (INV2, INV6). Verify: "Mixed live and retained inputs" as a proptest over every quantity with live, retained and absent readings, comparing against the same inputs with retained readings removed; a proptest that enabling shedding or any grid reading never raises `permitted_ma` [L1]
- [ ] 3.8 Plant simulations (host, virtual clock): a house load, a vehicle following the pilot with a ramp, a meter reporting on > 100 VA change within 2 s else every 30 s. Verify: "Single-phase vehicle on a three-phase charger" (INV10), "Vehicle paused at constant house load" (INV11), "House load oscillating around the limit" and "Slow oscillation" (INV12), "Low load with periodic reports" (INV13) [L1]
- [ ] 3.9 Retained lowering term (D4.7, owner Q5): per active limit, the cap with retained values where present, the EV term rule, min with the normal result including the fallback. Verify: "Retained high load at boot", "Retained low load at boot", "Retained low load does not lift a stop", "Retained power mixed with live currents", "Retained current after a reconnect while charging"; INV2b as a test (a retained high load lowers the cap in the turn that reads it; no retained value ends a fallback or a pause) [L1]
- [ ] 3.10 Code review of group 3 by a read-only `senior-dev` (resolver and shedding state machine). Verify: findings fixed or answered, then committed

## 4. `api` and firmware glue

- [ ] 4.1 `dispatch`: the sixth topic and the retained rule for the dynamic limit (D9). Verify: "Dynamic power limit", "Retained dynamic power limit with the option off"; the existing dispatch tests pass [L1]
- [ ] 4.2 Installer shedding resource and `api/openapi.yaml`. Verify: "Store and read back", "Missing field", "Invalid value", "Before the image mark", "No installer session"; contract tests validate against the OpenAPI document [L1]
- [ ] 4.3 State: `limits.caps.load_shedding`, `shedding` object, `installer.shedding_rev`, stream exclusions, per-input view as decided by 0.3. Verify: "Cable below the user limit", "Load shedding binds", "Caps agree with the permitted current", "Shedding stored by another client", "Installer data stays off the stream", "Active with a live meter", "Fallback after the feed stopped", "Shedding disabled", "Contract carries the new names" [L1]
- [ ] 4.4 Installer MQTT resource: the sixth topic and its reading. Verify: "Dynamic power limit reading", "Topic omitted in a PUT" and the existing MQTT resource tests [L1]
- [ ] 4.5 Firmware (`esp-firmware-dev`): `SHEDDING_SETTINGS` cell written by the config task after a store and read by core 1 each turn; the sixth subscription; the route. Verify: `release esp32` and `test esp32s3` build under `NOVA_SIZE_GATE` = base + 30,000 B; statics, classic margins and frames recorded in D12 [L1 size]
- [ ] 4.6 Code review of group 4 by a read-only `rust-dev` (API) and `esp-firmware-dev` glue checked by the coordinator. Verify: findings fixed or answered, then committed

## 5. L2 scenarios (esp32s3 `test` image, broker of `mqtt_support.py`)

- [ ] 5.1 Test helpers: a value feeder that publishes a chosen value on a chosen topic, live or retained, on demand; a house plant that publishes grid power = house + voltage × phases × the unit's measured current every 2 s. Verify: a self-test publishes 3 values and reads them back in the installer MQTT status [L2]
- [ ] 5.2 Shedding step: charging at 32 A, the house load jumps. Verify: `$SC` with the lower current is sent within 1000 ms of the reading plus one RAPI exchange ("Oven switched on") [L2]
- [ ] 5.3 Stale meter: the feeder stops. Verify: fallback `stop` pauses within the refresh delay + 1000 ms with `load_shedding` closed; fallback `min` gives 6 A [L2]
- [ ] 5.4 Recovery: after a stop, a burst of 3 messages within 200 ms does not resume; two readings 5 s apart and the dwell do, at the fresh cap and without waiting for a 300 s rise filter; a later rise waits for the filter. Verify: timings asserted from the state and the RAPI log [L2]
- [ ] 5.5 Restarts: Nova restart (fallback from boot, S5); controller reboot (no shedding change beyond the comms-loss cap); broker restart within the refresh delay (no fallback). Verify: each asserted from the state [L2]
- [ ] 5.6 MQTT settings change during a shedding charge: every input `waiting`, fallback until two fresh readings (S4). Verify: "Topic changed during a charge" end to end [L2]
- [ ] 5.7 Retained: with "use retained values" on, a retained low grid power never lifts the boot fallback, a retained high grid power lowers the cap at boot, and a broker restart during a charge replays retained values without pausing it; a retained dynamic limit lowers the cap with the option off. Verify: asserted from the state [L2]
- [ ] 5.8 Flood and wear with six topics: the m2-mqtt-client I6 flood bounds still hold; 10 minutes of readings every second and a cap changing every minute leave the `nvs` erase count unchanged (INV9, "One hour of shedding" shortened); main-stack high-water read. Verify: the bounds asserted; figures recorded in D12 [L2]
- [ ] 5.9 Shedding enabled with MQTT disabled, then with a missing L3 topic on a three-phase unit. Verify: reasons `no_source` and `input_missing`, fallback applied [L2]
- [ ] 5.10 Code review of the L2 tests by a read-only `rust-dev` (oracles really assert their scenario). Verify: findings fixed, then committed

## 6. Web UI (`web-ui-dev`)

- [ ] 6.1 Load shedding section: the form with one-line help and examples (EN, FR), PIN gate, 422 field marking, missing-topic notice with a link to MQTT. Verify: UI tests "Open Load shedding", "Power limit without a power topic", "Refused by validation" [L1]
- [ ] 6.2 Shedding status panel: state, cap, inputs with value and age, fallback reason in plain words. Verify: "Meter data too old", "Waiting for readings" [L1]
- [ ] 6.3 MQTT section: dynamic limit topic (optional), single-phase L1 label, warning on save with shedding on. Verify: "Single-phase unit", "Save with shedding on" [L1]
- [ ] 6.4 Charge screen: banner and details. Verify: "Limited by shedding", "Paused by the fallback" [L1]
- [ ] 6.5 Budget raised to 102,400 B (owner Q6) in `firmware/esp32/build.rs`, the UI check and `firmware/esp32/README.md`; build with `npm run check && npm test && npm run build`; `firmware/esp32/ui/` committed. Verify: "UI over the size budget" fails a build at 102,401 B; the size line is under 102,400 B [L1]
- [ ] 6.6 Code review by a read-only `web-ui-dev` not involved in 6.1–6.4. Verify: findings fixed, then committed

## 7. User documentation

- [ ] 7.1 `docs/load-shedding.md` (English only, owner Q7) for a non-technical reader: what shedding does, each setting with a worked example (a 6 kVA single-phase subscription with a meter reporting every 30 s; a three-phase 3 × 25 A site), what happens when the meter stops, how to choose the refresh delay and the margin. Short sentences, no protocol term. Verify: every setting of the API resource is explained once, and the examples' numbers match D4
- [ ] 7.2 `docs/mqtt-meter-recipe.md`: the dynamic power limit topic (optional, may be retained), the single-phase L1 meaning. Verify: the recipe's topic names match the MQTT section labels
- [ ] 7.3 Readability review of 7.1, 7.2 and the UI texts of group 6 by a fresh agent with no project context, briefed as a non-technical reader (sonnet). Verify: every text it could not understand is rewritten and re-read; the list of changes is in the task report
- [ ] 7.4 Owner reads the user doc and the UI texts. Verify: owner approval recorded here [L3, owner]

## 8. Integration checks

- [ ] 8.1 Budgets at HEAD: `release esp32` delta under the change cap and the gate; classic statics, heap and main-stack margins; UI size. Verify: figures recorded in D12 with their level [L1, L2]
- [ ] 8.2 `safety-reviewer` on the whole diff (current path, resolver, storage). Verify: gate passed, findings folded

## 9. L3, owner only (test charger .147 with the owner's ZLinky; no vehicle)

- [ ] 9.1 Configure topics (power, L1, dynamic limit) and shedding with a power limit above the house load. Verify: the Load shedding page shows grid power and L1 `live` with plausible values and ages under 30 s, and a cap [L3]
- [ ] 9.2 Lower the power limit below the house load. Verify: the computed cap is under 6 A, the charger shows paused by load shedding ("below minimum"), and raising the limit back lets it resume after the dwell, without waiting for the rise filter [L3]
- [ ] 9.3 Low load for 30 minutes with the default refresh delay and the 30 s periodic report. Verify: no fallback (INV13) [L3]
- [ ] 9.4 Stop the HA republish automation, then restart it; restart Home Assistant once. Verify: fallback after the refresh delay; the restart replay alone does not lift it; two readings do; note the observed latency between the ZLinky change and Nova's receive time (A23) [L3]
- [ ] 9.5 Restart Nova with "use retained values" on (the owner's topics are retained); publish a retained dynamic limit below the house load. Verify: fallback from boot until two live readings, the inputs marked `retained` until then; the retained limit lowers the cap after a reconnect [L3]

## Workflow follow-up

- Vehicle-dependent checks for `v1-real-charger-validation` (the coordinator adds them there; this change does not edit it):
  - EV ramp versus meter skew: with a real vehicle starting at full current, the cap never overshoots the limit for longer than one meter report (D4.1);
  - a single-phase vehicle on a three-phase charger converges under the limit (INV10);
  - the vehicle tolerates cap changes at the rise filter's pace (no charge abort);
  - an appliance step (oven, kettle) during a charge on the owner's real charger with the ZLinky;
  - a three-phase site with per-phase current limits.
- Archive after every task above is done or explicitly dropped by the owner, and the spec deltas are synced.
