## Context

The cap of the cable is done (`observe_current_range`, `limits.caps.cable`). Only the switch is missing, and the link has no path for an installer command: `Link::submit_installer` is named in comments but does not exist.

Two changes follow on the same branch. `m3-settings-by-subject` brings the pages: this setting is on Electrical installation, which always asks for the password, and `InstallerAuth::grant` then takes the command. `m3-controller-installer-tools` adds settings to this path; its D12 lists what it adds to the path itself, a new reading before "already set" included.

## Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$FF P 0\|1` sets flag 0x0040, saves it to EEPROM and applies at once | `J1772EvseController.h`, `EnablePPAutoAmpacity` |
| F2 | On 9.0 the flag is off by default. A controller built before 2026-05-29 may lack the command | source history |
| F3 | Ratings read: 13, 20, 32 and 63 A. No resistor gives fault 0x10, a short circuit fault 0x0F; the charge is refused | `AutoCurrentCapacityController.cpp`, `DoPPError` |
| F4 | The rating is read when the vehicle connects, then on a volatile `$SC` | same |
| F5 | On 8.2, detection exists only in some builds, always on; bit 0x0040 means something else there | `variant.rs` |
| F6 | The test charger runs `D9.0.0.legacy`, RAPI 6.0.0, read as generation 9. `$FF P` was not tried on it yet: the console refuses it | `GET /info`, 2026-12-26; `typed.rs` |
| F7 | A PP input read as shorted at start keeps the controller in a loop, relay open, answering RAPI. It reports 0x0F first, then what Nova's commands write over it: 0xFE after `$FS`, 0x00 after `$FE`. The pilot is not read, so the vehicle flag is not a reading. Turning the detection off ends the loop; with the boot lock off the controller can then charge at once | `main.cpp` l.2440, `DoPPError`, `Sleep`, `Enable` |
| F8 | Vehicle presence is unknown to Nova in every fault state and in 0x00. In 0x01 and 0xFE the flag 0x0100 of `$GS` tells it, but not while the boot lock (0x4000) is shown: the controller does not read the pilot before its release | `evse-core/src/charger/mod.rs`, `vehicle_presence`; `charger/energy.rs`, `take_reading` (A12) |
| F9 | `$GS` is polled every 5000 ms: a good reading is often older than 5000 ms | `link/config.rs` |
| F10 | `LinkEvent::Down` makes Nova take an `$AT FE` that follows for a stop at the charger. The controller also sends one when a vehicle is plugged in while it sleeps | `run_state.rs`, `sleep_reported_while_down` |
| F11 | The web page gives up an installer request after 15 s | `web-ui/src/lib/api.ts`, `TIMEOUT_MS` |
| F12 | Fault 0x10 comes only from a plug-in, and unplugging ends it. The same holds for 0x0F when it comes from a plug-in; the vehicle flag is then a reading | `main.cpp`, `StateTransitionReqFunc` |
| F13 | A controller restarted in Off gets `$FS` from Nova and reads 0xFE with the boot lock shown: Nova releases the lock only for a charge that may run, or a pause that only waits | `link/mod.rs`, `pick`, `boot_lock_release` |
| F14 | `reset_boot` also clears `heartbeat_available`. That closes a gate of the resolver, and a gate that closes cancels a resume in progress, which can bring back an old stop at the charger. No other gate closes during a short resync | `link/mod.rs` l.695, `constraints.rs` l.369, `charger/inputs.rs` l.68 |

## Goals / Non-Goals

**Goals:** one safe path for controller settings, with one setting in it. **Non-Goals:** a generic list of settings; the next change adds its own.

## Decisions

### D1 An installer command, in both directions
`InstallerCommand::SetCableDetection(bool)`. Turning it on is allowed to normal code today; it moves to the installer path too, so a single place writes this flag. The grant is made by the auth module when the request is accepted (10 s).

