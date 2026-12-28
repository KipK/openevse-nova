## Context

The path (grant, one slot, checks at send time, one write, resync, answer from the value read back) comes from `m3-cable-current-detection`. This change adds commands, members of the resource and rows of the page. It also adds to the path itself: D12 lists what each command needs that the cable detection did not. The pages, and the grant made for a command, come from `m3-settings-by-subject`. The restart of the controller (D13) was moved here from that change on 2026-12-27.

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
| F8 | `$FF F 0` skips the test before the relay closes; a trip circuit that works stays active. After a **failed** test it may be dead. If its input stayed high during the test, the controller also ignores real trips until the next self-test or a restart | `J1772EvseController.cpp`, `SetGfiTripped`; `targets/m328p/Gfi.cpp` l.69-110 |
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
| F19 | `$FF L 0` ends the wait at start **at once**. The flag 0x4000 stays shown until `$SB` or a restart, but no longer holds the relay. In 0x00 a charge can then start by itself; in 0xFE the controller stays asleep until `$FE` | `IsBootLocked`, `J1772EvseController.h` l.456-463; `main.cpp` l.2507 |
| F20 | A build older than 2026-03-16, every 8.2 included, reads the arguments of `$SA` without a sign: `-135` is stored as `-2865` | `rapi_proc.cpp`, commit `457c46c`; `dtou32` in `5a2cf42` |
| F21 | The display type is a flag of `$GE` (0x0100), read in the resync. `$S0` gets `$NK` from a build without a colour display | `SetBacklightType`, `rapi_proc.cpp` l.413 |
| F22 | `$GF` is polled once after each sync, then every 300 s, outside the resync. A failed one is not sent again before the next period. `$GA` is not read by the link | `link/config.rs`, `link/mod.rs` `attempt_failed` |
| F23 | The menu on the controller's own display changes the diode, ventilation, ground, stuck relay and temperature checks, the self-test, the display type, the service level and the maximum current. Nova hears nothing of the checks, the self-test and the display type; a maximum or a level that changes the current applied gives an `$AT`. The boot lock, the over-current check, the cable detection, the calibration and the counters have no menu | `main.cpp` l.1244, 1305-1309, 1343-1552, 1608; the only callers are in `rapi_proc.cpp` for the others |
| F24 | The link reads `$GE` only in a resync: its reading can be days old. "Already set" is judged on it today, when the command is submitted and when it leaves | `link/installer.rs`, `submit_installer` and `installer_check` (L1) |
| F25 | A command that cannot be encoded ends as "grant expired" | `link/installer.rs:192` (L1) |
| F26 | `$FR` has no reply. The controller puts the pilot at 12 V, waits 3 s more if its relay is on, then resets by its watchdog. At start it shows 1.5 s for each disabled check among six, before its self-test and `$AB`: 9 s if all are off | `rapi_proc.cpp` l.403; `J1772EvseController.cpp`, `Reboot`, `ShowDisabledTests`; `open_evse.h` l.717 |
| F27 | The flag 0x0040 of `$GS` is the command of the relay, not its contact: with a stuck relay it can be clear. The flag 0x0002 is set during a fault that blocks the main loop. For a stuck relay found while running that is until a restart; a start that fails does not set it. The flag 0x0080 means that the ground-fault circuit tripped at least once since the start | `J1772EvseController.h` l.100-117; `HardFault`, `SetGfiTripped`; `Init` |
| F28 | `$FR` clears any fault, a ground fault with a vehicle plugged in included | F26 |
| F29 | The debug console refuses `$FR` in a fault, with a stale target or heartbeat, while charging, and within 60 s of its last run command. It waits 10 s for `$AB` | `link/console.rs`, `console_check`, `CONSOLE_RESTART_WAIT_MS` (L1) |
| F30 | After `$AB`, Nova sends its current or `$FS` before anything else, and no `$FS` after a start that reports a failure. It does not keep what `$AB` reported | `link/mod.rs`, `controller_rebooted` (L1) |
| F31 | In 0x0A without a vehicle the controller listens once, then is deaf for 5 s, again and again. Nova gives an answer 2 s, and three failures in a row put the link down: it is down most of the time. What it sends meanwhile waits in the serial buffer (64 bytes) and is answered late, at the next listen | `Update` l.1945-1960, `HardFault(1)`; `link/config.rs` (source; not measured) |
| F32 | From `$FR` to `$AB`: 4.93 s, three times out of three, with one of the six checks of F26 off. The `$AT` 0x00 comes at 3.37 s. With the six off, F26 gives 12.4 s | test charger, `D9.0.0.legacy`, console, 2026-12-27 (L3); the 12.4 s are calculated |
| F33 | The over-current check had the flag of the temperature check, 0x0400, until upstream 8d9dc3e (2026-07-10), which gave it 0x4000. The branch `release/9.0.0` still has the old one. `$FF O 0` then also turns the temperature check off, and `$FF T 0` the over-current one; the menu of the controller's display does the same, and Nova sees it at the next reading of `$GE` only (F23). No version string tells these builds apart | upstream history; test charger, `D9.0.0.legacy`, 2026-12-28: `$FF O 0` gives `$OK` and 0x0400 |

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

