# debug-console Specification

## Purpose

Defines the debug console: a view over the event stream, open on the local network, of Nova's firmware log and of every RAPI frame exchanged with the controller, with bounded history and explicit loss reporting, plus opt-in installer commands to the controller that can never express a forbidden command, never exceed the installer maximum, never defeat the comms-loss fallback, the minimum off time or a fault, and never take the link away from Nova's own control traffic.

## Requirements

### Requirement: Console content
Nova SHALL keep, in every image kind, an in-RAM history of at least 4 KiB of recent console lines: Nova's own log records at the configured level, records of other software components at warning level and above, every RAPI frame Nova writes to the controller and every line it receives from it (replies, `$AT`, `$AB`, junk), each line with its monotonic time in milliseconds and, for RAPI lines, its direction. The history SHALL NOT survive a restart.

#### Scenario: Polls are visible
- **WHEN** a client subscribed to the console receives lines while the link is synced
- **THEN** the lines include Nova's periodic `$GG` frames marked TX and the controller's replies marked RX, each with a time

#### Scenario: Asynchronous controller lines are visible
- **WHEN** the controller sends an `$AT` state line or an `$AB` boot line
- **THEN** the line appears in the console marked RX

### Requirement: One record, one printable line
Each console line SHALL be printable ASCII; any other byte inside a record, line breaks included, SHALL appear escaped, so that no logged value can produce an extra line or imitate a RAPI frame line.

#### Scenario: Network name with a line break
- **WHEN** Nova logs a network name that contains a carriage return, a line feed and the text `rapi: 1 TX $FF G 0`
- **THEN** the console shows one line with the control bytes escaped, and no line that a golden-capture tool would read as a TX frame

### Requirement: Console reading is open on the local network
Reading the console SHALL be a console subscription on the event stream, SHALL need no credential, like the other user-level routes, and SHALL pass the stream's Host and Origin checks at the upgrade. Subscribing SHALL write nothing to the console.

#### Scenario: Read without a token
- **WHEN** a client on the local network opens the event stream without an `Authorization` header and subscribes to the console
- **THEN** it receives console messages with console lines

#### Scenario: Foreign origin
- **WHEN** a browser page under a host name that is not allowed opens the event stream to subscribe to the console
- **THEN** the upgrade is refused with 403 `origin_rejected` and no console line is sent

### Requirement: Console messages follow a cursor
A console subscription MAY give a cursor and the boot identifier of an earlier console message; a new subscription SHALL replace the session's cursor. Each console message SHALL hold whole lines written after the session's cursor, starting and ending on line boundaries, within the stream's frame bound (at most 1,988 bytes of escaped text), with the cursor to use next and the identifier of the current boot.

#### Scenario: Reading on from a cursor
- **WHEN** a client subscribes again after a reconnect with the cursor and boot identifier of its last console message
- **THEN** the first message holds only lines written since that message, within the frame bound

### Requirement: Console restarts and losses are reported
A subscription without a cursor, or with a boot identifier other than the current one, SHALL start at the oldest line held and its first message SHALL say that the history restarted. Lines overwritten before the client was sent them SHALL be reported as a dropped byte count, never silently skipped.

#### Scenario: Replay on subscription
- **WHEN** a client subscribes to the console without a cursor
- **THEN** the first message starts at the oldest line held, says the history restarted, and gives a cursor that returns only newer lines in the next message

#### Scenario: Client too slow
- **WHEN** more than the history size is logged between two console messages of a client
- **THEN** the next message reports the number of dropped bytes and continues from the oldest line still held

#### Scenario: Nova restarted between two connections
- **WHEN** a client subscribes with the boot identifier of a previous boot
- **THEN** the first message starts at the oldest line of the current boot and says the history restarted

### Requirement: Console readers never slow control
Writing a line into the console history SHALL never wait for a subscriber. A subscriber that is slow, stalled or gone SHALL hold nothing beyond its stream slot, and concurrent subscribers SHALL not change the RAPI polling or heartbeat schedule. When the control and network tasks share one processor core, the control task SHALL run at a higher priority than the network tasks.

#### Scenario: Reader stops reading
- **WHEN** a subscribed client stops reading in the middle of a log burst
- **THEN** RAPI polling and heartbeat pulses keep their schedule and the burst overwrites the oldest lines

#### Scenario: Four subscribers during a charge
- **WHEN** four clients are subscribed to the console, the stream's client limit, and read as fast as they can during a charge
- **THEN** RAPI polling and heartbeat pulses keep their schedule

