## MODIFIED Requirements

### Requirement: The LEDs rest when nothing changes
After the rest delay without a new colour, a vehicle plugged in or unplugged, a press of the front button that Nova receives, a badge tap while RFID is required, a new warning event of the charger or a change of an LED setting, the LEDs SHALL go to the rest brightness, which may be 0 % and SHALL never exceed the normal one. Any of these SHALL bring back the normal brightness for the delay; an unknown vehicle presence, the network, the blinking and the time of the day SHALL NOT. A recovery gesture SHALL count as one from 2 s of hold to its end.

#### Scenario: Long charge
- **WHEN** the rest delay is 60 s, the rest brightness 0 % and a charge goes on for 60 s without a change
- **THEN** the LEDs are off until the next change

#### Scenario: Router off
- **WHEN** the home network is lost for 8 h while the state does not change
- **THEN** the LEDs stay at the rest brightness

#### Scenario: Press while resting
- **WHEN** Nova receives a press of the front button while the LEDs rest
- **THEN** they are back at the normal brightness within 1000 ms, for the delay

#### Scenario: Charger without a button
- **WHEN** the controller has no front button, or Nova does not own it
- **THEN** a new state or a warning wakes the LEDs, and nothing is logged as an error

#### Scenario: Rest brighter than normal
- **WHEN** the brightness is 20 % and the rest brightness 50 %
- **THEN** the LEDs rest at 20 %

#### Scenario: Badge at night
- **WHEN** RFID is required and a driver taps while the charger rests
- **THEN** the LEDs return to normal brightness within 1000 ms, the Nova backlight wakes by the usual rule and holding the badge there does not repeat the wake

#### Scenario: Reset confirmation at night
- **WHEN** a recovery gesture reaches 2 s while the LEDs rest
- **THEN** the LEDs stay at normal brightness until the gesture ends, then for the rest delay

#### Scenario: Unplugged while the light rests
- **WHEN** a session limit is reached, the LEDs rest and the vehicle is unplugged
- **THEN** the LEDs come back to the normal brightness within 1000 ms of the reading, and go green once the charger is free

#### Scenario: Unplugged in mode Off
- **WHEN** the LEDs rest in mode Off or during a user pause and the vehicle is unplugged or plugged in
- **THEN** they come back to the normal brightness, still violet

#### Scenario: Presence lost for a moment
- **WHEN** the vehicle presence is unknown for a moment and then the same as before
- **THEN** the LEDs stay at the rest brightness
