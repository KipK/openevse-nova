# rfid-access Specification

## Purpose

Let a household restrict charging with local badges even when the network is down, and choose whether network clients may start without a badge.

## Requirements

### Requirement: A badge starts charging without a network
With access required and no grant, a known badge SHALL request a start for the connected vehicle or the next one seen within 60 s. A successful tap SHALL grant permission and start or resume according to the selected mode without any other action. No network SHALL be needed. Free access or an unknown badge SHALL make charging taps ineffective. So SHALL a stale or lost controller link, but for a stop.

#### Scenario: Before plug-in
- **WHEN** a known badge is presented without Wi-Fi and the car is seen 59 s later
- **THEN** the grant lasts through the wait for the next slot

#### Scenario: Too late
- **WHEN** the first connection is seen 60 s after the tap
- **THEN** the grant has expired and the car needs a new tap

#### Scenario: After plug-in
- **WHEN** an unknown badge and then a known one are presented after plug-in during a user pause
- **THEN** only the second opens the RFID gate and resumes without an app or another tap

### Requirement: A badge controls the current charge
The granting badge, or any known badge for a remote grant, SHALL stop a running charge or cancel a pending start, including a wait for sun or schedule. A stop SHALL revoke permission and end Boost. If already stopped by a user pause or reached limit, the eligible badge SHALL request a restart instead and become the granting badge on acceptance, once the controller is read asleep. Other badges SHALL have no effect. A stop SHALL never be refused, also without a controller link.

#### Scenario: Start, stop and restart offline
- **WHEN** a driver in Normal with a connected car and no network presents the same known badge three times, removing it between taps, with enough time for each start
- **THEN** the first starts charging, the second requests sleep and closes access, and the third starts again without unplugging or using a screen

#### Scenario: Stop a remote charge locally
- **WHEN** an accepted network Resume started charging without a badge and a known badge is presented
- **THEN** the charge stops and another start needs new permission

#### Scenario: Start when the selected mode permits
- **WHEN** a connected car is waiting for sun in Solar or for a slot in Scheduled and the driver presents a known badge to start
- **THEN** Nova keeps the mode, starts no Boost and charges automatically when the mode and protections allow it, with no second tap

#### Scenario: Cancel a scheduled start
- **WHEN** a driver taps again while waiting for the next slot
- **THEN** permission ends and that slot starts nothing

#### Scenario: Resume after someone paused
- **WHEN** a user pauses a badge-started charge over HTTP and the same badge is then presented
- **THEN** the driver can resume with that tap alone

#### Scenario: Stop during a link cut
- **WHEN** the granting badge is presented while the controller link is down during a charge
- **THEN** permission ends at once and the charge is paused when the link returns

#### Scenario: Tap before the pause is answered
- **WHEN** the granting badge is presented while a pause or a reached limit has asked for sleep but the controller still charges
- **THEN** the tap is a stop and nothing restarts

#### Scenario: Stop while a protection holds
- **WHEN** the granting badge is presented while load shedding or a fault holds the authorized charge
- **THEN** permission ends and nothing starts when the protection clears

#### Scenario: Different badges
- **WHEN** A grants access, B is also known, then B and an unknown badge are presented
- **THEN** A still owns the grant and presenting A again requests a pause

### Requirement: Permission ends with the connection
Nova SHALL forget permission on confirmed unplug, granting badge removal, controller reboot or any Nova restart. A cut of the controller link or a stale state SHALL keep it, and the unplug rule SHALL decide again from fresh readings. No restored meter, setting or pause hand-over SHALL grant access. Changing the required setting SHALL clear permission. Turning off remote start SHALL revoke a remote grant.

#### Scenario: Two vehicles
- **WHEN** the existing session rule confirms unplug during a scheduled wait and another car arrives
- **THEN** the new car waits for permission even in a slot

#### Scenario: Update or power cut
- **WHEN** Nova starts after an update, power cut or reset with a grant previously active
- **THEN** its first target with RFID required is pause even with a valid hand-over

#### Scenario: Short link cut
- **WHEN** the link drops during a badge-started charge and returns with the car still connected and no controller reboot
- **THEN** the permission is kept and no new tap is needed

#### Scenario: Unplugged during a link cut
- **WHEN** the link returns and fresh readings confirm that the car left
- **THEN** permission ends and the next car needs its own

#### Scenario: Controller restarted
- **WHEN** the controller reboots during a badge-started charge, seen at once or after a link cut
- **THEN** permission ends and a new tap is needed

#### Scenario: Pause and Resume in the app
- **WHEN** remote start is off and a user pauses a badge-started charge in the app, then resumes it with the car still connected
- **THEN** the charge resumes on the permission already given

### Requirement: Only an explicit remote Resume may substitute for a badge
Remote start SHALL default off. When enabled with access required, only an accepted HTTP Resume or non-retained MQTT charge_enabled ON with commands enabled SHALL grant access without a badge, for a vehicle already seen connected with fresh data and a working reader. Refusal SHALL change nothing. A remote grant SHALL also allow local badge control for this connection.

#### Scenario: Default policy
- **WHEN** an unbadged car waits in Normal and Resume arrives from the web, MQTT or Home Assistant
- **THEN** each is refused with the RFID gate closed, even for an installer

#### Scenario: Network permission
- **WHEN** the option is on, a car is connected and a LAN client without a token resumes or Home Assistant sends an allowed ON
- **THEN** if otherwise permitted the command grants access and resumes, and after unplug another car needs its own permission

#### Scenario: No advance remote grant
- **WHEN** presence is absent, stale or hidden by the boot lock, or a retained ON arrives
- **THEN** no grant is made or saved for later