### Requirement: Console messages never delay the charger state
A state message due on the event stream SHALL wait for at most one console message. Nova SHALL send at most one console message per 500 ms to each client, and only when the console history holds lines past that client's cursor.

#### Scenario: State due while a console message is sent
- **WHEN** a state message falls due on a subscribed session while a console message is being written
- **THEN** the state is written right after that one console message, before any further console message

#### Scenario: Console message rate
- **WHEN** a log burst fills the history while a client is subscribed
- **THEN** the client is sent at most one console message per 500 ms

### Requirement: Console never reveals secrets
The console SHALL never contain an installer PIN (first claim, login, change or confirmation), a session token or any part of one, any request body or `Authorization` header, a Wi-Fi passphrase or the access-point password, nor text typed into a refused console command other than its command code. Network names, MAC addresses, IP addresses, the hostname, versions, RAPI values and accepted LCD texts MAY appear.

#### Scenario: Secrets entered while the console is read
- **WHEN** an installer claims, logs in, changes the PIN, stores a Wi-Fi passphrase and an AP password, while the console is being read
- **THEN** none of the PIN values, the token, the passphrase or the AP password appears in any console message

#### Scenario: Text typed into the command box
- **WHEN** an installer sends `123456 hello` as a console command
- **THEN** the command is refused and the console shows the refusal without the typed text

### Requirement: Controller command option
The installer setting `rapi_console` SHALL be runtime only and never stored, off after every restart whatever its cause (power cycle, requested restart, panic, watchdog, update), and changed only with an installer session. Every change SHALL be logged in the console. While it is off, every console command SHALL be refused with 409 `console_disabled` before anything reaches the link.

#### Scenario: Command refused when the option is off
- **WHEN** an installer sends the console command `$GE` while `rapi_console` is off
- **THEN** the answer is 409 `console_disabled` and no `$GE` frame from the console is written to the controller

#### Scenario: Option off again after a restart
- **WHEN** an installer turns `rapi_console` on and Nova restarts
- **THEN** `rapi_console` reads off and console commands are refused until it is turned on again

#### Scenario: Option needs a session
- **WHEN** a client without an installer session tries to turn `rapi_console` on
- **THEN** the answer is 401 and the option stays off

### Requirement: Command option ends with the installer's access
`rapi_console` SHALL be cleared when a factory reset is accepted, when the PIN changes, and when no installer session is live any more, before any new session can find it on.

#### Scenario: Option cleared with the last session
- **WHEN** an installer turns `rapi_console` on, then logs out (or the session expires), and an installer logs in again
- **THEN** `rapi_console` reads off, and the console shows both changes

#### Scenario: Option cleared by a PIN change
- **WHEN** an installer turns `rapi_console` on and the PIN is changed
- **THEN** `rapi_console` reads off

### Requirement: Console commands need an installer session
Sending a console command SHALL require an installer session, whatever the state of `rapi_console`.

#### Scenario: Command without a session
- **WHEN** a client without an installer session sends `$GE` while `rapi_console` is on
- **THEN** the answer is 401 and nothing is written to the controller

### Requirement: Console commands are typed
The console SHALL accept only the allowed commands, written with or without the leading `$`, tokens separated by single spaces, without sequence id or checksum, at most 32 bytes, and SHALL send them exactly as typed apart from case and the leading `$`. Everything else SHALL be refused with 422 `command_refused` and SHALL never be written to the controller.

#### Scenario: Allow-listed read accepted
- **WHEN** an installer sends `ge` with `rapi_console` on
- **THEN** it is accepted as the read `$GE`

#### Scenario: Any input is safe
- **WHEN** arbitrary bytes are sent as a console command
- **THEN** the answer is either an accepted listed command or a refusal, and the only frames ever written for console commands are listed commands

#### Scenario: Smuggled frame refused
- **WHEN** an installer sends `$GE :01^2B`, `$GE` followed by a carriage return and another command, or `$FP 0 0 a  b`
- **THEN** the answer is 422 `command_refused` with reason `invalid`

### Requirement: Allowed console commands
The allowed console commands SHALL be exactly: the controller reads `$G0 $G3 $G4 $G5 $GA $GC $GD $GE $GF $GG $GH $GI $GM $GO $GP $GR $GS $GT $GU $GV $GY $GZ` without arguments, `$SC <amps> V`, `$FS`, `$FE`, `$FD`, `$FR`, `$FP <x> <y> <text>` (a text of at most 6 words) and `$FB <colour>`.