### D2 The link checks at send time, on a new reading
The conditions are checked in `pick`, where the frame leaves: a check in the API alone would leave a window for a plug-in. The link first sends a `$GS`; its answer, corrected by any later `$AT`, is the only reading that counts. An age limit would refuse good requests (F9) and accept older readings.

The write is the frame right after that answer, as `just_done` already does for `$SB`. If another frame goes first, a safety command for example, the `$GS` is sent again. The window in which a plug-in is not seen is thus one frame.

"No vehicle" is state 0x01 or 0xFE, flag 0x0100 clear **and** boot lock clear (F8). The shared rule `vehicle_presence` moves to `rapi`, on its `Snapshot`, and is not changed: the state API and the update check keep it. The installer path adds the boot lock to it. A charger paused by Nova is thus accepted; one restarted in Off is not (F13), until Off is left and the lock released.

The command waits in one slot, behind every safety command and any feature request in progress. It leaves within 3000 ms of the request or never. It is dropped when its grant expires, on a controller reboot and on a link down.

### D3 No retry, then a resync
A retry would write the EEPROM without knowing the state. The resync is already the path that reads version, flags, currents and state again, whatever the write changed. The outcome is judged on what is read back.

The resync has a third entry, beside the reboot and the link down:
- it starts as soon as the write ends (answered, refused or timed out), never back through `Synced`, so no poll comes between;
- it resets `BootState` but keeps `lock_released_seen` and `boot_reported`, as `go_down` does, so a reboot during the write is still seen;
- it keeps `heartbeat_available` as it was until `$GY` is answered (F14);
- it emits neither `Down` (F10) nor `ControllerRebooted`, but an event of its own. On it the core sets `after_cut` and not `in_cut`: a wake first read after this resync may be a reboot that nobody saw, so it does not end a pause of the user;
- a feature, energy or console request in progress ends as on a link down.

With the boot lock off, a reboot during the write is not seen. After the sync the target is applied again in full, as after any sync, so the controller does not stay at its own values.

### D4 Only without a vehicle
The rating is read at plug-in (F4). Changing the option during a session would leave a cap that is unknown or gone.

### D5 The controller is the source
Nova stores nothing, so the two can never disagree, and a replaced controller shows its own value.

### D6 One setting per request
Each setting is one EEPROM write with its own outcome. A request with several could end half applied.

### D7 A setting can be turned off in the fault that it causes
By F7 and F8 the option could block a charger with no way back from Nova. So each command names the states in which its own fault can show. Here: 0x0F, 0x00, and 0xFE while the boot lock is shown. In these, turning the detection off, and nothing else, is accepted if flag 0x0100 is clear. The relay is open in them.

The boot lock shown holds the relay only while its setting is on in `$GE`: `IsBootLocked` looks at both. This changes nothing here, since the detection is not the boot lock and the loop of F7 comes before the wait.

0x00 is accepted with or without the boot lock: with the lock off, F7 leaves the controller in 0x00 for good once Nova has sent `$FE`. 0x10 is not in the list: unplugging ends it (F12).

The flag is not a reading there (F7), and the end of the loop can start a charge, without the cable limit, until the resync ends. So the page asks to unplug before it asks for the confirmation. The next change adds the GFCI self-test and its own state to the same rule.

### D8 Shape of the resource
- `GET`: one member per setting, `{"value": ..., "changeable": ...}`. `value` is null until it was read.
- `PUT`: exactly one setting, `{"cable_detection": true}`. When a confirmation is needed, `confirm` names the setting: `{"cable_detection": false, "confirm": "cable_detection"}`.
- The values come from `controller_info`, published by core 1. The state document does not grow.
- One function tells whether a snapshot shows the value that a command asks for. It serves "already set" and the outcome.

### D9 One slot, two time limits
The request crosses the cores as the energy read does (`ENERGY_READ`, `energy_path.rs`): one slot with an id, polled by the handler. The answer comes within 12 s of the request, below F11. The slot stays taken until the link has ended the command, so an abandoned request cannot be mixed with the next one: that one gets 503 `busy`. So does a request during a factory reset, a firmware update or a restart.

