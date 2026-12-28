## MODIFIED Requirements

### Requirement: The backlight rests with the LEDs
While Nova writes the display, its backlight SHALL have the colour that `status-led` gives to the state. It SHALL be off while the LEDs rest, after the same delay and with the same wake events, except during a charge or when the installer chose that the screen stays lit. The brightness settings and the blinking of the LEDs SHALL NOT apply to it.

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