The controller's own delay timer (vflag 0x1000) can end that sleep by itself, without Nova and without a button. While it is set, `$SL` is refused in the same way, and so is turning the boot lock off (D8). Off does not help then: in Off, the page says to clear the timer set on the charger's own display and to try again.

The `$GC` of the resync then gives the kept maximum of the new level. If it is above Nova's installer maximum, the page says so and asks to lower it before Off is left.

### D4 Every check has a switch, on the installer path only
Owner decision of 2026-12-27; it replaces that of 2026-12-26, where only the self-test could be turned off. `InstallerCommand::SetSafetyCheck(check, bool)` covers the eight checks, boot lock and GFCI self-test included. Normal code has no such command in either direction, and the debug console still refuses them.

- Turning any of them off needs `confirm` with the name of the setting, in every state. The API checks it; the link does not need to know.
- While a check other than the self-test is off, the warning `safety_check_disabled` stays, as today.
- A check that this controller does not have is not changeable. "Already set" and the outcome compare the flag of `$GE`, not the reported state, which is null on an unknown build.
- **The over-current check reads off by either flag** (F33): 0x4000 or 0x0400. With 0x0400 alone nobody can tell, and a protection that may be off is never shown on. Both switches stay, and the sentence of each one says that the other check can go off too. The cost: on a build with two flags, with the temperature check off, the over-current check reads off although it is on, until the temperature check is on again; turning it on then answers 409, and the page says to turn the temperature check on first. Rejected: turning the other check on again by itself (`$FF T 1` would also undo what was asked); no switch on these builds (the owner keeps every option).

### D5 What the page says of each check
What it says before the check is turned off, true whether the check has just failed or not:

| Check | No longer protected |
|---|---|
| GFCI self-test | Turn it off only if the circuit has its own GFCI. Then restart the controller before the next charge |
| Diode | The charger no longer makes sure that a real vehicle is at the end of the cable |
| Ventilation | The charger also charges a vehicle that asks for a ventilated room |
| Ground | The charger may charge without an earth connection |
| Stuck relay | If the relay is stuck, the plug can be live now, even without a vehicle, and nothing in the charger can cut it. Switch the circuit off at the breaker and have the relay checked |
| Temperature | The charger no longer reduces or stops the charge when it is too hot |
| Over-current | The charger no longer stops a vehicle that draws more than allowed |
| Boot lock | After a restart, the charger may start a charge by itself, even in Off or paused, at its own maximum, until Nova takes over |

Before turning the boot lock on, it says that after a restart the charger waits for Nova before it charges.

**Restart the controller.** The page asks for it after the self-test was turned off, in every case (F8), and when a fault or a blocked start is still there after a write. The text leads to "Restart the controller" on the Firmware page (D13).

One exception: after the stuck relay check was turned off in 0x08, D13 always refuses the restart. The page then names no button, only: switch the circuit off at the breaker and have the relay checked.

### D6 Calibration, counters and display type: how each is read back
**Display type.** Its flag is in the resync (F21): same rules as a check, without a confirmation.

**Calibration.** `$GA` becomes a poll with the rules and the period of `$GF` (F22): once after each sync, never in the resync. A refusal or a missing answer thus slows no sync, leaves the value null and the setting not changeable, and is tried again at the next period.

**Counters.** `$GF` is already read this way.

After `$SA` or `$FC`, the first `$GA` or `$GF` answered after the resync decides, by the rules of the path; a value read before the write never counts. If that reading fails: 504 `outcome_unknown` at once. In the worst case, 3 s of waiting, 2 s for the write, the resync and 2 s for this reading stay below the 12 s of the path.

