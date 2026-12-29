## MODIFIED Requirements

### Requirement: An effect shows a missing network
Outside physical recovery feedback, with the home network connected the LEDs SHALL be steady; else, with the access point of Nova up, they SHALL blink slowly; else they SHALL blink fast. During physical recovery selection from the 2 s threshold, the LEDs SHALL flash in groups of one for access, two for reset and three while awaiting confirmation, until the selection ends. A fault SHALL always be steady red.

#### Scenario: First setup
- **WHEN** Nova waits on its access point, with or without a phone joined to it
- **THEN** the colour of the state blinks slowly

#### Scenario: Joining
- **WHEN** Nova joins the home network and its access point is off
- **THEN** the colour of the state blinks fast, and is steady once connected

#### Scenario: Fault without a network
- **WHEN** a fault occurs while Nova joins a network
- **THEN** the LEDs are steady red

#### Scenario: Physical recovery feedback
- **WHEN** a hold reaches 2 s, then 10 s, then the reset is armed and awaiting confirmation
- **THEN** within 1000 ms of each stage the state colour gives one, two, then three short flashes per 2 s respectively at normal brightness, unless a fault requires steady red

### Requirement: The LEDs rest when nothing changes
A colour change, received front press, required RFID tap, new charger warning, LED setting change or physical recovery selection from 2 s SHALL restore normal brightness. After the rest delay without such events brightness SHALL fall to the rest setting (0 % allowed), capped at normal. Suspend the delay during recovery selection and restart it at the end. Network changes, blinking and time of day SHALL have no effect.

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
- **THEN** the LEDs wake, stay at normal brightness through the selection and start the rest delay again at its end
