# Design: m5-manual-start

Crates touched: `evse-core`, `config`, `api`, `firmware/esp32`, `web-ui`. The rule itself is in `evse-core`; the firmware only carries two booleans between the cores and gives the hint of D11.

## 1. Facts

Read in the source at 7fb017c6 unless another evidence is given. `mod.rs` is `crates/evse-core/src/charger/mod.rs`.

| # | Fact | Evidence |
|---|---|---|
| F1 | A gate is one enum variant, one `Inputs` field, one line in the resolver. 10 gates, a `u16` set | `evse-core/src/constraints.rs:176-232`, `:96`, `:397` |
| F2 | The badge permission lives in RAM only. It ends at a Nova restart and at a controller reboot | `charger/rfid.rs` (module doc), `mod.rs:316`, `:1305`; spec `rfid-access` "Permission ends with the connection" |
| F3 | A badge start is a resume judged with its permission; it waits for the minimum off time and for the current instead of being refused | `mod.rs` `start_by_badge`, `badge_check`, `permitted_resume_check` (l.1790-1832) |
| F4 | A remote Resume may bring a permission, only for a vehicle seen with a fresh reading and the link up | `mod.rs` `remote_start_grants` l.1835, `vehicle_seen` l.1853 |
| F5 | A short press on a sleeping controller goes through `button_resume`; with a closed gate it is refused. In Off it is ignored, a long press is only reported | `mod.rs:1954`, `:2007` |
| F6 | An unplug needs two readings in a row without a vehicle, link up. A link cut, a stale state, a fault or the boot lock give no presence | `charger/energy.rs:140-249`; `rapi/src/link/snapshot.rs` `vehicle_presence` |
| F7 | `EnergyTracker::observe` returns a departure at a confirmed unplug, and also when the first presence after a boot is "absent" (`AbsentAtBoot`) | `mod.rs:1386-1414` |
| F8 | The session limit is already restored at boot, ended by F7 and carried to core 0 beside the state | `mod.rs:306`; `charger/user.rs:189-209`; `firmware/esp32/src/shared.rs:170`; `config_task.rs:305` |
| F9 | The user record has entries 1 and 2, the system record 1 to 8. A new entry takes the next number; an older image ignores it and drops it at its next write | `config/src/schema.rs:8-50`, `:164-169` |
| F10 | A limit that becomes reached is stored at once and a planned restart waits for it; a failure is retried after 1000 ms with the warning "settings not saved"; the user record does not wait for the image mark | `config/src/manager.rs:13-20`, `:94-96`, `:749`, `:769`, `:1588`, `:1609` |
| F11 | The energy counters are written every 300 s during a charge | `config/src/manager.rs:101` |
| F12 | An unreadable user record starts in Off. An unreadable system record gives the defaults and a warning | spec `config` "Unreadable or missing records fail safe" |
| F13 | With its boot lock, a controller that restarts stays in 0x00 until `$SB`. The lock can be compiled out, or turned off by `$FF L 0` | `open_evse/firmware/open_evse`: `J1772EvseController.cpp:1308`, `main.cpp:2503`, `rapi_proc.cpp:340`; Nova warns when it is off (spec `rapi-link`) |
| F14 | Nova releases the lock during an ordinary pause after 30 s, without `$FE`; the gates allowed are a tested list | `mod.rs:1689`, `:2309`, `:2341` |
| F15 | An asleep controller still follows the pilot and reports a plug-in by `$AT` | `J1772EvseController.cpp` ~l.1428-1475, `rapi_proc.cpp` ~l.1195-1220; seen on hardware for the badge access (L3, `m4-rfid`) |
| F16 | In mode Normal the decision is always "full": no short charge, no Boost | `mod.rs:1537`, `:2083` |
| F17 | The vehicle options travel as one level `WakeOptions`: record entry, `PUT installer/wake`, `WAKE_OPTIONS`, `set_wake_options`, also before the first input | `config/src/record.rs:366`; `api/src/route.rs` `parse_wake`; `shared.rs:64`; `control.rs:80-88`, `:283` |
| F18 | `STATE_BUF` is 3,436 B on `m5-round-figures`, the widest document 3,434 B. The test document names every gate at once. A larger buffer raises the heap reserve of the update | `api/src/render.rs:45`, `api/tests/handlers/state.rs` `full_state`, `api/src/ota.rs:112` (figures branch) |
| F19 | The error naming all 10 gates is 216 B of 224 | computed from `gate_name` (`render.rs:59`) |
| F20 | The Vehicle page draws its switches from a list of field names, with texts `vehicle.<field>` and `vehicle.<field>_hint` | `web-ui/src/VehicleEditor.svelte:64-72` |
| F21 | The settings file reads and writes `installer/wake` as a whole; a file without a field keeps the charger's value | `web-ui/src/lib/backup.ts:13-25`, `compare` |
| F22 | On `m5-round-figures` the UI has 51 B left, the release image 23,840 B | caller's figures, not measured again |
| F23 | A sleep found at a Nova start is held like a user pause, unless the previous run left a note of its own confirmed gate pause. The note counts after reset cause 3 (update, planned restart, panic) or 7 (watchdog), no other | spec `charge-control` l.305-330; `api/src/handover.rs:87`; `firmware/esp32/src/watchdog.rs:38` |
| F24 | `Access::take` drops the badge permission when the requirement changes | `charger/rfid.rs` `take` |
| F25 | At boot the vehicle options are set before the stored badge policy; until then the default policy requires a badge | `firmware/esp32/src/control.rs:82-87`; `rfid.rs` `RfidPolicy::default` |
| F26 | Under its boot lock the controller waits in `setup()` and does not read the pilot. Asleep in that state it reports no vehicle whatever is plugged in: `vehicle_connected` is then false in the API, while the debounced presence stays as it was and `settled` is false | `main.cpp:2507`; `rapi/src/link/snapshot.rs:129`, `:156`; `energy.rs:211-233` |
| F27 | The lock stays until the end of the minimum off time, and as long as the button is neither owned nor absent | `mod.rs:1689`; spec `charge-control` "What keeps the boot lock during a pause" |
| F28 | A change of mode has a floor of 10 s after the last write of a mode that charges, other changes wait 30 s | `config/src/manager.rs:769` |
| F29 | Flag 0x1000 follows the setting "delay timer enabled", inside its window or not | `J1772EvseController.h:114`, `main.cpp:2261`, `:2382` |
| F30 | A badge shown before the plug-in gives a permission that ends after 60 s if no vehicle is seen, and that is bound to the vehicle once seen | `charger/rfid.rs:11` `GRANT_MS`, `follow`, `expires_at_ms` |
| F31 | Reset cause 1 is a power-on, 15 a brown-out, on esp32 and esp32s3; 1 can also be a brown-out on esp32s3. On esp-emu a new emulator process beside a controller that keeps running, and `en low` then `en high`, both give 1 | esp-hal 1.3.0 `rtc_cntl/rtc/esp32.rs:19`, `:50`, `esp32s3.rs`; task 0.3 (L2, esp32s3, esp-emu 1.5.0) |