- `PUT {"current_calibration": {"scale": 214, "offset_ma": 0}}`.
- `PUT {"fault_counters": 0, "confirm": "fault_counters"}`: 0 is the only value accepted. Done means 0, 0 and 0. Counters that a new `$GF` shows at 0 (D12): 200, nothing sent, and the controller's energy total stays.

**No bounds on the calibration, as upstream** (owner, 2026-12-27; it replaces "half to twice the scale in force" and the refusal of a negative offset). Neither the controller nor the upstream UI checks these values (F9). Nova refuses only what the controller cannot store: both are signed 16-bit numbers, and it would cut a larger one without a word. The page fills the two fields with the values read from the controller, which are its own defaults until somebody changes them.

By F20 an older build stores a negative offset wrong, by up to tens of amperes. Nova cannot tell such a build from the others, so the value read back decides: it differs from the one asked, the request is not reported as done, and the page shows what the controller holds. An offset of 0 repairs it. A scale of 0 or less makes the controller measure 0 A.

This is a risk that is accepted, not an absence of risk. The same reading (`$GG`) feeds the energy, the over-current check (F9) and load shedding, which subtracts it from the meter of the house to find what the house uses (`load-shedding`). Each direction has its danger:
- too low, the over-current check stops the vehicle too late, or never at 0; load shedding is only too careful;
- too high, load shedding takes the house for smaller than it is and allows too much, so it no longer holds the subscription's limit. The installer maximum, the controller maximum and the breaker still do their part.

What remains: a vehicle unplugged, the value read back, and this text: "The energy, load shedding and the over-current check use this value. Check it against a clamp meter."

### D7 Thermal thresholds are not offered
`$FO` is not in the installer path (owner).

### D8 The boot lock needs no change in the link
By F12, turning it on shows no lock flag, so nothing looks like a restart. At the next start, the existing code sees the lock, handles the reboot and releases it last. What changes is the behaviour of the charger (F13): it no longer charges if Nova is stopped, and it stays locked in Off.

Turning it off is different: by F19 it ends the wait at once. While the lock is shown, it is thus accepted only in 0xFE, where the controller stays asleep until `$FE`, and only if its own delay timer (vflag 0x1000) is not set: the timer could wake it with the lock off, at its own maximum. In 0x00 a vehicle that nobody sees could charge at the controller's maximum: 409 `controller_state_unknown`, and the page says to choose Off first, which brings 0xFE. The flag stays shown, so the link treats the lock as before: vehicle unknown, `$SB` by the usual rules.

From then on, the controller starts at its own maximum (F2, bounded by D1), and charges by itself until Nova speaks. A restart that Nova did not hear is seen only by its default voltage.

### D9 The way out of a fault that a setting causes: one table
A check that fails at start blocks the controller, and the presence rule would then refuse every write, the one that turns it off included. The rule of `m3-cable-current-detection` (its D7) becomes one table:

| Setting to turn off | Its own fault state | Also in the start states |
|---|---|---|
| Cable detection | 0x0F | yes |
| GFCI self-test | 0x09 | yes |
| Stuck relay check | 0x08 | no: a restart shows 0x08 again |
| Ground check | 0x07 | yes |
| Temperature check | 0x0A | yes |
| Boot lock | none | 0xFE only (D8): Nova may be unable to release it |

The two start states are 0x00, with or without the boot lock, and 0xFE with the boot lock shown. The vehicle flag must be clear. Only turning off is accepted. The diode, ventilation and over-current checks are not in the table: unplugging ends their faults (F18). The stuck relay check needs its own state: a relay that may be closed must not be hidden while the controller shows something else. For the same reason, turning it off is refused in every state other than 0x08, 0x01 and 0xFE included, while a stuck relay was seen (D13) or the flag 0x0002 is set.

**0x0A without a vehicle is the exception.** By F31 the link is mostly down. The write in 0x0A and the restart stay allowed, but they mostly end in 409 `controller_state_unknown` or `link_not_ready`: nobody should count on them. The way out needs the boot lock on. Choose Off, switch the charger off and on at the breaker, and turn the check off while the boot lock is shown: the controller answers normally there. In Off, Nova does not release the lock.

With the boot lock off as well, Nova has no sure way out: the installer waits until the sensor reads less, or has the charger repaired. This is a known limit, and the page says to use the breaker.

