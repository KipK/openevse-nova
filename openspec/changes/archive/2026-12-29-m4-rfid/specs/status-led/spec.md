## MODIFIED Requirements

### Requirement: The LEDs rest when nothing changes
After the rest delay without a new colour, a press of the front button that Nova receives, a badge tap while RFID is required, a new warning event of the charger or a change of an LED setting, the LEDs SHALL go to the rest brightness, which may be 0 % and SHALL never exceed the normal one. Any of these SHALL bring back the normal brightness for the delay. A change of the network and the blinking itself SHALL NOT. The time of the day SHALL have no effect.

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