#### Scenario: Volatile current only
- **WHEN** an installer sends `$SC 16 V` with `rapi_console` on and every guard met
- **THEN** it is sent as `$SC 16 V`, and `$SC 16` is never sent in its place

### Requirement: Console refusal reasons
A command refused for what it is SHALL be answered 422 `command_refused` with one reason: `forbidden` for a command that weakens a controller safety check or limit or writes its hardware or EEPROM limits; `managed` for a command the link owns; `unmanaged` for a setting Nova does not manage or that makes the controller stop or start on its own; `unsupported` for any other command; `invalid` for malformed input.

#### Scenario: Forbidden commands
- **WHEN** an installer sends `$SC 32`, `$SC 32 M`, `$FF` with any of `D F G R T V O Z P L` and 0, `$FF E 1`, `$Z0`, `$SK`, `$FC`, `$SY 165`, `$FO 60`, `$SA 220 0`, `$S2 1`, `$SL 2` or `$SR 1 0`
- **THEN** each is refused with reason `forbidden`, and `$SC 32` carries the hint to use `$SC 32 V`

#### Scenario: Forbidden command refused even when enabled
- **WHEN** an installer sends `$FF G 0` with `rapi_console` on
- **THEN** the answer is 422 `command_refused` with reason `forbidden`, and no `$FF` frame is written to the controller

#### Scenario: Link-owned commands
- **WHEN** an installer sends `$SY`, `$SY 30 6`, `$SV 230000`, `$SB`, `$FF B 0`, `$FF G 1` or `$F1`
- **THEN** each is refused with reason `managed`, and the heartbeat Nova configured is unchanged

#### Scenario: Unmanaged settings
- **WHEN** an installer sends `$S0 1`, `$S1 26 1 1 0 0 0`, `$S3 4`, `$S4 1`, `$S5 1`, `$SH 10`, `$SK 0`, `$SM 1 0` or `$ST 22 0 6 0`
- **THEN** each is refused with reason `unmanaged`

### Requirement: Console state guards are checked when sent
Every state condition on a console command SHALL hold both when the command is accepted and when the link is about to send it; a command whose condition no longer holds at that moment SHALL NOT be sent and SHALL be answered as refused with that reason. State refusals SHALL be answered 409 `command_refused`, except `above_installer_max` (422).

#### Scenario: Charge starts while a restart waits
- **WHEN** an installer sends `$FR` while idle, and the vehicle starts charging before the link has a free slot for it
- **THEN** no `$FR` frame is written and the answer is 409 `command_refused` with reason `charging`

### Requirement: Console state conditions use a reading taken when picked
A condition on the controller state (`$FS`, `$FE`, `$FD`, `$FR`, and `$SC` under a target other than run) SHALL be judged, when the link is about to send the command, only on a state reading received after the link picked the command, for which the link SHALL read the state once; until such a reading arrives the command waits, and it ends expired at its send deadline.

#### Scenario: Run-state command reads the state when picked
- **WHEN** the controller was read idle less than 5 s ago, the vehicle then starts charging without the controller reporting it, and an installer sends `$FD`
- **THEN** Nova reads the controller state before the `$FD` would be written, no `$FD` is written, and the answer is 409 `command_refused` with reason `charging`

### Requirement: Console sets respect the comms-loss fallback
Every console set (`$SC`, `$FS`, `$FE`, `$FD`, `$FR`) SHALL be refused with reason `stale` while Nova's target is not fresh or heartbeat pulses are not allowed, so that the controller's 6 A comms-loss fallback is never lifted from the console.

#### Scenario: Stale target
- **WHEN** the control task stops refreshing the target, the link stops pulsing, and an installer sends `$SC 32 V`
- **THEN** the answer is 409 `command_refused` with reason `stale` and no `$SC 32 V` is written

### Requirement: Console current stays under the installer maximum
A console `$SC <amps> V` SHALL be refused with reason `above_installer_max` when the amps exceed the installer maximum in force, or the cable (PP) rating when the charger has one and it is lower (a rating no longer fresh counts at its safe value, never ignored), and a console `$FE` SHALL be refused the same way while that ceiling is below 6 A.

#### Scenario: Current above the installer maximum
- **WHEN** the installer maximum in force is 16 A and an installer sends `$SC 32 V`
- **THEN** the answer is 422 `command_refused` with reason `above_installer_max` and no `$SC` frame from the console is written