Measured (task 0.2): the longest user record, every entry at its longest with `start_given`, is 167 B of 560 (163 B before; 166 B with a limit of the car).

Unverified: the reset cause that a dip of the supply gives on the board (task 8.4).

## 2. Decisions

**D1. One new gate, `Gate::ManualStart` (`manual_start`).** Closed when all are true: option on, mode Normal, badges not required, no start given. It is closed with or without a vehicle: the controller already sleeps at plug-in, so the relay never closes before Nova's `$FS`.

- Rejected: reuse `Gate::Rfid`. The page, MQTT and the screen would ask for a badge, and its permission is forgotten at each restart (F2), the opposite of the owner's rule.
- Rejected: a latched user pause at each plug-in. A user pause is not stored, and could not be told from one made by the user.

**D2. The start uses the path of the badge start.** `Command::Resume` and a short press, with this gate closed and no vehicle known absent, give the start and the resume together, judged by `badge_check` (F3), which now sets aside both permission gates. So:

- inside the minimum off time the start is accepted and the `$FE` waits;
- with less than 6000 mA (load shedding) the start is accepted, and the charge begins by the usual automatic resume;
- a reached session limit does not refuse it either: the start ends the limit, as a Resume does;
- the two tries of `vehicle-wake` are there again, from the page, MQTT or the button alike; a Resume that gives no start does not count;
- any other closed gate, Off, a disabled controller, a vehicle known absent: refused, nothing changes.

