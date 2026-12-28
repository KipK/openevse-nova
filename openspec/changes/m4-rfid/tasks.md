# Tasks

## 0. Identify the reader on the bench

- [x] 0.1 [L3] Prepare a read-only probe image for owner OTA on the test charger without a vehicle. Report only a validated PN532 or RC522 version reply or unknown. Record the owner's result here and adjust the reader choice if needed. No card writes, bus scan or second driver on a guess.
  **Result (2026-12-28, test charger .147, installed with the owner's agreement):** PN532, IC 0x32, firmware 1.6, support 0x07. It answered `GetFirmwareVersion` at address 0x24 on SDA21/SCL22 at the first attempt, twice, in about 11 ms, with no earlier `SAMConfiguration`. Both lines are pulled up by hardware, also on the 4 MB board without a reader, which answered unknown. The probe was a throwaway build of `main` (not merged); both units are back on `745a00e8`.

## 1. Before feature code

- [x] 1.0 [L1] Start once `m4-session-history` is archived. Compare each MODIFIED block with the main specs of that day.
  **Done (2026-12-28, `main` 745a00e8):** every MODIFIED block starts from the current text of its requirement and only adds what RFID needs; every ADDED name is new.
- [x] 1.1 [L1] Have a fresh architect review the design and deltas against the probe, current main, RAM, UI budget and history. Record the verdict and resolve high findings.
  **Verdict (2026-12-28): accept after corrections.** 4 high, 10 medium, 6 low, all folded into the design and deltas; no owner decision of 2026-12-28 changes. High: a tap under load shedding was refused (now granted), one missed read of a held badge counted as a stop, the HAL has no transfer timeout by default, and a grant could bind to a car or a badge that had left.
- [x] 1.2 [L1] Then have the safety reviewer check loss of permission, remote Resume, boot lock, console, rollback and power cuts. Record the verdict and resolve high findings.
  **Verdict (2026-12-28): fix, all folded in.** 1 high, 7 medium, 7 low; no owner decision of 2026-12-28 changes. High: a stop tap during a link cut was thrown away and the car went on charging; a stop is now never refused. Accepted residual: the console restart of a controller without boot lock can close the relay for about a second.

## 2. Policy and storage

- [ ] 2.1 [L1] Add the RFID gate and volatile grants in `evse-core`. Exercise both tap orders, the exact 60 s boundary, held, repeated and different badges, removal, two-read unplug, a link cut with and without a departure, a controller reboot, and a reader lost during a charge and during a wait. Cover every row of the tap table in design D2, a tap older than 1000 ms, a tap between the two absence reads, and a slot revoked and reused. Check arbitrary sequences never raise a cap or bypass a gate.
- [ ] 2.2 [L1] Apply badge starts and eligible remote Resume atomically with permission. Check offline start, stop, restart, cancellation during minimum off time, and stop during Boost. Cover a badge start under load shedding (granted) against a remote Resume (refused), both switch settings, refusals, cancellation, Off, user and external stops, Schedule, Solar, Boost, reached limits, dwell and minimum off time. Verify refusal leaves no grant or cleared limit.
- [ ] 2.3 [L1] Extend sleeping release in `evse-core` (`pause_unlocks`) and guard console wake in `rapi`. Check frame traces at boot, hand-over, controller reboot, failed update, revocation during wake and link recovery. Verify the reset latch cancels local starts and no unauthorized wake leaves the queue.
- [ ] 2.3b [L1] The tests the safety review asks for, each with its oracle: a stop tap during a link cut, stale state, the reset latch or 1001 ms late (`$FS` first after resync, no `$FE`); a tap while the relay is still closed after a pause or a limit (a stop, limit kept); a badge start under shedding, at the tap and during the 30 s, that ends an external stop (exactly one `$FE` after the dwell); a badge start against each other gate of `Gate::ALL` (nothing changes); a remote Resume refused by the second check (limit kept, no grant) and before `$FS` is read (`TooSoon`); Boost, button, mode change and slot with remote start on (no `$FE`); policy off then on between two turns (grant dropped); a tap stamped after the control clock, 1000 and 1001 ms, 59,999 and 60,000 ms; revocation before `$SC`, before `$FE`, in flight and answered; a reboot with and without its `$AB`; the reset latch with a pending badge start, released later; console `$FE` at submission and at the pick; a property test of random taps, commands, presence, cuts, reboots and edits against an independent model (no `$FE`, nor `$SB` outside a pause, without a live grant; no grant across two confirmed connections; caps unchanged).
- [ ] 2.4 [L1] Add the fixed record in `config` and redact diagnostics. Round-trip 16 maximum entries, all UID lengths and leading zeros. Reject duplicates, blank, control and oversized names. Check 520 B maximum encoding, slots that stay in place on a removal, and a damaged record that does not block the image mark.
- [ ] 2.5 [L1] Extend `nvs-map` key sets, old-map recovery and size assertion. Check 3,280 B, damaged newest items, power cuts during collection, pre-mark Off and rollback. Damage or cut at every byte of a store and a collection reads old, new or unreadable, never absent.
- [ ] 2.6 [L1] Wire boot load, serialized stores, revocation and reset order. Check absent and unreadable records, interrupted reset, failed writes and edits racing a tap. Verify charging taps cause no RFID writes.

## 3. Reader and interfaces

- [ ] 3.1 [L1] Implement the small reader interface and the confirmed driver. Check valid, empty, malformed and timed-out exchanges with a fake bus, including removal before rearming, a held badge that misses reads, and two cards at once.
- [ ] 3.2 [L1] Integrate the reader as an Embassy task on the core 0 executor, with its input to control, the driver in hardware `esp32` images only and a simulated reader in emulator images. Check simulated stuck lines, a failure reported at 10 s and retry, then record static RAM (at most 1,200 B more) and free heap for classic ESP32.
- [ ] 3.3 [L1] Add enrollment and protected routes to `api` and its contract. Exercise two pages, cancellation, duplicate badge, failed store, timeout, invalid name, capacity, explicit recovery and every page open. Check no number leaves the unit.
- [ ] 3.4 [L1] Publish anonymous state, gate, MQTT switch and refusals. Check maximum response sizes, commands disabled, retained ON, live ON and OFF, and equal HTTP and Home Assistant decisions.
- [ ] 3.4b [L1] Remove the Home Assistant placeholder from Settings, with its “coming later” section, page and texts (owner, 2026-12-28). The option on the MQTT page stays. Do it before 3.5: it frees UI bytes.
- [ ] 3.5 [L1] Add the English and French Access and Charge controls. Check the activation warning, cancellation, removal and the reached-limit wording in both languages. Report compressed growth with `tools/ui-size.sh origin/main` against the post-history budget.
- [ ] 3.6 [L1] Add local feedback. Check tap wake from rest, unknown badge, deferred start, stop, fault priority, second line and violet pause in both languages within 16 ASCII characters.
- [ ] 3.7 [L1] Update `docs/en` and `docs/fr`. Walk both guides through adding a badge, badge-only start, stop and restart, reached limits, a reader failure, remote start including LAN exposure, copyable numbers, a new tap after a power cut, an update or a restart, phones that cannot serve as a badge, protection turned on during a charge (it stops), and downgrade. No technical limits of the controller there.

## 4. Integration

- [ ] 4.1 [L2] With the simulated reader, exercise start, stop and restart by badge alone without HTTP or MQTT commands, a local stop after remote start, concurrent pages, both remote policies via HTTP and MQTT, unplug, faults, restarts and OTA, a stop tap during a link cut and a flood of taps (at most 20 `$FE` in 600 s). Inspect state, events, logs, console and MQTT for leaked identities.
- [ ] 4.2 [L2] Stall the simulated reader during HTTP load, RAPI traffic and an authorized charge. Check that the charge goes on. Check existing timing bounds in both core layouts, no delayed grants, no simulation in release and successful `release esp32` and `test esp32s3` size reports.

## 5. Owner hardware reports

- [ ] 5.1 [L3] On the bench without a car, add, hold, remove and present several badges offline, check the 60 s window, reader loss and recovery, display and LEDs. Record network responsiveness and at least 73,728 B free heap with MQTT connected.
- [ ] 5.2 [L3] Reserve vehicle checks for `v1-real-charger-validation`. List the owner report there at validation time for plug-in order, unplug and replug, offline start, stop and restart by badge alone, remote opt-in, scheduled wait, reader failure under charge (the charge goes on) and power return (a new tap is needed).
