# Tasks

## 0. Identify the reader on the bench

- [ ] 0.1 [L3] Prepare a read-only probe image for owner OTA on the test charger without a vehicle. Report only a validated PN532 or RC522 version reply or unknown. Record the owner's result here and adjust the reader choice if needed. No card writes, bus scan or second driver on a guess.

## 1. Before feature code

- [ ] 1.1 [L1] Have a fresh architect review the design and deltas against the probe, current main, RAM, UI budget and history. Record the verdict and resolve high findings.
- [ ] 1.2 [L1] Then have the safety reviewer check loss of permission, remote Resume, boot lock, console, rollback and power cuts. Record the verdict and resolve high findings.

## 2. Policy and storage

- [ ] 2.1 [L1] Add the RFID gate and volatile grants in `evse-core`. Exercise both tap orders, the exact 60 s boundary, held, repeated and different badges, removal, two-read unplug and stale inputs. Check arbitrary sequences never raise a cap or bypass a gate.
- [ ] 2.2 [L1] Apply badge starts and eligible remote Resume atomically with permission. Check offline start, stop, restart, cancellation during minimum off time, and stop during Boost. Cover both switch settings, refusals, cancellation, Off, user and external stops, Schedule, Solar, Boost, reached limits, dwell and minimum off time. Verify refusal leaves no grant or cleared limit.
- [ ] 2.3 [L1] Extend sleeping release and guard console wake in `rapi`. Check frame traces at boot, hand-over, controller reboot, failed update, revocation during wake and link recovery. Verify the reset latch cancels local starts and no unauthorized wake leaves the queue.
- [ ] 2.4 [L1] Add the fixed record in `config` and redact diagnostics. Round-trip 16 maximum entries, all UID lengths and leading zeros. Reject duplicates, blank, control and oversized names. Check 521 B maximum encoding.
- [ ] 2.5 [L1] Extend `nvs-map` key sets, old-map recovery and size assertion. Check 3,280 B, damaged newest items, power cuts during collection, pre-mark Off and rollback.
- [ ] 2.6 [L1] Wire boot load, serialized stores, revocation and reset order. Check absent and unreadable records, interrupted reset, failed writes and edits racing a tap. Verify charging taps cause no RFID writes.

## 3. Reader and interfaces

- [ ] 3.1 [L1] Implement the small reader interface and the confirmed driver. Check valid, empty, malformed and timed-out exchanges with a fake bus, including removal before rearming.
- [ ] 3.2 [L1] Integrate the bounded core 0 worker and control input before network startup. Check simulated stuck lines, stale health, overflow and retry, then record static RAM and stack allocation for classic ESP32.
- [ ] 3.3 [L1] Add enrollment and protected routes to `api` and its contract. Exercise two tabs, session loss, duplicate badge, timeout, invalid name, capacity, explicit recovery and every page open. Check no number leaves the unit.
- [ ] 3.4 [L1] Publish anonymous state, gate, MQTT switch and refusals. Check maximum response sizes, commands disabled, retained ON, live ON and OFF, and equal HTTP and Home Assistant decisions.
- [ ] 3.5 [L1] Add the English and French Access and Charge controls. Check the activation warning, cancellation, removal and the reached-limit wording in both languages. Report compressed growth with `tools/ui-size.sh origin/main` against the post-history budget.
- [ ] 3.6 [L1] Add local feedback. Check tap wake from rest, unknown badge, deferred start, stop, fault priority, second line and violet pause in both languages within 16 ASCII characters.
- [ ] 3.7 [L1] Update `docs/en` and `docs/fr`. Walk both guides through enrollment, badge-only start, stop and restart, reached limits, recovery, remote access including LAN exposure, copyable numbers, missed swaps, restart, downgrade, boot lock and the 6 A heartbeat limitation.

## 4. Integration

- [ ] 4.1 [L2] Feed a simulated reader only in the emulator. Exercise start, stop and restart by badge alone without HTTP or MQTT commands, a local stop after remote start, concurrent pages, both remote policies via HTTP and MQTT, unplug, faults, restarts and OTA. Inspect state, events, logs, console and MQTT for leaked identities.
- [ ] 4.2 [L2] Stall the simulated reader during HTTP load and RAPI traffic. Check existing timing bounds in both core layouts, no delayed grants, no simulation in release and successful `release esp32` and `test esp32s3` size reports.

## 5. Owner hardware reports

- [ ] 5.1 [L3] On the bench without a car, add, hold, remove and present several badges offline, check the 60 s window, reader loss and recovery, display and LEDs. Record network responsiveness, stack margins and at least 73,728 B free heap with MQTT connected.
- [ ] 5.2 [L3] Reserve vehicle checks for `v1-real-charger-validation`. List the owner report there at validation time for plug-in order, unplug and replug, offline start, stop and restart by badge alone, remote opt-in, scheduled wait, reader failure under charge, power return and Nova-only restart. Compare observed current with the documented limits of enforcement.
