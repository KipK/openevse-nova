## Context

The path (grant, one slot, checks at send time, one write, resync, answer from the value read back) comes from `m3-cable-current-detection`. This change adds commands, members of the resource and rows of the page, and one step to the path: the current put back right after a write that changes it (D2).

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$SC n` keeps n in EEPROM **and applies n at once**, bounded by the hardware maximum (24 A at level 1) | `SetCurrentCapacity` |
| F2 | After a restart the controller applies its kept maximum until Nova's first `$SC n V`. It also applies it, whole, halved or quartered, each time a thermal reduction starts or ends | `rapi-link`; `J1772EvseController.cpp` l.2107-2175 |
| F3 | 9.0 is built with a default maximum of 24 A at level 2; level 1 is limited to 24 A too | `platformio.ini`, `open_evse.h` |
| F4 | `$SC n M` writes only if the byte was never written, else `$NK`. Unwritten, it reads the maximum of the build: 80 A on 9.0, 32 A on some 8.2 builds. The write lowers the current applied if it is above, and never raises it | `SetMaxHwCurrentCapacity` l.2557, l.1313; `platformio.ini`, 9.0 l.37 and 8.2 (`5a2cf42`) l.40 |
| F5 | At level 1, `$GC` gives 24 A in place of the hardware maximum | `rapi_proc.cpp`, get `C` |
| F6 | `$SL 1\|2` ends the automatic detection, resets the voltage to 120 or 240 V and applies at once the kept maximum of the new level. Nova never read that one; only the hardware maximum bounds it, 80 A | `SetSvcLevel` |
| F7 | Automatic detection is made for split-phase grids | comment in `open_evse.h` |
| F8 | `$FF F 0` skips the test before the relay closes; a trip circuit that works stays active. After a **failed** test it may be dead, and after one kind of failure the controller even ignores its trips until a restart | `J1772EvseController.cpp`, `SetGfiTripped`; `targets/m328p/Gfi.cpp` l.69-110 |
| F9 | `$SA` writes two 16-bit values with no check. The over-current check of 9.0 uses the calibrated current: the lower the scale, the later it stops a vehicle | `SetCurrentScaleFactor`; `Update` l.2059 |
| F10 | `$FC` puts the three counters back to 0 and also zeroes the controller's energy total. It exists only since 2026-02-03: an older 9.0 answers `$NK` | `rapi_proc.cpp`, commit `360ba17`; `ResetFaultCounters` |
| F11 | The test charger is at level 2, detection off, monochrome display, GFCI self-test and boot lock off (`$GE` 6 2321, flags in hexadecimal). Its maximum of 24 A is the level 2 default of F3 (`$GC` 6 80 6 24) | console, 2026-12-27 |
| F12 | The boot lock (vflag 0x4000) is set only when the controller starts, and only if it is enabled then. `$FF L 1` thus changes nothing until a restart. Then the controller waits, relay open, until `$SB`: in 0x00, or in 0xFE after Nova's `$FS` | `J1772EvseController.cpp` l.1308, `main.cpp` l.2503 |
| F13 | A controller restarted in Off reads 0xFE with the lock shown (F13 of `m3-cable-current-detection`). Nova sends `$SB` only with a verified heartbeat, 30 s after the restart at the earliest, and for a charge that may run or a pause that only waits. Not in Off, nor in a pause asked by the user | `link/mod.rs`, `boot_lock_release`; `charger/mod.rs`, `pause_unlocks` |
| F14 | A self-test (0x09), stuck relay (0x08) or ground (0x07) that fails at start leaves the controller in a loop until it is restarted, still answering RAPI. The loop never looks at the state again, and `Sleep` has no fault guard: `$FS` makes it read 0xFE, then `$FE` 0x00. The pilot is not read, so the vehicle flag is not a reading | `J1772EvseController.cpp` l.1340-1370, l.748, `Enable` |
| F15 | Each service level has its own kept maximum | `GetMaxCurrentCapacity` |
| F16 | A controller in state A closes its relay for a vehicle by itself, with no `$SB` or `$FE` | `J1772EvseController.cpp`, `Update` |
| F17 | In the main loop: a stuck relay (0x08) blocks until a restart, vehicle or not. A bad ground (0x07) lasts as long as it is seen, without a vehicle too on some boards. An overheating (0x0A) comes back at once after an unplug while a sensor reads too hot, and the controller then answers only every 5 s. The vehicle flag is a reading in these cases | `Update` l.1554-1700, l.1945-1995, `HardFault` |
| F18 | The diode (0x05), ventilation (0x04) and over-current (0x0B) faults, and a self-test that fails just before a charge, need a vehicle. Unplugging ends them | `Update`, `HardFault(1)` |
| F19 | `$FF L 0` changes the setting only. A lock already shown stays until `$SB` or a restart | `EnableBootLock`, `J1772EvseController.h` l.369 |
| F20 | A build older than 2026-03-16, every 8.2 included, reads the arguments of `$SA` without a sign: `-135` is stored as `-2865` | `rapi_proc.cpp`, commit `457c46c`; `dtou32` in `5a2cf42` |
| F21 | The display type is a flag of `$GE` (0x0100), read in the resync. `$S0` gets `$NK` from a build without a colour display | `SetBacklightType`, `rapi_proc.cpp` l.413 |
| F22 | `$GF` is polled once after each sync, then every 300 s, outside the resync. A failed one is not sent again before the next period. `$GA` is not read by the link | `link/config.rs`, `link/mod.rs` `attempt_failed` |

## Goals / Non-Goals

**Goals:** the settings of the proposal. **Non-Goals:** changing them during a charge; copying them into Nova.

## Decisions

### D1 The controller maximum stays under Nova's installer maximum
By F2 it is the current of a controller that restarts alone. Above the circuit's rating, a vehicle could draw it for the time Nova needs to speak. A thermal reduction that ends brings it back too. The other bound is the hardware maximum read in `$GC`, which is 24 A at level 1 (F5). Without an installer maximum, the write is refused. The API checks the bounds, and core 1 checks them again, against the installer maximum in force when it takes the request.

The bound holds for a write only. Lowering Nova's installer maximum later, or changing the level (F15), can leave the controller's above it: the page then says so.

### D2 `$SC n` and `$SL` are followed by the current of Nova, in the next frame
F1 leaves the pilot at n, F6 at the kept maximum of the level. The resync sends no `$SC`: the target would come only after its six or seven frames. By F16, a vehicle plugged in meanwhile would charge at that maximum.

So the frame right after the write, whether it was answered, refused or timed out, is `$SC x V`, before the resync. x is the lowest of:
- the current of the target or, during a pause, the permitted current;
- the permitted current when the frame leaves;
- the last current read before the write, so that a thermal reduction is kept.

It is 6 A at least, and 6 A when Nova has no fresh target or did not read the current.

`reboot_resend` already sends a frame after `$AB`, before any other and in any phase. The same step is used, with two differences:
- it is always a held run (`COMMS_LOSS` with another current), never `$FS`, which `reboot_resend` sends first in a pause;
- only an answer that prints the current in force ends it. Today any answer does. Another answer counts as a failed attempt, so that the link goes down after three in a row and the step cannot last for ever.

How long the wrong current can last:
- write answered: one frame;
- its answer lost: the timeout of 2 s, then one frame;
- all answers lost: about 6 s until the link is down. Then the controller goes to 6 A by its heartbeat fallback, within 30 s of the last pulse.

The last bound needs the heartbeat. So `$SC n` and `$SL` are sent only while it is verified; otherwise 409 `controller_state_unknown`.

### D3 The service level goes through the resync
F6 puts the voltage back to a default, which is how Nova detects a lost reboot. That check reads `$GG`, which is polled only while synced, and the path never goes back to synced before the resync, whose `$SV` sets a new reference. No code is needed, only a test. A `$AB` still counts as a reboot.

"Already set" compares the level and the automatic detection together: level 2 found by detection is not yet level 2 set.

D2 is not enough for the level. By F6 the current in between has no known bound: a vehicle that charges, or is plugged in, could draw it for the times of D2. So `$SL` is sent only on a reading 0xFE with the boot lock clear and no vehicle flag. The pilot is then steady at 12 V, and a vehicle does not charge until `$FE`, which Nova does not send in Off, or until someone presses the charger's button: that case stays open for the times of D2. The page says to choose Off first. In any other state: 409 `controller_state_unknown`.

The `$GC` of the resync then gives the kept maximum of the new level. If it is above Nova's installer maximum, the page says so and asks to lower it before Off is left.

### D4 Every check has a switch, on the installer path only
Owner decision of 2026-12-27; it replaces that of 2026-12-26, where only the self-test could be turned off. `InstallerCommand::SetSafetyCheck(check, bool)` covers the eight checks, boot lock and GFCI self-test included. Normal code has no such command in either direction, and the debug console still refuses them.

- Turning any of them off needs `confirm` with the name of the setting, in every state. The API checks it; the link does not need to know.
- While a check other than the self-test is off, the warning `safety_check_disabled` stays, as today.
- A check that this controller does not have is not changeable. "Already set" and the outcome compare the flag of `$GE`, not the reported state, which is null on an unknown build.

### D5 What the page says of each check
One sentence before it is turned off, true whether the check has just failed or not:

| Check | No longer protected |
|---|---|
| GFCI self-test | Turn it off only if the circuit has its own GFCI |
| Diode | The charger no longer makes sure that a real vehicle is at the end of the cable |
| Ventilation | The charger also charges a vehicle that asks for a ventilated room |
| Ground | The charger may charge without an earth connection |
| Stuck relay | The plug may stay live after a charge, and nothing says so |
| Temperature | The charger no longer reduces or stops the charge when it is too hot |
| Over-current | The charger no longer stops a vehicle that draws more than allowed |
| Boot lock | After a restart, the charger may charge at its own maximum before Nova sets the current |

Before turning the boot lock on, it says that after a restart the charger waits for Nova before it charges.

### D6 Calibration, counters and display type: how each is read back
**Display type.** Its flag is in the resync (F21): same rules as a check, without a confirmation.

**Calibration.** `$GA` becomes a poll with the rules and the period of `$GF` (F22): once after each sync, never in the resync. A refusal or a missing answer thus slows no sync, leaves the value null and the setting not changeable, and is tried again at the next period.

**Counters.** `$GF` is already read this way.

After `$SA` or `$FC`, the first `$GA` or `$GF` answered after the resync decides, by the rules of the path; a value read before the write never counts. If that reading fails: 504 `outcome_unknown` at once. In the worst case, 3 s of waiting, 2 s for the write, the resync and 2 s for this reading stay below the 12 s of the path.

- `PUT {"current_calibration": {"scale": 214, "offset_ma": 0}}`.
- `PUT {"fault_counters": 0, "confirm": "fault_counters"}`: 0 is the only value accepted. Done means 0, 0 and 0. Counters already at 0: 200, nothing sent, and the controller's energy total stays.

**Bounds of the calibration.** The scale stays between half and twice the one in force, which stops typing errors. The offset is 0 to 2000 mA; down to -2000 mA only if the one in force is negative. By F20 a negative one would be stored wrong, by tens of amperes, on a build that Nova cannot tell from the others; a controller that already shows one is a board made for it.

**No overall bound for the scale.** Repeated changes can go past half or twice the first value, on purpose:
- the default depends on the board (37 to 220 in the source) and no command gives it. A fixed range wide enough for all of them would let a board of 220 go down to 37: no protection;
- a first value remembered by Nova would be wrong after a change of controller, and would break the rule that Nova stores nothing;
- what it would protect, the over-current check (F9), can now be turned off by the same installer.

What remains: an installer session, a vehicle unplugged, one step at a time, the value read back, and a text that says what it changes.

### D7 Thermal thresholds are not offered
`$FO` is not in the installer path (owner).

### D8 The boot lock needs no change in the link
By F12, turning it on shows no lock flag, so nothing looks like a restart. At the next start, the existing code sees the lock, handles the reboot and releases it last. What changes is the behaviour of the charger (F13): it no longer charges if Nova is stopped, and it stays locked in Off.

By F19, turning it off frees nothing before a restart either. From then on, the controller starts at its own maximum (F2, bounded by D1), and a restart that Nova did not hear is seen only by its default voltage.

### D9 No setting can trap the installer: one table
A check that fails at start blocks the controller, and the presence rule would then refuse every write, the one that turns it off included. The rule of `m3-cable-current-detection` (its D7) becomes one table:

| Setting to turn off | Its own fault state | Also in the two start states |
|---|---|---|
| Cable detection | 0x0F | yes |
| GFCI self-test | 0x09 | yes |
| Stuck relay check | 0x08 | yes |
| Ground check | 0x07 | yes |
| Temperature check | 0x0A | yes |
| Boot lock | none | yes: Nova may be unable to release it |

The two start states are 0x00, with or without the boot lock, and 0xFE with the boot lock shown. The vehicle flag must be clear. Only turning off is accepted. The diode, ventilation and over-current checks are not in the table: unplugging ends their faults (F18). For the temperature check, the start states are the way out when a sensor is wrong: the controller answers badly in 0x0A (F17), but well while its boot lock is shown.

**What the start states let through.** They do not tell which fault is behind them, or whether there is one:
- the installer can turn off a check that is not the cause. It is confirmed, it is what was asked, and it unblocks nothing: the real fault shows again at the next start;
- a vehicle may be plugged in without being seen. The write closes no relay. After a failed start nothing charges before a restart; after a cable fault the charge can start at once (D7 of the other change). So the page asks to unplug first;
- in 0x08 the relay may be **closed**: the plug can be live, with or without the write. After a restart with the check off, nothing reports it any more, and the text of D5 says so;
- after a self-test failure the trip circuit may be dead (F8). The page cannot always know that the test failed, so its text is the same in all cases: only if the circuit has its own GFCI;
- with the boot lock off, `$FS` leaves 0xFE without a lock. The ordinary rule then accepts every setting, on a flag that is not a reading. The current they set applies only after a restart or once the short circuit is gone, and D1 and D2 bound it.

After a failed start, the controller must be restarted to leave the fault: the page says so when the fault or the blocked start is still there after the write.

### D10 One row and one confirmation, wherever they are shown
The UI is reorganised by a change of its own before the UI tasks: settings grouped by subject, no "Installer" page. This change says what is shown, said and asked for each setting, not where. The rows and the confirmation created by the other change are reused. The names of the checks are those that Status already shows.

### D11 The hardware maximum is offered only when it was never set
No command tells whether the byte was written, but by F4 a written one can hardly read 80 A. So:
- it can be changed only when `$GC` was read at level 2 with 80 A. Otherwise the value is shown without a control, and the page does not say that it was set: an 8.2 build can read 32 A unwritten. At level 1 `$GC` does not give it (F5): the value is unknown;
- the range is Nova's installer maximum to 79 A. Lower, it could never be put right; 80 A changes nothing. With an installer maximum of 80 A nothing is left to set, so it is not offered. Without an installer maximum: 409 `limits_not_set`. Core 1 checks the range again, as in D1;
- it needs a confirmation. The page asks for the rating of the charger's hardware, not of the circuit;
- an `$NK` means that the byte was written at 80 on purpose: 409 `command_refused`, nothing changes.

No `$SC x V` follows it: it cannot raise the current applied (F4).

## Failure modes

The table of `m3-cable-current-detection` applies. In addition:

| Failure | Result |
|---|---|
| Reply to `$SC n` or `$SL` lost | after 2 s, the next frame is `$SC x V` all the same |
| `$SC x V` lost, or answered without a current | sent again at 6 A, before anything else: two tries in all if the write had no answer, three if it had. Then the link is down, after about 6 s, and the controller falls back to 6 A within 30 s of the last pulse |
| Vehicle plugged in right after `$SC n` | it can draw n until `$SC x V`, for the times of D2; n is bounded by D1 |
| Vehicle plugged in right after `$SL` | the controller sleeps: no charge, unless someone presses the charger's button in the same moment (D3) |
| `$SL` asked outside Off, or with the boot lock shown | nothing sent, 409 `controller_state_unknown`; the page says to choose Off first |
| Link lost right after `$SC n` or `$SL` | the controller falls back to 6 A by its heartbeat supervision, verified before the write |
| Nova restarts after `$SC n` and before `$SC x V` | n stays in force until Nova speaks again, or until the heartbeat falls back; n is bounded by D1 |
| Nova restarts after `$SL` and before `$SC x V` | the controller sleeps, and Nova starts again in Off with the current sent before any `$FE` |
| Installer maximum lowered while the request waits | checked again by core 1: 422 `limit_out_of_range`, nothing sent |
| Thermal reduction in force at the write | kept: x is not above the last current read. The kept maximum comes back when the reduction ends, bounded by D1, until Nova corrects it |
| Controller restart right after `$SC n` | n is its start value: bounded by D1 |
| Restart after `$SL`, kept maximum of the level above Nova's | the controller starts at it; warning on the page before Off is left, and the installer lowers it |
| `$SL` answered, `$SV` lost | the link's retry; Nova's energy uses its own voltage |
| A check on, and it fails at start | 0x07, 0x08 or 0x09, or 0xFE or 0x00 once Nova has sent `$FS` or `$FE`; the installer turns it off in any of these states (D9), then restarts the controller |
| Self-test fails just before a charge | 0x09 with the vehicle flag: refused. Unplugging ends the fault; the test can then be turned off as usual |
| The wrong check turned off in a start state | nothing is unblocked; the real fault shows at the next start, and the warning stays until the check is on again |
| Temperature check on, a sensor reads too hot | 0x0A, answers every 5 s: the write may time out, sent once, the value read decides. Otherwise the controller is restarted and the check turned off while its boot lock is shown |
| Nova cannot release the boot lock (heartbeat or `$SB` refused) | the installer turns the lock off in the start state, then restarts the controller |
| Boot lock on, Nova stopped or heartbeat unavailable | after a restart the charger does not charge until Nova releases it |
| Boot lock on, controller restarted in Off | 0xFE with the lock shown, vehicle unknown: 409 `controller_state_unknown` until Off is left and the lock released, except to turn off a setting of the table of D9. For the service level, Off is then chosen again |
| `$FC` or `$SA` applied, reply lost | not sent again; the first `$GF` or `$GA` after the resync tells |
| This `$GF` or `$GA` refused or lost | 504 `outcome_unknown` at once; the value shown is null, or the one read before, until the next period |
| A fault counted between `$FC` and `$GF` | 409 `command_refused`; the page shows the counters |
| Power cut between the two EEPROM writes of `$SA` | new scale with the old offset: 504, and the page shows both |
| Hardware maximum set too low | cannot be undone by any tool: never below the installer maximum, and a confirmation |
| Reply to `$SC n M` lost | not sent again; the value read decides |

## Risks / Trade-offs

- [Many settings in one change] → each is a separate task and can be dropped alone.
- [Heartbeat unavailable on a controller] → the maximum and the service level cannot be changed (D2). Nova allows no charge on such a controller either.
- [An installer turns off checks that protect people] → owner decision: installer session, one at a time, a confirmation that names it, one sentence on the consequence, and a warning that lasts.
- [A start blocked by a check is shown as a pause (0xFE)] → Nova sends no `$FS` after a start that reports a failure, so 0x07, 0x08 or 0x09 is the usual case.
- [Size of the UI] → the reorganisation of the UI sets the budget; each row reports its size.
- [Level 1 against level 2] → the page describes them as 120 V and 208–240 V.