**What the start states let through.** They do not tell which fault is behind them, or whether there is one:
- the installer can turn off a check that is not the cause. It is confirmed, it is what was asked, and it unblocks nothing: the real fault shows again at the next start;
- a vehicle may be plugged in without being seen. The write closes no relay. After a failed start nothing charges before a restart; after a cable fault the charge can start at once (D7 of the other change). So the page asks to unplug first;
- in 0x08 the relay may be **closed**: the plug can be live, with or without the write. After a restart with the check off, nothing reports it any more. The text of D5 says what to do;
- after a self-test failure the trip circuit may be dead (F8). The page cannot always know that the test failed, so its text is the same in all cases;
- with the boot lock off, `$FS` leaves 0xFE without a lock. The ordinary rule then accepts every setting, except turning the stuck relay check off while a stuck relay was seen or the flag 0x0002 is set, on a flag that is not a reading. The current they set applies only after a restart or once the short circuit is gone, and D1 and D2 bound it.

After a failed start, the controller must be restarted to leave the fault: the page says so (D5).

### D10 One row and one confirmation, wherever they are shown
The pages are those of `m3-settings-by-subject`. The rows and the confirmation created by the other change are reused. The names of the checks are those that Status already shows.

| Page | Rows of this change | Resource | Password |
|---|---|---|---|
| Electrical installation | maximum current, hardware maximum, service level | `installer/controller` | always |
| Safety, listed from now on | eight checks, fault counters | `installer/controller` | always |
| Energy counter | calibration | `installer/controller/calibration` | unless the page is open |
| Firmware | display type, restart of the controller | `installer/controller/display`, `installer/controller/restart` | unless the page is open |

A resource never holds settings of a page that can be open together with settings of one that cannot. So the calibration and the display type have a resource each, with the same body, the same rules and the same code as `installer/controller`, which does not hold them. The slot is one for all.

Energy counter can be opened, so its switch on Access gets a sentence once the calibration is there:
- English: "The current calibration can then be changed too. Wrong values can stop load shedding and the overcurrent check from protecting your installation."
- French: « Le calibrage du courant peut alors être modifié aussi. De mauvaises valeurs peuvent empêcher le délestage et le contrôle de surintensité de protéger votre installation. »

The commands of the last two rows are the first ones that an open page can give a grant for. Each command names its page in the `match` of `auth.rs` (D8 of `m3-settings-by-subject`).

### D11 The hardware maximum is offered only when it was never set
No command tells whether the byte was written, but by F4 a written one can hardly read 80 A. So:
- it can be changed only when `$GC` was read at level 2 with 80 A. Otherwise the value is shown without a control, and the page does not say that it was set: an 8.2 build can read 32 A unwritten. At level 1 `$GC` does not give it (F5): the value is unknown;
- the range is Nova's installer maximum to 79 A. Lower, it could never be put right; 80 A changes nothing, so it cannot be asked and the hardware maximum is never "already set": the same value asked again gets 409, as it is no longer offered. With an installer maximum of 80 A nothing is left to set, so it is not offered. Without an installer maximum: 409 `limits_not_set`. Core 1 checks the range again, as in D1;
- it needs a confirmation. The page asks for the rating of the charger's hardware, not of the circuit;
- an `$NK` means that the byte was written at 80 on purpose: 409 `command_refused`, nothing changes.

No `$SC x V` follows it: it cannot raise the current applied (F4).

### D12 What each command needs from the path
The path of the cable detection is not enough as it is. In this table, "the rule of the path" is: 0x01 or 0xFE, no vehicle, boot lock clear, or a line of D9.

| Command | State read for it | Verified heartbeat | Right after the write | Judged on |
|---|---|---|---|---|
| Checks, boot lock, `$S0` | rule of the path | no | resync | `$GE` of the resync |
| `$SC n` | rule of the path | **yes** | **`$SC x V`, confirmed (D2)**, then resync | `$GC` of the resync |
| `$SC n M` | rule of the path | no | resync | `$GC` of the resync |
| `$SL` | **only 0xFE**, boot lock clear, no vehicle flag: 0x01 and D9 do not count (D3) | **yes** | **`$SC x V`, confirmed**, then resync, no `$GG` before `$SV` | `$GE` of the resync: level and detection |
| `$SA`, `$FC` | rule of the path | no | resync, **then one more stage**: the slot stays taken once synced | first `$GA` or `$GF` answered after the resync (D6) |
| `$FR` | D13 | no | **no resync**: waits for `$AB` | `$AB` (D13) |