The API checks all this first, but some time passes before core 1 takes the request. So core 1 checks again, when it takes it, that the 3000 ms are not over and that no factory reset, update or restart holds the charger.

Requirements of the safety review of group 2 (2026-12-27) for this glue:
- the slot carries the command, its grant and its deadline in one type defined in `api` or `evse-core`. The firmware never names `InstallerGrant`: `unsafe_policy.rs` refuses it, and that test is not relaxed;
- core 1 calls `hold_local_resume()` right before `submit_installer`, which `ENERGY_READ` does not do. It also refuses while a restart is requested or the update hold is set: the link's own hold ends after 400 s even if the upload goes on;
- core 0 checks for an upload by itself, since a foreign image may be written without an update hold;
- the 3000 ms count from the HTTP request, on the clock of core 1. The grant is taken last, after the body, the confirmation and the holds;
- nothing new waits between `poll_transmit` and the write of the frame. The outcome is taken after each send, matched by the id of the request, and only then is the slot free;
- with the link not synced, a new request gets 503 `busy` while the one before can still be answered, 12 s at most (23 s for the restart of the other change): its own resync is the usual reason. After that it gets 409 `controller_state_unknown`, even if the slot is still taken, so a controller that keeps restarting does not answer `busy` for ever.

`changeable` says that this controller has the setting, not that it can be written now: the state, the heartbeat and the installer maximum are judged when the request is made.

A firmware upload is refused with 503 `busy` while an installer command can still be answered: an image that is not Nova's has no hold on the charger. After that time the command can no longer be written, so a controller that keeps restarting does not block updates.

## Failure modes

| Failure | Result |
|---|---|
| Frame or reply lost, or a bare `$NK` (no sequence id: the controller did not read the frame) | no second write; the value read decides: 200, or 504 `outcome_unknown` if it did not change |
| Write refused (`$NK` with its sequence id) | 409 `command_refused`, value unchanged |
| Link down after the write | 504 `outcome_unknown`; the page reads the resource again when the link is back |
| No turn on the link within 3000 ms | never sent, 503 `busy` |
| Answer to the `$GS` missing | nothing written, 409 `controller_state_unknown` |
| Controller reboot before the send | dropped, 409 `controller_state_unknown` |
| Controller reboot during the write | seen in the resync by its boot lock; not seen with the lock off. In both cases the value read decides and the target is applied again in full |
| Another frame goes between the `$GS` and the write | `$GS` sent again, within the 3000 ms |
| Factory reset or update starts before core 1 takes the request | nothing sent, 503 `busy` |
| Nova restart during the request | the controller has the old or the new value; the next sync reads it |
| Client gone | the command ends by itself; the slot is free when the link has ended it |
| Second request | 503 `busy` |
| Vehicle plugged in before the send | dropped, 409 `vehicle_connected`; not seen if it is during the one frame of the write |
| Vehicle plugged in during the resync | the resync goes on; the first `$GC` after a plug-in brings the rating. No stop at the charger is recorded |
| Option on with an attached cable | fault 0x10 at each plug-in, named in the UI; the installer unplugs, which ends the fault, then turns it off |
| PP input shorted at start | 0x0F, 0xFE or 0x00 (F7); the installer unplugs, then turns the option off in this state (D7) |
| The same, a vehicle left plugged in, boot lock off | the controller can charge at the end of the loop; the target and the pause are applied again at the end of the resync |
| Controller restarted in Off, boot lock on | 0xFE with the lock shown, presence unknown: 409 `controller_state_unknown`, except to turn the detection off. The page says to leave Off and to wait until the charger is ready |

## Risks / Trade-offs

- [The option blocks a charger with an attached cable] → text before the switch, named fault, reversible.
- [Unknown build without the command] → `command_refused`, value unchanged.
- [A new write path in the safety core] → one command, one slot, random tests, two safety reviews.