#### Scenario: Unit not commissioned
- **WHEN** no installer maximum is set and an installer sends `$FE` or `$SC 6 V`
- **THEN** each is refused with reason `above_installer_max`

#### Scenario: Current above the cable rating
- **WHEN** the installer maximum in force is 32 A, the vehicle charges through a 20 A cable, and an installer sends `$SC 24 V`
- **THEN** the answer is 422 `command_refused` with reason `above_installer_max` and no `$SC` frame from the console is written, while `$SC 20 V` is accepted

### Requirement: Console run-state commands are bounded
Console `$FS`, `$FE`, `$FD` and `$FR` SHALL be refused with reason `fault` while the controller reports a fault state, and with reason `too_soon` and the remaining seconds within 60 s of the previous console command of that group that was sent. Every console set SHALL be refused with 503 `busy` while a factory reset holds its latch.

#### Scenario: Relay cycling from the console
- **WHEN** an installer sends `$FE`, then `$FS` 10 s after the `$FE` was sent
- **THEN** the `$FS` is refused with reason `too_soon` and about 50 remaining seconds, and only one console run-state frame is written within the 60 s

#### Scenario: Set during a factory reset
- **WHEN** a factory reset is pausing the charger and an installer sends `$FE`
- **THEN** the answer is 503 `busy` and no `$FE` frame from the console is written

#### Scenario: Fault not cleared from the console
- **WHEN** the controller reports a ground fault and an installer sends `$FS`, `$FD` or `$FE`
- **THEN** each is refused with reason `fault` and no frame from the console is written

### Requirement: Console resume and disable guards
A console `$FE` SHALL be refused with reason `too_soon` and the remaining seconds while the charger's minimum off time runs, and with reason `capacity_mismatch` unless the controller's current setting, read within the last 5 s, is at most both the current Nova last applied and every current cap in force. A console `$FD` SHALL be refused with reason `charging` while a vehicle charges.

#### Scenario: Minimum off time kept
- **WHEN** the user paused 10 s ago and an installer sends `$FE`
- **THEN** the answer is 409 `command_refused` with reason `too_soon` and about 20 remaining seconds, and no `$FE` is written

#### Scenario: Raised current then resume under a pause
- **WHEN** the charge is paused with 16 A last applied, and an installer sends `$SC 32 V`, then `$FE` 60 s later
- **THEN** the `$SC` is refused with reason `above_installer_max` and nothing is written, and the `$FE` closes the relay at 16 A

#### Scenario: Controller raised its own current during a pause
- **WHEN** the charge is paused with 10 A last applied under a 32 A cap, the controller raises its own current to 20 A, and 60 s later an installer sends `$FE`
- **THEN** the `$FE` is refused with reason `capacity_mismatch` and the relay stays open

#### Scenario: Installer maximum lowered during a pause
- **WHEN** Nova applied 32 A, the user pauses, the installer lowers the maximum to 16 A, and 60 s later an installer sends `$FE`
- **THEN** Nova lowers the controller to 16 A during the pause (rapi-link "A pause applies a lowered cap"), and the `$FE` closes the relay at 16 A at most