**Known absent** means: the debounced presence is "no vehicle" and the last reading confirms it (`presence == Some(false) && settled`). Unknown is accepted: under the boot lock (F26, F27) the start would otherwise be refused for 30 s after each power-up, and for ever with a button that Nova does not own. The confirmation matters: when the controller alone reboots, the presence keeps an old "no vehicle" under the lock.

**A start without a car seen lasts 60 s.** It ends after 60 s unless a car is seen, and it is not stored until then. "Car seen" depends on who gives the start:

| Start given by | The car counts as seen at once if |
|---|---|
| HTTP Resume, MQTT `ON`, short press | `vehicle_seen()` (F4): fresh reading, settled, link up, as for the badge. The kept presence is not enough: under the lock or through a link cut it may be of a car that left |
| D6, or Normal chosen during a charge (D5) | the kept presence is "vehicle": a running charge must go on through a link cut |

Otherwise the first `vehicle_seen()` within the 60 s binds the start to the car. A stored start was given to a car already seen: after a restart the 60 s do not apply to it, only a known absence ends it. Same rule and same time as a badge shown before the plug-in (F30). Without it, a start pressed on an empty charger during load shedding would stay for hours if the lock is kept, and would start any car. Normally the lock is released, and the car seen, within about 40 s.

Rejected: refuse the start when the presence is unknown, the current is under 6000 mA and something keeps the lock. The current can fall, a Pause or Off can come, right after an accepted start, with the same result. The time limit covers every case with one rule. Its cost: with a kept lock and no room, the page offers Start again after 60 s.

For the page to agree with the core, `vehicle_connected` is null, not false, while the boot lock is shown, no vehicle is reported and the option is in use (*armed*, D6). Otherwise it stays as today: null for everyone would show a pause icon instead of the plug, and "Present your badge", on an empty charger after each power-up. One condition where the state is made; the shared rule of `rapi`, used by the updates and the installer commands, is not touched.

A second start while the first one waits is an ordinary Resume, since the gate is open: "too soon" with the remaining seconds inside the minimum off time, "gate closed" with less than 6000 mA. The start stays. A Pause cancels the pending charge and keeps the start; the next Resume needs nothing more.

This differs from the remote start of a badge, which load shedding refuses. Someone who presses Start at dinner time would otherwise have to come back later, while today the car starts by itself. The badge behaviour is not touched.

**D3. Both options on: the badge is the start.** While a badge is required the new gate stays open and no start is recorded. When the installer stops requiring badges, D6 decides whether the car counts as started.

**D4. The start holds until the car leaves.** `start_given: bool` in `UserState`, beside the session limit. It becomes false whenever the vehicle is known absent (D2): a level, not the departure event of F7, which does not come when the presence was already "no vehicle". It takes two readings in a row without a car; one is enough when the presence was already "no vehicle" and no car has been seen since. Nothing else ends it but the 60 s of D2, turning the option off and a factory reset. Not: a link cut, an unknown state, a controller reboot, a pause, a mode change, load shedding, a reached limit.

**D5. Choosing Normal.** Decided by the owner (Q1 and Q2, 2026-12-30).

- Q1: a car that only waits, under Solar or Scheduled, waits for Start once Normal is chosen. From Off too: Normal resumes only if the start was given before. The other choice saves one tap, but an automation that sets the mode would start cars.
- Q2: a car that is charging (status "charging", and Nova asks for a charge, not for a pause) under Solar, Scheduled or a Boost when Normal is chosen goes on: it counts as started. Otherwise a tap on Normal would open the relay under load and ask for a second tap. A short charge at plug-in counts as a charge. Off or Pause, then Normal at once, is not this case: the controller may still report the charge, but Nova already asks for a pause.

**D6. One rule when the option takes effect.** *Armed* = option on and no badge required. When armed goes from false to true, the car counts as started if it may be there (not known absent, D2) and the badge gate was open just before. "Just before" is read before `Access::take` drops the permission (F24).

