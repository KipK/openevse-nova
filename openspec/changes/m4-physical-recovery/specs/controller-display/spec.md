## MODIFIED Requirements

### Requirement: The second line gives details in turn
During physical selection from the 2 s threshold until the selection ends the second line SHALL show the recovery prompt. Otherwise it SHALL rotate known details every 4000 ms in order, showing one continuously or staying blank with none. Details are positive session energy, the next start or end less than 24 h away when the schedule decides it, and the web address. Rotation SHALL stop while the backlight is off.

#### Scenario: Schedule off or time unknown
- **WHEN** the schedule is off or Nova does not know the time
- **THEN** no start and no end are shown

#### Scenario: Start that would not happen
- **WHEN** a Boost runs, a session limit is reached, the vehicle plugged in has reached the goal of the schedule, the charger is disabled, or a pause lasts until a resume
- **THEN** no start and no end are shown

#### Scenario: Home network lost
- **WHEN** the home network is lost outside physical selection
- **THEN** its address is no longer shown; while the access point of Nova is up, `192.168.4.1` is

#### Scenario: Nobody there
- **WHEN** the backlight is off and nothing changes
- **THEN** the second line does not change

#### Scenario: Choosing recovery
- **WHEN** Nova owns the display and a recovery hold reaches 2 s, then 10 s, then awaits confirmation
- **THEN** unless a display command just failed, within 3000 ms of each sustained stage the second line prompts to release for Wi-Fi, release to arm reset, then confirm reset in the chosen language, and details resume within 3000 ms of the end

#### Scenario: Fault during the prompt
- **WHEN** the controller reports a fault while a recovery prompt is visible
- **THEN** the controller takes the display as usual

### Requirement: The RFID pause is named
When Nova writes the display, the first line SHALL distinguish a badge wait from an access failure ahead of an automatic wait for sun or schedule. Existing fault, temperature, Off and user pause indications SHALL keep precedence. The second line SHALL keep its normal rotation except while it shows a physical recovery prompt. A tap SHALL wake the backlight with the LEDs.

#### Scenario: Waiting for two things
- **WHEN** RFID and schedule alone hold the pause
- **THEN** the first line asks for a badge in the chosen language and the paused colour is violet

#### Scenario: Reader missing
- **WHEN** the reader fails while the badge prompt is shown
- **THEN** the first line reports an RFID error in place of the prompt

#### Scenario: Reader lost during a charge
- **WHEN** the reader fails during an authorized charge
- **THEN** the display keeps showing the charge

#### Scenario: Controller fault
- **WHEN** the controller reports a fault during the badge wait
- **THEN** the controller owns the display and the LEDs show steady red

#### Scenario: No phone at the charger
- **WHEN** the driver taps to start during minimum off time and then taps again to cancel
- **THEN** the Nova display shows the pending start and then the badge prompt, with no network needed

#### Scenario: Unknown badge at the charger
- **WHEN** Nova is showing the badge prompt and an unknown badge is presented
- **THEN** the first line says the badge is unknown for 5 s unless superseded by a new tap or a higher priority state, then returns to the prompt

#### Scenario: Recovery during a badge wait
- **WHEN** Nova is waiting for a badge and a recovery prompt is active
- **THEN** the first line still reports the badge wait, the second shows recovery instructions and rotation resumes when selection ends
