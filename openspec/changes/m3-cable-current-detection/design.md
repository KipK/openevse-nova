## Context

The cap of the cable is done (`observe_current_range`, `limits.caps.cable`). Only the switch is missing, and the link has no path for an installer command: `Link::submit_installer` is named in comments but does not exist.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$FF P 0\|1` sets flag 0x0040, saves it to EEPROM and applies at once | `J1772EvseController.h`, `EnablePPAutoAmpacity` |
| F2 | On 9.0 the flag is off by default. A controller built before 2026-05-29 may lack the command | source history |
| F3 | Ratings read: 13, 20, 32 and 63 A. No resistor gives fault 0x10, a short circuit fault 0x0F; the charge is refused | `AutoCurrentCapacityController.cpp`, `DoPPError` |
| F4 | The rating is read when the vehicle connects, then on a volatile `$SC` | same |
| F5 | On 8.2, detection exists only in some builds, always on; bit 0x0040 means something else there | `variant.rs` |
| F6 | The test charger runs `D9.0.0.legacy`, RAPI 6.0.0. `$FF P` was not tried on it yet. Until `m3-restart-without-button`, Nova takes this version as unknown, and the option would be refused | `GET /info`, 2026-12-26 |

## Goals / Non-Goals

**Goals:** one safe path for controller settings, with one setting in it. **Non-Goals:** a generic list of settings; the next change adds its own.

## Decisions

### D1 An installer command, in both directions
`InstallerCommand::SetCableDetection(bool)`. Turning it on is allowed to normal code today; it moves to the installer path too, so a single place writes this flag. The grant is made by the auth module when the request is accepted (10 s).

### D2 The link checks at send time
The conditions are checked in `pick`, where the frame leaves: a check in the API alone would leave a window for a plug-in. The command waits in one slot behind every safety command; it is dropped when its grant expires, on a reboot or on a link down.

### D3 No retry, then a resync
A retry would write the EEPROM without knowing the state. The resync is already the path that reads version, flags, currents and state again, whatever the write changed. Without a vehicle it costs nothing visible. The outcome is judged on what is read back.

### D4 Only without a vehicle
The rating is read at plug-in (F4). Changing the option during a session would leave a cap that is unknown or gone.

### D5 The controller is the source
Nova stores nothing, so the two can never disagree, and a replaced controller shows its own value.

### D6 One setting per request
Each setting is one EEPROM write with its own outcome. A request with several could end half applied.

## Failure modes

| Failure | Result |
|---|---|
| Reply lost | no second write; the resync tells |
| Link down after the write | 504 `outcome_unknown`; the page reads the resource again when the link is back |
| Controller reboot before the send | dropped, 409 |
| Nova restart during the request | the controller has the old or the new value; the next sync reads it |
| Vehicle plugged in before the send | dropped, 409 `vehicle_connected` |
| Vehicle plugged in during the resync | the resync goes on; the first `$GC` after a plug-in brings the rating |
| Option on with an attached cable | fault 0x10, named in the UI; the installer unplugs and turns it off |

## Risks / Trade-offs

- [The option blocks a charger with an attached cable] → text before the switch, named fault, reversible.
- [Unknown build without the command] → `command_refused`, and the page says so.
- [A new write path in the safety core] → one command, one slot, random tests, two safety reviews.