The heartbeat is checked twice, when the command is submitted and when it leaves.

With the cable detection on and a vehicle in B or C, `$GC` gives the rating of the cable instead of the kept maximum. If a vehicle is plugged in during the resync, the outcome of `$SC n` is then 504 `outcome_unknown`. If it is unplugged between that `$GC` and the `$GS`, the outcome can read refused although the value was kept: the next sync shows it. Accepted, it takes a plug and an unplug within the resync.

**"Already set" is judged on a new reading.** By F23 and F24 Nova could answer 200 for a check that somebody turned off on the controller's menu days ago. So Nova answers "already set" only on a reading sent for this request:
- the last reading shows another value: nothing more is read, `$GS` then the write, as today. At worst the write repeats the value in force, and the value read back decides;
- the last reading shows the value asked: the link first sends the command that reads it (`$GE`, `$GC`, `$GA` or `$GF`). It still shows it: 200, nothing written. It does not: `$GS`, then the write;
- no answer: 409 `controller_state_unknown`, nothing written.

Cost: one exchange, and only when Nova believes that nothing is to be done. It counts in the 3 s. If it gets no answer it takes its 2 s and the request is refused, so the total stays under the 12 s: 3 s before the write, 2 s for it, the resync, and 2 s for the last stage of D6. In 0x0A the usual way needs no exchange more.

Rejected: read before every write. It costs an exchange each time, and in 0x0A it would take the last chance away. The rule is the same for the cable detection: it has no menu (F23) and does not need it, but two rules would be more code.

**A command that cannot be encoded** gets an outcome of its own, "invalid" (F25). It is refused when it is submitted, before any `$GS`, and answered 422 `invalid_field`. The API checks the bounds first, so only a fault in Nova leads there; "grant expired" would hide it.

### D13 "Restart the controller"
`InstallerCommand::RestartController`, `$FR`, through `POST /installer/controller/restart` with `{}`, on the slot of the path. The page asks for a confirmation. The console keeps its own `$FR` and its rules.

The link sends `$GE`, then `$GS`, and decides in the next frame. `$GE` is read each time because the stuck relay check may have been turned off on the menu (F23). Without one of the two answers: 409 `controller_state_unknown`. The first line that fits decides:

| Read | Restart |
|---|---|
| Charging (0x03), or the relay flag 0x0040 set | refused, 409 `charge_in_progress` |
| Ventilation asked (0x04) | refused, 409 `vehicle_connected`: only unplugging ends it |
| The vehicle flag, with a fault state or with the flag 0x0002 or 0x0080 | refused, 409 `vehicle_connected` |
| 0x08, or a stuck relay seen (below) | accepted if the stuck relay check is **on** and the vehicle flag clear. Check off: 409 `stuck_relay`. Vehicle flag: 409 `vehicle_connected` |
| 0x00, 0xFE or 0xFF, stuck relay check **off** | accepted only if this run of Nova heard an `$AB` and the flag 0x0002 is clear. Otherwise 409 `stuck_relay` |
| 0x00, 0xFE or 0xFF, check on | accepted, with a vehicle or not |
| 0x01, 0x02 | accepted, with a vehicle or not |
| Any other fault, no vehicle flag | accepted. In 0x0A the request seldom gets there (D9) |
| Anything else, 0x0C and 0x0D included: the controller reserves them and Nova does not know them | 409 `controller_state_unknown` |

