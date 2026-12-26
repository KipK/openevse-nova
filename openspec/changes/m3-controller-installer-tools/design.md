## Context

The path (grant, one slot, checks at send time, one write, resync, answer from the value read back) comes from `m3-cable-current-detection`. This change only adds settings to it.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$SC n` keeps n in EEPROM **and applies n at once**, bounded by the hardware maximum (24 A at level 1) | `SetCurrentCapacity` |
| F2 | After a restart the controller applies its kept maximum until Nova's first `$SC n V` | `rapi-link` |
| F3 | 9.0 is built with a default maximum of 24 A at level 2; level 1 is limited to 24 A too | `platformio.ini`, `open_evse.h` |
| F4 | `$SC n M` writes only if the byte was never written, else `$NK`. Unwritten, it reads 80 A | `SetMaxHwCurrentCapacity`, `J1772EvseController.cpp` l.1313 |
| F5 | At level 1, `$GC` gives 24 A in place of the hardware maximum | `rapi_proc.cpp`, get `C` |
| F6 | `$SL 1\|2` ends the automatic detection, resets the voltage to 120 or 240 V and the current to the kept maximum | `SetSvcLevel` |
| F7 | Automatic detection is made for split-phase grids | comment in `open_evse.h` |
| F8 | `$FF F 0` skips the test before the relay closes; the trip circuit stays active | `J1772EvseController.cpp` |
| F9 | `$SA` writes two 16-bit values with no check. The over-current check of 9.0 uses the calibrated current | `SetCurrentScaleFactor`, `OVERCURRENT_THRESHOLD` |
| F10 | `$FC` also zeroes the controller's energy total; it exists only since February 2026 | `rapi_proc.cpp` |
| F11 | The test charger reads a maximum of 24 A since its move to 9.0. F3 gives two possible causes: level 1, or the default of level 2 | `GET /state`, 2026-12-26 |

## Goals / Non-Goals

**Goals:** the settings of the proposal. **Non-Goals:** changing them during a charge; copying them into Nova.

## Decisions

### D1 The controller maximum stays under Nova's installer maximum
By F2 it is the current of a controller that restarts alone. Above the circuit's rating, a vehicle could draw it for the time Nova needs to speak. Lowering Nova's installer maximum later does not lower the controller's: the page then says so.

### D2 `$SC n` is followed by the target at once
F1 leaves the pilot at n. Without a vehicle nothing is drawn, and the resync sends the target. If a vehicle comes in between, the existing order applies: `$SC` before `$SB` and `$FE`.

### D3 The service level goes through the resync
F6 puts the voltage back to a default, which is how Nova detects a lost reboot. The installer path arms no detection between its write and the `$SV` of the resync. A `$AB` still counts as a reboot.

### D4 One exception, written in the type
`InstallerCommand` has `SetGfiSelfTest(bool)` and `EnableSafetyCheck(check)`. There is no value that means "turn the ground check off", so no code can send it.

### D5 Turning a check back on is offered
A check turned off by another tool would otherwise give a warning that nobody can end from Nova. The normal interface already allows it; it goes through the installer path here to keep one writer.

### D6 Calibration: bounds relative to the value in force
The default scale depends on the board, so an absolute range would be a guess. Half to twice stops typing errors and leaves room for a real correction, in two steps if needed.

### D7 Thermal thresholds are not offered
`$FO` is not in the installer path (owner).

## Failure modes

The table of `m3-cable-current-detection` applies. In addition:

| Failure | Result |
|---|---|
| Link lost right after `$SC n` | the controller falls back to 6 A by its heartbeat supervision |
| Controller restart right after `$SC n` | n is its start value: bounded by D1 |
| `$SL` answered, `$SV` lost | the link's retry; Nova's energy uses its own voltage |
| `$FC` applied, reply lost | not sent again; the counters read tell |
| Hardware maximum set too low | cannot be undone by any tool: confirmation, and the value is shown before |

## Risks / Trade-offs

- [Many settings in one change] → each is a separate task and can be dropped alone.
- [Heartbeat unavailable on a controller] → the first row does not hold; D1 is then the only bound. To settle in the safety review.
- [Level 1 against level 2] → the page describes them as 120 V and 208–240 V.
