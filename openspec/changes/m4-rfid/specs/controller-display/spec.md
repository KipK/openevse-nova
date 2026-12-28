## ADDED Requirements

### Requirement: The RFID pause is named
When Nova writes the display, the first line SHALL distinguish a badge wait from an access failure ahead of an automatic wait for sun or schedule. Existing fault, temperature, Off, user and external pause indications SHALL keep precedence. The second line SHALL keep its normal rotation. A tap SHALL wake the backlight with the LEDs.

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