| Change | Effect |
|---|---|
| Option on, badges not required | a car already there goes on; the wait begins at the next plug-in |
| Badges no longer required, the car started by badge | goes on, counted as started |
| Badges no longer required, the car waiting for a badge | still waits, now for a start |
| Option on while badges are required | not armed: nothing is recorded, so the row above holds later |
| Badges required | the badge rules apply; a start already given stays recorded |
| Option off | the start is cleared; the car charges by the usual rules, after the dwell of 30 s |
| Option off, then on again within that dwell | the waiting car counts as started: turning the option off let it charge. Action of the installer, accepted |

Nothing set before the first input call is a change: at boot the options come before the stored badge policy (F25), and armed would otherwise seem to go from false to true at each boot.

**D7. What is stored, and when.**

- The option: system record, entry 9, `manual_start: bool = false`; if dropped "a car charges as soon as it is plugged in". Carried inside `WakeOptions` (F17): no new route, cell or message.
- The start: user record, entry 3, `start_given: bool = false`; if dropped "the car waits for a new start". Once a car has been seen (D2), a change of it is written at once, past both the 30 s delay and the 10 s floor (F28), like a limit that becomes reached (F10). A planned restart waits for it.
- It acts before it is stored. The charge does not depend on the flash.
- Wear: 2 small writes per charge, against 12 per hour of charge for the energy (F11). None with the option off. While a badge is required, only the end of a start given before.

Rejected: storing the option in the user record. An unreadable record would then give Off instead of automatic starts, but it needs a new command through the charger for a comfort option (R4).

**D8. Front button.** Only when Nova owns it.

| Situation | Short press |
|---|---|
| Waiting, vehicle there or unknown | start |
| Waiting, unknown, no car seen for 60 s after the press | the start ends |
| Waiting, vehicle known absent | refused; no start in advance |
| Start given, `$FE` waiting for the minimum off time | refused "too soon", the start stays |
| Charging | user pause; the start is kept |
| Paused after a start | resume, as today |
| Badge required | refused, as today |
| Off | ignored, as today |

A long press is only reported. If a factory reset begins before the `$FE` of a press has left, `hold_local_resume` takes back the press and the start with it, even one given earlier: the car then waits, which is the safe side. A button that the controller kept wakes the relay itself: Nova pauses it again within 1000 ms and no start is given; use the page.

**D11. A dip of the supply that restarts only the Wi-Fi board.** The note of F23 covers updates, planned restarts, panics and the watchdog: a started charge held by load shedding then resumes by itself, with nothing to add. A dip leaves no note, and the sleep found would be a user pause: a charge that was started would wait for ever. So after cause 1 (power-on) or 15 (brown-out), with armed and a stored start, a first sleeping reading is Nova's own pause, under these conditions: link up, within 15000 ms, no controller reboot seen before, and **the delay-timer flag 0x1000 clear** (F29).

The boot lock does not count here, unlike for the note, whose rule stays as it is:

- lock absent and timer on: the controller may sleep by its timer, so the sleep stays a user pause;
- lock shown and timer off: Nova's own `$FS` under the lock (a cut, then a dip) explains the sleep, and an authorised charge must not stay blocked.

After causes 3 and 7 a missing note means that the pause was not Nova's. Any other cause keeps the user pause. Given by a `&mut self` setter in `control::build`, after the restores: `with_start_hint(self)` would move the `Charger` through the boot stack.

Cost: a user pause is lost in such a dip, as in a full power cut. A stored start tells that the charge was authorised, not that it was paused.

**D9. Web page within its budget.** One switch by F20, one text for the gate, the main action "Start" with the existing texts "Start" / "Démarrer" (`boost.start`). Measured by the probe (task 0.1): the page adds 164 B, where `origin/main` leaves 51 B. Cuts, both languages:

| Cut | Bytes gained |
|---|---|
| `installer.light_hint`: last sentence, "Only chargers with a colour light…". It prevents no wrong setting and is in the user guide, "The light on the charger". The requirement "Light settings" asked for it: changed in the `web-ui` delta | 44 |
| `setup.follow_late` without the name in the router's list | 34 |
| Texts with the words of another one: `charge.paused.mode_off` (never shown outside Off) 19, `charge.paused.gate` (`charge.gate.unknown`) 13, `command.error.gate_closed` (same) 11, `update.controller_max` (`details.cap.controller_max`) 8 | 51 |
| Seven texts shortened without losing what prevents a wrong setting: `setup.welcome_intro`, `setup.portal_intro`, `setup.usb_erase`, `auth.recovery_required` (both ways to erase stay), `auth.unknown`, `installer.voltage_hint`, `mqtt.shedding_save_warning` | not measured one by one |

Dropped after the probe, they gain nothing: the reuse of keys for `setup.ap_name`, the two setup titles, `charge.status.label` and `update.restarting`. The safety warnings (stuck relay, opening the firmware page, start without badge) are not touched.

Result on the built page, `tools/ui-size.sh origin/main`: -107 B, 158 B left. The budget is not raised.

While a car waits, load shedding says "Cannot charge now" on the Charge screen instead of promising a resume, and gives no advice on its own page. "Below minimum" does not hide the sentence of the start. A start given during load shedding is confirmed by its gate opening: the page's resume command carries a `start` flag for that.

**D10. The state document does not grow.** `manual_start` is never closed together with `rfid` or `schedule`, nor in mode `scheduled`: +15 B, but at least −21 B. The worst-case test keeps its size and names the gates that can be closed together; a test proves the exclusion. `STATE_BUF`, `ERROR_BUF` (213 B at most with this gate) and the heap reserve of the update stay as they are.

## 3. Power-up

1. The controller waits in its boot lock (F13); no current.
2. Nova reads its records. Start stored: the gate is open. No start: closed from the first resolution.
3. No start: `$FS`, then after 30 s `$SB`, never `$FE`. Start is offered from the first readings, the car being unknown until the lock is released.
4. Start stored: `$SB` after the 30 s minimum off time, the charge goes on. With the lock kept for longer (load shedding, button not owned) the start stays: the 60 s do not apply to a stored start. If no car is there, it ends at the known absence (D4).

A user pause is not stored: after a power cut, a started then paused charge goes on, as today.

## 4. Failure modes

State kept in each case: "waits" = gate closed, target pause.

| Step | Error | Power cut or restart | Concurrent request | Client gone | Stale or reordered input |
|---|---|---|---|---|---|
| Start accepted (RAM) | refused: nothing changes | before its write ends: the car waits, a new start is needed. Safe side | pause or Off after it: applied after, wins. Two starts: the second is a plain resume | the start stays: it was accepted in one call | stale state or link down: the fault or heartbeat gate refuses. Unknown presence: accepted, ended at the first known absence, or after 60 s. A retained MQTT `ON` is dropped before the core |
| 60 s without a car seen | none: a time | not stored: the car waits after it | a Resume meanwhile does not extend it | none | a first reading after the 60 s comes too late: Start again |
| Normal chosen during a charge (Q2) | none: no frame is sent | before the write ends: the car waits after the restart | after a Pause or Off: Nova asks for a pause, so nothing is given, even if 0x03 is still read | none | state stale: status unknown, nothing is given |
| Write of the start | charge goes on, "settings not saved", retry each 1000 ms. A cut meanwhile: the car waits | record of before or after, never a mix: checked record | Off in the same moment: one record holds both, Off keeps its own urgency | none | the writer compares values: the latest wins |
| `$FE` sent | `$NK` or no wake: held as a user pause, start kept; Resume tries again | the start is stored: the charge goes on after 30 s | a gate that closes before the frame leaves cancels it | none | unchanged rules of the link |
| Confirmed unplug, start ended | write fails: retried; a cut meanwhile leaves "started" stored | at boot, no car: ended (D4). Another car already there: R1 | a Resume in the same turn is judged on the state read last | none | one reading, a link cut or a fault ends nothing |
| Option or badge requirement changed | write fails: 503, option, requirement and start unchanged | between the two writes: armed with no start stored: the car waits; option off with a start left: not used, set again when armed | a Start at the same moment: applied by core 1 in order; at worst a second Start is needed | applied once stored | nothing before the first input call is a change |
| Nova restarted alone | none | causes 3, 7: the note decides; 1, 15: D11; others: user pause | a Pause before the first reading wins, as with the note | none | first reading late, timer flag set, or after a controller reboot: user pause |
| Factory reset | unchanged; the press and its start are taken back | records erased: option off, no installer maximum, no charge | a Start after the latch is refused | none | none |
| Controller reboot | none | none | none | none | gate as before; lock released by F14, or the charge goes on after 30 s |