- **Stuck relay seen.** The plug can be live and the flags do not always show it (F27). With the check on, the controller reports it again after the restart. With the check off nothing would. `$FS` can also write 0xFE over 0x08. So the link keeps one fact: `$AB`, a `$GS` or an `$AT` reported 0x08, and since then no `$AB` reported something else and no reading showed 0x01 or 0x02. Neither a link cut nor a restart that was only inferred clears it.
- **Nova restarted since.** This fact is then lost. "Heard an `$AB`" is false too, so with the check off the three states that can hide a 0x08 are refused, until the controller restarts at the breaker. 0x01 and 0x02 come from the main loop, which a stuck relay never reaches: they stay accepted.
- **Faults.** After a failed start the restart is the only way out without the breaker (F14), so the heartbeat and a fresh target are not asked for: a restart raises no cap, and by F30 Nova's current goes first after it. With a vehicle, a restart would clear a ground fault from a distance and charge again (F28): unplug first. The flags 0x0002 and 0x0080 say it when `$FS` has written over the fault. They do not show a ground fault (0x07) found later in a charge: the restart then tests the ground again at the next charge, as ending the pause would.
- **Race.** If a charge starts in the one frame in between, the controller lowers the pilot and waits 3 s before it opens the relay (F26).
- **Boot lock off.** After any restart, a vehicle plugged in can start at the controller's own maximum until Nova speaks, as after a power cut (D8).
- **Stop at the charger's button.** Unless the boot lock reads on (it is off, unknown, or the controller has none, as on 8.2), a charge that was stopped at the button can resume after the restart: the controller forgets the stop, and Nova records none. The confirmation says so.
- **State read during the start.** The controller keeps the frames that it receives while it starts. A `$FS` sent before `$AB` would be applied after a failed start and write 0xFE over 0x07, 0x08 or 0x09. So, from `$FR` to `$AB` or to the 20 s, Nova trusts only a state whose `$GS` was sent after `$FR`, and sends no `$FS` on an older one. Every console command that is judged on the state waits in the same way, a guard that the usual poll periods never need. After the console's own `$FR` nothing is held back, as today.
- **Known limit.** With a vehicle, the boot lock off, every report of the start lost and a default voltage other than Nova's, the pause can be shown as made at the charger. The controller stays asleep, and leaving Off or resuming clears it. A restart that Nova did not ask for already does the same today. To be handled with the next change of `run_state.rs`.
- **Rate.** 60 s between two of these restarts: 409 `too_soon` with the time left. The console keeps its own spacing; the two do not count each other.
- Refused with 503 `busy` while the slot is taken, and during a firmware update, a factory reset or a restart of Nova, checked again when the frame leaves. The other way round, a restart of Nova, a firmware upload and a factory reset answer 503 `busy` while this restart waits for the start of the controller, 20 s at most: one rule for the three, and nobody stops Nova while the controller starts at its own maximum.
- **Wake without `$AB`.** With the boot lock off and `$AB` lost, the controller is read awake while Nova pauses a vehicle. Within 20 s of `$FR` this is its start, never the button: the pause holds and `$FS` is sent.

**Outcome.** `$AB` within 20 s of the frame is the success, also when it reports a failed start: the restart was done, and the fault shows in the state. By F26 the 10 s of the console are too short when checks are off. A reboot that is only inferred from the readings counts too. Otherwise: 504 `outcome_unknown`, never sent again.

This is not the end of the other commands. The reply never comes, so its timeout is no failed attempt, starts no resync and does not end the command. The link goes on with its frames. If it goes down, the wait goes on. After `$AB` the usual reboot handling runs, and reports a reboot, because it is one.

The whole request takes 23 s at most; the page waits 25 s. The slot is taken until then, so a setting asked meanwhile gets 503 `busy`.

**What the page says** when it is refused: stop the charge; unplug; wait; for `stuck_relay`, switch the circuit off at the breaker and have the relay checked; for `link_not_ready` and `controller_state_unknown`, switch the charger off and on at the breaker. While 0x08 is shown, all of them but "wait" become the `stuck_relay` sentence: a welded relay normally shows with the vehicle still plugged in, and the plug can be live.

## Failure modes

