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
| F9 | `$SA` writes two 16-bit values with no check. The over-current check of 9.0 uses the calibrated current | `SetCurrentScaleFactor`, `OVERCURRENT_THRESHOLD` |
| F10 | `$FC` also zeroes the controller's energy total; it exists only since February 2026 | `rapi_proc.cpp` |
| F11 | The test charger is at level 2, detection off, monochrome display, GFCI self-test and boot lock off (`$GE` 6 2321, flags in hexadecimal). Its maximum of 24 A is the level 2 default of F3 (`$GC` 6 80 6 24) | console, 2026-12-27 |
| F12 | The boot lock (vflag 0x4000) is set only when the controller starts, and only if it is enabled then. `$FF L 1` thus changes nothing until a restart. Then the controller waits, relay open, until `$SB`: in 0x00, or in 0xFE after Nova's `$FS` | `J1772EvseController.cpp` l.1308, `main.cpp` l.2503 |
| F13 | A controller restarted in Off reads 0xFE with the lock shown (F13 of `m3-cable-current-detection`). Nova sends `$SB` only with a verified heartbeat, 30 s after the restart at the earliest, and for a charge that may run or a pause that only waits. Not in Off, nor in a pause asked by the user | `link/mod.rs`, `boot_lock_release`; `charger/mod.rs`, `pause_unlocks` |
| F14 | The self-test also runs at every start. A failure then gives state 0x09, and the controller stays there until it is restarted, relay open, still answering RAPI. It does not read the pilot, so the vehicle flag is not a reading. A failure just before a charge gives 0x09 too; the flag is then a reading, and unplugging ends the fault | `J1772EvseController.cpp` l.1090, l.1359, l.1917, `HardFault` |
| F15 | Each service level has its own kept maximum | `GetMaxCurrentCapacity` |
| F16 | A controller in state A closes its relay for a vehicle by itself, with no `$SB` or `$FE` | `J1772EvseController.cpp`, `Update` |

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

### D4 One exception, written in the type
`InstallerCommand` has `SetGfiSelfTest(bool)` and `EnableSafetyCheck(check)`. There is no value that means "turn the ground check off", so no code can send it.

### D5 Turning a check back on is offered
A check turned off by another tool would otherwise give a warning that nobody can end from Nova. The normal interface already allows it; it goes through the installer path here to keep one writer. Nova cannot undo it, and on some installations the check then finds a fault (no ground): the page says before that Nova cannot turn it off again.

### D6 Calibration: bounds relative to the value in force
The default scale depends on the board, so an absolute range would be a guess. Half to twice stops typing errors and leaves room for a real correction, in two steps if needed.

### D7 Thermal thresholds are not offered
`$FO` is not in the installer path (owner).

### D8 The boot lock needs no change in the link
By F12, turning it on shows no lock flag, so nothing looks like a restart. At the next start, the existing code sees the lock, handles the reboot and releases it last. What changes is the behaviour of the charger (F13): it no longer charges if Nova is stopped, and it stays locked in Off. The page says the first before turning it on.

### D9 The self-test can be turned off when it fails, with a confirmation
By F14 and the presence rule, a failed test would refuse every write, the one that turns it off included. State 0x09 joins the fault rule of `m3-cable-current-detection` (its D7), for `SetGfiSelfTest(false)` only, and only if the vehicle flag is clear. The write is safe without knowing the vehicle: the relay stays open until the controller is restarted.

But by F8 the trip circuit may be dead. After the restart the charger would charge without any ground-fault protection of its own. So in 0x09 the request needs `confirm: "gfci_self_test"`, and the page says that the ground-fault protection failed its test and may not work, and to turn the test off only if the circuit has its own GFCI. The command says whether it was confirmed, so the link refuses one without confirmation if the state becomes 0x09 after the check of the API. Outside 0x09 there is no confirmation and no warning (owner).

### D10 One component in the page
The settings are rows of `InstallerController.svelte`, created by the other change, with its confirmation block. The names of the checks are those that Status already shows.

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
| Self-test on, and it fails | state 0x09, named in the UI; the installer turns it off in this state, with the confirmation of D9, then restarts the controller |
| Self-test fails just before a charge | 0x09 with the vehicle flag: refused. Unplugging ends the fault, and Nova no longer knows of the failure: the test can then be turned off without the confirmation of D9 |
| Another check on, and it finds a fault | the controller refuses to charge; Nova cannot turn the check off |
| Boot lock on, Nova stopped or heartbeat unavailable | after a restart the charger does not charge until Nova releases it |
| Boot lock on, controller restarted in Off | 0xFE with the lock shown, vehicle unknown: 409 `controller_state_unknown` until Off is left and the lock released. For the service level, Off is then chosen again |
| `$FC` applied, reply lost | not sent again; the counters read tell |
| Hardware maximum set too low | cannot be undone by any tool: never below the installer maximum, and a confirmation |
| Reply to `$SC n M` lost | not sent again; the value read decides |

## Risks / Trade-offs

- [Many settings in one change] → each is a separate task and can be dropped alone.
- [Heartbeat unavailable on a controller] → the maximum and the service level cannot be changed (D2). Nova allows no charge on such a controller either.
- [Level 1 against level 2] → the page describes them as 120 V and 208–240 V.

## Open questions (owner)

These requirements stay as written until the owner decides. The design review found for each:
- **Calibration and fault counters**: neither `$GA` nor `$GF` is in the resync, so each needs its own reading after it before the answer.
- **Calibration**: several writes in a row have no overall bound, and a scale too low weakens the over-current check (F9).
- **Display type**: could go with `m4-controller-display`.
- **UI size**: 2,062 B are left for both changes; the settings above are estimated at 3,000 to 3,800 B with the cable detection.