Loss of the link: the existing rule of the controller's heartbeat applies. The start is neither given nor ended.

## 5. Invariants

- **I1** Option on, mode Normal, no badge required, no start given: Nova sends no `$FE`, and no `$SB` that ends a pause, of its own.
- **I2** A start is given only by an accepted Resume or short press while the vehicle is not known absent, by D6 with the badge gate open, or by Normal chosen during a charge (Q2).
- **I3** A start never outlives a known absence, nor, unless it was restored from storage, 60 s without a car seen (D2) after it was given; a link cut, an unknown state, a pause, a mode change or a controller reboot never does.
- **I4** After any sequence of changes, write failures and power cuts, the start in force is that of the last completed write.
- **I5** A start opens no other gate and changes no cap.
- **I6** With the option off, every frame is the same as before this change, and nothing is written for it.
- **I7** While a badge is required the gate `manual_start` is open and every badge test passes unchanged.
- **I8** `manual_start` is never closed with `rfid` or `schedule`.
- **I9** A car that waits for a badge or a start, and was given no start before, is never started by turning the option on, by a change of the badge requirement or by a restart; turning the option off lets it charge, also when it is turned on again within the dwell; one that charges with a permission is never stopped by them, a restart with badges required excepted.

## 6. Accepted limits

- **R1** A car exchanged where Nova cannot see it (charger without power, Nova restarting, link cut, fault, state 0xFF, less than two readings, boot lock) is taken for the same one. Same as the session limit. The boot lock normally lasts about 30 s after a power-up of the controller. It lasts as long as the pause, hours for instance during load shedding, with a button that Nova does not own or the delay timer on.
- **R2** Without a working boot lock the controller may charge for a few seconds at power-up (F13). Not preventable by Nova.
- **R3** The controller's own delay timer: no rule of its own, the guides ask to turn it off. Outside its window the controller goes to sleep by itself after `$SB`; that sleep is held as a user pause, also with a stored start, and Resume is needed.
- **R4** An unreadable system record, or an older image after a failed update, brings back automatic starts; the first shows the existing warning.
- **R5** After a planned restart, panic or watchdog reset without a valid note, a started charge that slept needs Resume. Cases: the start was still waiting for the minimum off time; the pause was not confirmed yet; the link was down or the reading stale; the controller still showed its boot lock; Nova does not own the button; a try of `vehicle-wake` had switched the pilot off (`$FD`), also after a dip. A charge in progress goes on.
- **R6** An installer's console `$FE` is not refused during the wait, as during a schedule wait; Nova pauses the controller again within 1000 ms. The guard of the console (`rfid_closed`) protects an access, which this option is not. So `rapi` is not touched.
- **R7** Without a car the light is violet, as for a badge or a schedule. The screen says "Ready", or what holds the current, as without the option.
- **R8** A start given without a car seen (D2), when no car is there, keeps the gate open for 60 s at most. A car plugged in meanwhile is started, as after a badge shown before the plug-in.

## 7. Options considered as a whole

1. New gate, badge path reused, one bit in each of two existing records (chosen).
2. Badge access extended with a "no reader" policy: smaller in the core, but changes the badge record and rules, and shows the wrong words.
3. A new mode "Manual": clear on the page, but one more value for every client, the stored mode and an older image, which would find the whole user record unreadable.

Nothing here blocks TLS, OCPP (a remote start maps to this start) or a TFT.

## 8. Questions answered by the owner (2026-12-30)

- **Q1** A car waits under Solar or Scheduled and Normal is chosen by hand: does it wait for Start? Yes.
- **Q2** A car charges under Solar, Scheduled or a Boost and Normal is chosen: does the charge go on? Yes, counted as started.