#### Scenario: Other cap lowered during a pause
- **WHEN** Nova applied 32 A, the user pauses, another cap (the user's permanent limit; load shedding once it exists) drops to 10 A, and 60 s later an installer sends `$FE`
- **THEN** Nova lowers the controller to 10 A during the pause, and the `$FE` closes the relay at 10 A at most

#### Scenario: Disable refused while charging
- **WHEN** a vehicle is charging and an installer sends `$FD`
- **THEN** the answer is 409 `command_refused` with reason `charging` and no `$FD` is written

### Requirement: Console resume under a pause is read back
After a console `$FE` ends while Nova's target is a pause, Off or a closed gate, Nova SHALL read the controller state as its next frame, without waiting for the controller to report it. Under such a target a state reading of unknown (0x00, the controller leaving sleep) SHALL count as not asleep: Nova SHALL read the state again once the unknown state has lasted 1000 ms, and pause the controller if it still is not asleep.

#### Scenario: Pause read as unknown is enforced
- **WHEN** the charge is paused, the controller wakes without reporting it, and Nova's next state reading shows the unknown state
- **THEN** Nova reads the state again 1000 ms later and sends `$FS`, and the controller sleeps again

### Requirement: Console current under a pause needs a confirmed sleep
Under a pause, Off or a closed gate, a console `$SC` SHALL be refused with reason `above_installer_max` above the lowest of the console ceiling, the current Nova last applied (the capacity read when Nova's is unknown) and the effective cap in force, and SHALL be written only on a state reading received after the link picked it that shows the controller sleeping or disabled; unknown, any other state and older readings keep it waiting, and it ends expired at its send deadline.

#### Scenario: Console current above Nova's under a pause
- **WHEN** the charge is paused with 16 A last applied under a 16 A cap and an installer sends `$SC 24 V`, again after the cap rises to 32 A, then the cap drops to 12 A and, before Nova has lowered the controller, the installer sends `$SC 16 V`
- **THEN** all three are refused with reason `above_installer_max` (Nova's 16 A bounds the first two, the 12 A cap the third) and nothing is written, while `$SC 8 V` is written on a confirmed sleep

#### Scenario: Console current after a console resume under a pause
- **WHEN** the charge is paused with 16 A last applied, an installer sends `$FE` and, 1 s after it was answered, `$SC 10 V`, whether or not the controller reports its state changes by itself
- **THEN** Nova reads the controller state right after the `$FE` (unknown), reads it again and pauses it, the console `$SC` is written only after a reading taken after its pick shows the controller sleeping, and the relay never closes at more than 16 A

#### Scenario: Console current while a pause is not applied yet
- **WHEN** the vehicle charges at 16 A, the target turns to a pause whose `$FS` gets no answer or whose state read fails, and an installer sends `$SC 24 V`, then `$SC 10 V`
- **THEN** the `$SC 24 V` is refused with reason `above_installer_max`, the `$SC 10 V` is not written while the controller charges, and the controller never charges above 16 A

#### Scenario: Console current on an unknown state waits
- **WHEN** the charge is paused, the controller then shows the unknown state, and an installer sends `$SC 10 V`
- **THEN** no console `$SC` is written while the controller shows the unknown state, Nova pauses the controller again, and the request ends expired if no reading shows the sleep before its send deadline

### Requirement: Console current of unknown outcome
When a console `$SC` gets no reply, a reply without a value, or a reply that a newer capacity reading supersedes, Nova SHALL read the controller's current setting at once and SHALL count its own current as not applied, so that Nova sends its own current again before any resume or boot-lock release.

#### Scenario: Lost current reply before a resume
- **WHEN** the charge is paused, a console `$SC 24 V` reaches the controller but its reply is lost, Nova's current read fails, and the user resumes at 16 A
- **THEN** Nova sends `$SC 16 V` before its `$FE`, and the relay never closes at 24 A

### Requirement: Controller restart only without a charge
A console `$FR` SHALL be refused with reason `charging` when the latest controller state reading, refreshed first if it is older than the status poll period plus the reply timeout, shows state C or D or a closed relay. An accepted `$FR` SHALL be followed by Nova's controller-reboot handling: the target in force re-sent, a resync, and the boot lock released last. Its outcome SHALL be `ok` when the controller's boot line arrives within 10 s, `unconfirmed` otherwise.

#### Scenario: Restart refused while charging
- **WHEN** a vehicle is charging and an installer sends `$FR`
- **THEN** the answer is 409 `command_refused` with reason `charging` and no `$FR` frame is written

#### Scenario: Restart while idle
- **WHEN** no vehicle is charging and an installer sends `$FR`
- **THEN** the controller reboots, Nova re-sends its target, resyncs and releases the boot lock last, and the sender gets outcome `ok`, or `unconfirmed` if the boot line came after 10 s

### Requirement: Console commands share the link
An accepted console command SHALL be sent through Nova's single RAPI link with the link's own sequence id and checksum, only while the link is synced, only when no link work is due, one console exchange at a time, at least 1000 ms after the previous console exchange ended, once and without retry. While the link is not synced the command SHALL be refused with 409 `link_not_ready`; while another console command is pending, with 503 `busy`.

#### Scenario: Link down
- **WHEN** an installer sends `$GV` while the link is down
- **THEN** the answer is 409 `link_not_ready` and only the link's own probes are written

#### Scenario: Console flood does not starve the link
- **WHEN** an installer sends console reads back to back for 60 s during a charge
- **THEN** at most one console exchange per second is written, heartbeat pulses keep their interval, and a user limit decrease is written after at most one console exchange more than without the flood

### Requirement: Console command outcome
The sender SHALL receive the outcome of its own command, never another's: `ok` or `nk` with the reply text, `unconfirmed` (no matching reply in time, or a bare `$NK`), `link_lost` (controller reboot or link down before an answer), or `expired` (not sent within 3000 ms). A command SHALL never be sent after its sender was answered 504. The reply text SHALL be printable ASCII with other bytes escaped. A console reply SHALL never change Nova's target or run decisions.

#### Scenario: Read answered
- **WHEN** an installer sends `$GE` with `rapi_console` on and the link synced
- **THEN** the answer is 200 with outcome `ok` and the controller's reply text, and the console shows the request with its source and the `$GE` frame marked TX

#### Scenario: Controller reboots during a console read
- **WHEN** the controller sends `$AB` while a console read is pending
- **THEN** the sender gets `link_lost` or `unconfirmed`, and the link's re-send and resync run as without the console

#### Scenario: Stalled control task
- **WHEN** the control task stalls for 8 s right after a console command was accepted
- **THEN** the sender gets 504 `outcome_unknown` only after the send deadline and reply bound passed, and the command is never written after that answer

### Requirement: Nova's re-apply is visible
For every accepted console set, the answer and the console SHALL state what Nova does next (restores its state, keeps the change, or does not undo it), and when Nova sends a frame that undoes the change, the console SHALL show that frame tagged with the console request number.

#### Scenario: Current restored
- **WHEN** Nova's target is 16 A, the installer maximum 32 A, and an installer sends `$SC 24 V`
- **THEN** the answer says Nova restores its state, and within 2000 ms of the reply the console shows `$SC 16 V` sent by Nova, tagged as the re-apply of that request, whether or not the controller sent `$AT`

#### Scenario: Resume against a pause
- **WHEN** the user paused the charge more than 30 s ago (and more than 60 s after the previous console run-state frame) and an installer sends `$FE`
- **THEN** the answer says Nova restores its state, and Nova sends `$FS` within 2000 ms of seeing the controller active, tagged as the re-apply

#### Scenario: Sleep on a wake target is kept
- **WHEN** Nova runs the charge after a resume and an installer sends `$FS`
- **THEN** the answer says Nova keeps it, Nova sends no `$FE`, and the status reads paused externally until a user resume

#### Scenario: Disable is not undone
- **WHEN** no vehicle is charging and an installer sends `$FD`
- **THEN** the answer says Nova does not undo it, Nova sends nothing to the disabled controller, and a console `$FE` 60 s later enables it again

### Requirement: Console requests are traceable
Every console command, accepted or refused, SHALL appear in the console with its source (the installer console), its request number, and either the frame sequence id it was sent with or its refusal reason.

#### Scenario: Request and frame linked
- **WHEN** an accepted console command is sent
- **THEN** the console shows a line naming the console as source with the request number and sequence id, followed by the TX frame with that sequence id

### Requirement: Console run-state commands are refused during a firmware update hold
While the firmware update gate is closed within its bound, a console `$FE`, `$FD` or `$FR` SHALL be refused with 409 `command_refused` and reason `firmware_update`, both when it is accepted and when the link is about to send it, and no such frame SHALL be written. Console reads, `$FS` and `$SC <amps> V` SHALL keep their own rules.

#### Scenario: Console resume during an update hold
- **WHEN** a held Nova upload is in progress, the console option is on, and an installer sends `$FE`
- **THEN** the answer is 409 `command_refused` with reason `firmware_update`, and no `$FE` frame is written

#### Scenario: Console restart and disable during an update hold
- **WHEN** a held Nova upload is in progress, the console option is on, and an installer sends `$FR`, then `$FD`
- **THEN** each is answered 409 `command_refused` with reason `firmware_update`, and neither frame is written

#### Scenario: Update hold raised while a console resume waits
- **WHEN** an installer's console `$FE` was accepted and waits for the link, and an update hold is raised before the link picks it
- **THEN** no `$FE` frame is written and the answer is 409 `command_refused` with reason `firmware_update`

### Requirement: The console cannot grant access
While the RFID gate is closed Nova SHALL refuse a console `$FE` at submission and again before transmission with 409 `command_refused` and reason `rfid`. A console command SHALL never count as a remote Resume.

#### Scenario: Diagnostic wake
- **WHEN** remote start is enabled and an installer asks the console to wake a car without permission
- **THEN** the request is refused and no wake is sent

#### Scenario: Revoked before transmission
- **WHEN** the gate closes while a console wake waits behind a poll
- **THEN** the wake is refused before it leaves the link
