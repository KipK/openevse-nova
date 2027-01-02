## MODIFIED Requirements

### Requirement: A physical reset requires an unplugged charger
On confirmation Nova SHALL start a reset without a PIN only with writable storage, the controller link up, and a current reading in state A or asleep, without vehicle, closed relay, boot lock or fault. When the link is down and nothing was received from a controller since Nova started, the board is alone and the link and the reading SHALL NOT be required. It SHALL refuse, without queuing, during another reset, a firmware update, a pending restart or an installer command to the controller.

#### Scenario: A vehicle or an unknown state
- **WHEN** confirmation arrives while charging, sleeping with a vehicle, with a closed relay, in fault, with a stale reading, or with the link down after a controller has answered
- **THEN** there is no Off request, erase or restart from the gesture

#### Scenario: Operation already running
- **WHEN** an upload, a pending restart, an installer command to the controller or another reset runs on confirmation
- **THEN** that operation continues and no reset runs even when it finishes

#### Scenario: Credentials lost
- **WHEN** the installer credentials are unreadable or missing on a commissioned unit and the gesture is confirmed at rest without a vehicle
- **THEN** the reset runs, and the first claim opens only once every record is erased

#### Scenario: Storage that cannot be erased
- **WHEN** the configuration storage is read-only
- **THEN** the gesture erases nothing

#### Scenario: Board without a controller
- **WHEN** confirmation arrives with writable storage on a board that received nothing from a controller since Nova started, and whose link is down
- **THEN** the reset runs

#### Scenario: Too early to tell
- **WHEN** confirmation arrives while Nova still looks for a controller after its start
- **THEN** there is no Off request, erase or restart from the gesture

### Requirement: A physical erase requires a new reading
Nova SHALL then apply Off and, except on a board alone ("A board alone proves only Off"), within 10000 ms of its reply, obtain the confirmed pause and a reading requested after that reply that shows state A or asleep, without vehicle, closed relay, boot lock or fault. A vehicle, a fault, a lost link, a failed command or the timeout SHALL end the reset without erasing, and an Off already applied SHALL stay.

#### Scenario: Link lost after Off
- **WHEN** Off succeeds but the link goes down, a vehicle is detected or only a reading requested before Off arrives
- **THEN** nothing is erased, other commands are accepted again by the deadline and Off stays applied

## ADDED Requirements

### Requirement: A board alone proves only Off
On a board that received nothing from a controller since Nova started, with the link still down, Off confirmed as applied within 10000 ms SHALL be enough to erase. Once a line has come from a controller, whatever it says, the erase SHALL again require the link and the new reading of "A physical erase requires a new reading".

#### Scenario: Erased without a controller
- **WHEN** Off is applied on a board that received nothing from a controller since Nova started
- **THEN** every record is erased and the unit restarts requiring first setup

#### Scenario: A controller appears
- **WHEN** a first line comes from a controller after Off and before the erase, and the link is not up or the reading shows a vehicle
- **THEN** nothing is erased and Off stays applied

#### Scenario: A controller that only complains
- **WHEN** every line from the controller since Nova started is an error or is damaged, the link is down and the gesture is confirmed
- **THEN** nothing is erased