Invariants, each with a test:
- I1: `$FR` is never sent on a reading taken before the request, nor while the relay flag is set.
- I2: with the stuck relay check off, `$FR` is never sent if a stuck relay was seen, nor from 0x00, 0xFE or 0xFF if this run of Nova heard no `$AB`.
- I3: a setting is never reported as already set on a reading taken before the request.
- I4: of all the installer commands, only the restart can leave on a reading that shows a vehicle.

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
| A check on, and it fails at start | 0x07, 0x08 or 0x09, or 0xFE or 0x00 after a `$FS` or `$FE`; the installer turns it off in any of these states (D9), then restarts the controller. For the stuck relay, only in 0x08: a restart brings it back |
| Self-test fails just before a charge | 0x09 with the vehicle flag: refused. Unplugging ends the fault. If the test is then turned off, the controller must be restarted before the next charge: until then it may ignore real ground faults (F8). The page asks for it |
| The wrong check turned off in a start state | nothing is unblocked; the real fault shows at the next start, and the warning stays until the check is on again |
| Temperature check on, a sensor reads too hot | 0x0A, the link mostly down: 409. Off, the charger off and on at the breaker, and the check turned off while the boot lock is shown. Without a boot lock: no sure way from Nova (D9) |
| Temperature check turned off during a thermal reduction | the reduction stays until the controller restarts: the code that ends it is part of the check. A lower current, never a higher one |
| Nova cannot release the boot lock (heartbeat or `$SB` refused) | in 0xFE, the installer turns the lock off; the controller stays asleep until `$FE`. In 0x00: 409, Off first |
| Boot lock turned off while a vehicle is plugged in unseen | 0xFE only: no charge before `$FE`, or a press on the charger's button |
| Boot lock on, Nova stopped or heartbeat unavailable | after a restart the charger does not charge until Nova releases it |
| Boot lock on, controller restarted in Off | 0xFE with the lock shown, vehicle unknown: 409 `controller_state_unknown` until Off is left and the lock released, except to turn off a setting of the table of D9. For the service level, Off is then chosen again |
| `$FC` or `$SA` applied, reply lost | not sent again; the first `$GF` or `$GA` after the resync tells |
| This `$GF` or `$GA` refused or lost | 504 `outcome_unknown` at once; the value shown is null, or the one read before, until the next period |
| A fault counted between `$FC` and `$GF` | 409 `command_refused`; the page shows the counters |
| Power cut between the two EEPROM writes of `$SA` | new scale with the old offset: 504, and the page shows both |
| Hardware maximum set too low | cannot be undone by any tool: never below the installer maximum, and a confirmation |
| Reply to `$SC n M` lost | not sent again; the value read decides |
| A setting changed on the controller's menu since the last sync | the request reads it before it says "already set" (D12); a value shown on the page may be old until then |
| The same, in the moment between that reading and the frame | not seen; the value read back decides |
| `$FR` lost | nothing happens; 504 after 20 s, not sent again |
| `$AB` lost | the boot lock or the default voltage shows the reboot, as today; else 504 |
| Link down before `$AB` | the wait goes on; `$AB` starts the resync, as after any cut |
| Nova restarts after `$FR`, by a power cut or an update | the command and the 60 s are forgotten; the next sync reads the state, and a new restart is judged on new readings |
| Restart of Nova asked while the controller restarts | 503 `busy` |
| Restart with a vehicle plugged in, on a build with automatic service level and no CGMI | it can start at level 1, then go to level 2 at its kept maximum until the next `$GC` (5 s), as after a power cut (`J1772EvseController.cpp` l.1596). The 9.0 WiFi build does not have the automatic level |
| Client gone during the restart | the slot is free after `$AB` or 20 s |
| Second restart, or a setting, during the restart | 503 `busy`; a restart soon after it, 409 `too_soon` |
| Update or factory reset that starts before `$FR` leaves | nothing sent, 503 `busy` |
| Start that fails after `$FR` | 200; fault 0x07, 0x08 or 0x09 in the state; Nova sends no `$FS`, as today |
| A pause asked while the controller starts, and the start fails | no `$FS` on a state read before `$FR`: the fault stays shown |
| The controller's delay timer set | `$SL` and turning the boot lock off: 409 `controller_state_unknown` |
| `$GE` or `$GS` of the restart lost | nothing sent, 409 `controller_state_unknown` |
| Stuck relay check off, Nova restarted since the last `$AB` | 0x00, 0xFE and 0xFF: 409 `stuck_relay`, until the breaker |

## Risks / Trade-offs

- [A calibration that reads too high makes load shedding allow too much] → accepted (D6): the text names load shedding and asks for a clamp meter.
- [Many settings in one change] → each is a separate task and can be dropped alone.
- [Heartbeat unavailable on a controller] → the maximum and the service level cannot be changed (D2). Nova allows no charge on such a controller either.
- [An installer turns off checks that protect people] → owner decision: installer session, always, one at a time, a confirmation that names it, one sentence on the consequence, and a warning that lasts.
- [A start blocked by a check is shown as a pause (0xFE)] → Nova sends no `$FS` after a start that reports a failure, so 0x07, 0x08 or 0x09 is the usual case.
- [Size of the UI] → the reorganisation of the UI sets the budget; each row reports its size.
- [Level 1 against level 2] → the page describes them as 120 V and 208–240 V.
