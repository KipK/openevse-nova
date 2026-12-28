## Purpose

Let a household restrict charging with local badges even when the network is down, and choose whether network clients may start without a badge.

## ADDED Requirements

### Requirement: A badge starts charging without a network
With access required and no grant, a known badge SHALL request a start for the connected vehicle or the next one seen within 60 s. A successful tap SHALL grant permission and start or resume according to the selected mode without any other action. No network SHALL be needed. Free access, an unknown badge or a stale or lost controller link SHALL make charging taps ineffective.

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
The granting badge, or any known badge for a remote grant, SHALL stop a running charge or cancel a pending start, including a wait for sun or schedule. A stop SHALL revoke permission and end Boost. If already stopped by a user pause, external stop or reached limit, the eligible badge SHALL request a restart instead and become the granting badge on acceptance. Other badges SHALL have no effect.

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

#### Scenario: Different badges
- **WHEN** A grants access, B is also known, then B and an unknown badge are presented
- **THEN** A still owns the grant and presenting A again requests a pause

### Requirement: Permission ends with the connection
Nova SHALL forget permission on confirmed unplug, granting badge removal, loss of the controller link, stale controller state, controller reboot or any Nova restart. No restored meter, setting or pause hand-over SHALL grant access. Changing the required setting SHALL clear permission. Turning off remote start SHALL revoke a remote grant.

#### Scenario: Two vehicles
- **WHEN** the existing session rule confirms unplug during a scheduled wait and another car arrives
- **THEN** the new car waits for permission even in a slot

#### Scenario: Update or power cut
- **WHEN** Nova starts after an update, power cut or reset with a grant previously active
- **THEN** its first target with RFID required is pause even with a valid hand-over

#### Scenario: Lost observation
- **WHEN** the link drops, state goes stale or the controller restarts while the vehicle could be changed
- **THEN** resynchronizing alone cannot restore access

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
- **WHEN** remote start is enabled and a vehicle is plugged in, the mode changes from Off, a slot opens or Boost is requested without permission
- **THEN** none grants access and Boost cannot start

### Requirement: Enrollment holds one badge in memory
One installer page SHALL have 60 s from Add to present and explicitly save one new badge. Enrollment taps SHALL never operate the charger. A known badge SHALL end the scan as already known. Cancellation, session loss, reader failure, expiry or restart SHALL discard the draft. A second page SHALL NOT take over.

#### Scenario: Two tabs
- **WHEN** two tabs share a login and the first starts enrollment
- **THEN** the second cannot start, save or cancel that scan

#### Scenario: Page gone
- **WHEN** a badge is presented and the page disappears before Save
- **THEN** nothing is stored and another page can start at 60 s

#### Scenario: Known badge during enrollment
- **WHEN** the badge that authorized the car is presented during Add
- **THEN** the page reports it already known and the charge continues

### Requirement: Reader failure closes access
When access is required, a missing or failed reader SHALL close the gate, revoke permission and report the failure. Nova SHALL treat 2 s without a completed poll as failure and retry after 5 s without delaying control or networking. A held badge SHALL count once and SHALL require removal before a new presentation, including after boot or recovery. A broken reader SHALL NOT prevent an installer from turning the requirement off.

#### Scenario: No reader
- **WHEN** required access starts without a reader or the bus stops answering during charging
- **THEN** the target is pause, remote start cannot grant permission and Access remains usable

#### Scenario: Stuck line
- **WHEN** the worker stops completing polls on a stuck bus
- **THEN** after 2 s permission is lost and the 5 s retry interval leaves network requests and control responsive

#### Scenario: Reader returns
- **WHEN** a reader returns with a known badge still on it
- **THEN** the failure clears but the gate stays closed until a new grant

#### Scenario: Repeated polls
- **WHEN** a badge stays in the field through ten polls
- **THEN** only the first presentation has an effect and the 60 s deadline never moves

### Requirement: Badge numbers stay on the charger
Nova SHALL never expose a badge number through any API, event, MQTT topic, log, diagnostic, console or display, even during enrollment. Only protected badge management SHALL expose names.

#### Scenario: Private enrollment
- **WHEN** the installer adds a badge while other clients watch state, events and MQTT
- **THEN** even the installer receives no number and the other clients receive no name
