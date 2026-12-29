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

### Requirement: The addition of a badge is followed at the charger
While Nova writes the display and an addition waits for its badge, the first line SHALL ask for the badge to add, in place of the state. Once the addition ends, it SHALL say for 5 s, or until the next tap if sooner, whether the badge was added, was stored before or was not added. A controller fault and an unknown or stale state SHALL keep precedence. No name and no badge number SHALL be shown.

#### Scenario: Badge added
- **WHEN** the installer starts an addition and presents a new badge
- **THEN** the first line asks for the badge within 3000 ms, unless a display command just failed, says that the badge is added only once it is stored, and gives the state again after 5 s

#### Scenario: Badge tried at once
- **WHEN** a badge is presented less than 5 s after an addition ended
- **THEN** the first line shows the effect of that tap, not the end of the addition

#### Scenario: Badge stored before
- **WHEN** a badge that is already stored is presented during an addition
- **THEN** the first line says for 5 s that it is already stored

#### Scenario: Badge not added
- **WHEN** nobody presents a badge for 60 s, the reader or the store fails, or the badge cannot be stored
- **THEN** the first line says for 5 s that no badge was added

#### Scenario: Addition cancelled
- **WHEN** a page cancels the addition
- **THEN** the first line gives the state again within 3000 ms, unless a display command just failed

## MODIFIED Requirements

### Requirement: The backlight rests with the LEDs
While Nova writes the display, its backlight SHALL have the colour that `status-led` gives to the state. It SHALL be off while the LEDs rest, after the same delay and with the same wake events, except during a charge, while the addition of a badge is shown, or when the installer chose that the screen stays lit. The brightness settings and the blinking of the LEDs SHALL NOT apply to it.

#### Scenario: Nobody there
- **WHEN** the rest delay is 60 s and nothing changes for 60 s without a charge
- **THEN** the backlight is off and the text stays

#### Scenario: Vehicle plugged in
- **WHEN** a vehicle is plugged in while the backlight is off
- **THEN** it lights up with the colour of the new state within 3000 ms, unless a display command just failed

#### Scenario: Long charge
- **WHEN** a charge goes on for 8 h without a change
- **THEN** the backlight stays on until the charge ends, then goes off after the delay

#### Scenario: Paused with a vehicle
- **WHEN** a charge is paused with a vehicle connected
- **THEN** the backlight is violet, as the LEDs are

#### Scenario: Screen that stays lit
- **WHEN** the installer chose that the screen stays lit and nothing changes for 1 h without a charge
- **THEN** the LEDs rest, the backlight keeps the colour of the state, and the details go on in turn

#### Scenario: Badge added at night
- **WHEN** the backlight is off and the installer starts the addition of a badge
- **THEN** the backlight is lit within 3000 ms and stays so until the end of the addition is no longer shown