#### Scenario: Option withdrawn
- **WHEN** the installer disables remote start while a remote grant is active and leaves badges required
- **THEN** the charge is paused until a known badge is presented

#### Scenario: Local attempt
- **WHEN** remote start is enabled and a vehicle is plugged in, the mode changes from Off, a slot opens, the front button is pressed or Boost is requested without permission
- **THEN** none grants access and Boost cannot start

### Requirement: A named badge is added by presenting it
After the installer gives a valid unused name, Nova SHALL wait 60 s for a badge and store the first new one under that name at once. Taps during the wait SHALL never operate the charger. A known badge SHALL end the wait as already known. Cancellation, reader failure, expiry or restart SHALL end it with nothing stored, and so SHALL a 4-byte number starting with 0x08, which changes at each presentation. A second wait SHALL be refused while one runs.

#### Scenario: Add one
- **WHEN** the installer enters a name and presents a new badge 20 s later
- **THEN** the badge is stored under that name without another action and the same tap starts no charge

#### Scenario: Two pages
- **WHEN** a second page starts an addition while the first waits
- **THEN** it is refused and the first goes on

#### Scenario: Nobody comes
- **WHEN** no badge is presented for 60 s
- **THEN** nothing is stored and another addition can start

#### Scenario: Known badge during enrollment
- **WHEN** the badge that authorized the car is presented during Add
- **THEN** the page reports it already known and the charge continues

### Requirement: Reader failure prevents new starts only
With access required, a missing or failed reader SHALL be reported and SHALL prevent any new permission, a remote one included. It SHALL NOT end a permission already given. Nova SHALL report a failure after 10 s without a completed poll and retry at least every 5 s without delaying control or networking. An installer SHALL still be able to turn the requirement off.

#### Scenario: No reader
- **WHEN** Nova starts with access required and no reader, and a car is plugged in
- **THEN** the target is pause, remote start cannot grant permission and Access remains usable

#### Scenario: Reader lost during a charge
- **WHEN** the reader stops answering during a badge-started charge
- **THEN** the charge goes on, Access reports the failure, and after unplug the next car cannot start until the reader works

#### Scenario: Reader lost before the slot
- **WHEN** a badge was accepted in the evening, the reader fails, and the slot opens at 22:00
- **THEN** the charge starts

#### Scenario: Stuck line
- **WHEN** a bus line stays stuck for an hour
- **THEN** the failure is reported within 11 s, each retry ends, and network requests and control keep their timing bounds

### Requirement: A held badge counts once
A held badge SHALL count once and SHALL be removed before a new presentation, also after boot or recovery. A badge SHALL count as removed after at least 4 polls in a row without one, spanning at least 1400 ms. A failed poll SHALL restart that count, and another badge seen before its end SHALL have no effect.

#### Scenario: Reader returns
- **WHEN** a reader returns with a known badge still on it and no permission was given
- **THEN** the failure clears but the gate stays closed until the badge is removed and presented again

#### Scenario: Missed reads
- **WHEN** a held badge starts a charge, then two polls out of three miss it for a minute
- **THEN** the charge goes on

#### Scenario: Repeated polls
- **WHEN** a badge stays in the field through ten polls
- **THEN** only the first presentation has an effect and the 60 s deadline never moves

### Requirement: Badge numbers stay on the charger
Nova SHALL never expose a badge number through any API, event, MQTT topic, log, diagnostic, console or display, even during enrollment. Only protected badge management SHALL expose names.

#### Scenario: Private enrollment
- **WHEN** the installer adds a badge while other clients watch state, events and MQTT
- **THEN** even the installer receives no number and the other clients receive no name

### Requirement: A transfer with the reader is not cut
A requested restart of Nova, and each flash write or erase and each step of PIN hashing made while it runs, SHALL wait for the end of the transfer under way with the badge reader; no transfer SHALL start before the reset or the end of that operation. Each wait SHALL last at most 250 ms, then the restart or the operation goes on. No Off SHALL be lost because of this wait.

#### Scenario: Restart with a working reader
- **WHEN** Nova is restarted, or updated, while it polls the reader
- **THEN** the reader answers after the restart, without a power cut

#### Scenario: Restart with a reader stuck in a transfer
- **WHEN** a transfer never ends and a restart is requested
- **THEN** Nova restarts, 250 ms later at most because of the reader

#### Scenario: Login with a reader stuck in a transfer
- **WHEN** a transfer never ends and the installer logs in
- **THEN** the login is accepted

#### Scenario: Stored Off with a reader stuck in a transfer
- **WHEN** a transfer never ends, mode Off is set and Nova restarts
- **THEN** Nova is still in mode Off after the restart

### Requirement: A transfer cut by a reset is ended first
At each start, before its first transfer with a real reader, Nova SHALL bring the byte under way to its end without a START or a STOP in the middle of it, whatever the bit at which the last run was cut, unless Nova itself was holding the data line low then.

#### Scenario: Reset in the middle of a reply
- **WHEN** Nova starts while the reader is in the middle of a byte it sends or receives
- **THEN** the reader ends its transfer and acknowledges the next one

### Requirement: A failed reader leaves the state of its bus in the log
When Nova logs that a real reader failed, it SHALL also log the level of both lines of the bus.

#### Scenario: Reader that blocks its bus
- **WHEN** the reader keeps a line low and is reported failed
- **THEN** the log says which line is low

### Requirement: The bus of the reader is used sparingly
With a real reader, Nova SHALL start a look for a badge at most every 500 ms, and a look that finds the reader ready SHALL take at most 6 transfers.

#### Scenario: Look for a badge
- **WHEN** a reader that is set up answers within 30 ms
- **THEN** one look takes 6 transfers, with or without a badge
