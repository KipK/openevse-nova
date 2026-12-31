# status-led Specification

## Purpose

Defines what the colour LEDs of the Wi-Fi board show about the charger and its network, and how they rest when nothing changes.

## Requirements

### Requirement: The colour shows the charger state
The LEDs SHALL show white while the status is unknown, else red on a fault (status `fault` or closed gate `controller_fault`), else green without a vehicle, yellow with a vehicle connected and not charging, teal while charging, and violet while paused or disabled, with a vehicle or not. A new state SHALL show within 1000 ms.

#### Scenario: Charge starts
- **WHEN** the status goes from connected to charging
- **THEN** the LEDs go from yellow to teal within 1000 ms

#### Scenario: Controller link lost
- **WHEN** the link to the controller goes down
- **THEN** the LEDs show white, never the last known state

#### Scenario: Control turn stalled
- **WHEN** the published state is more than 1000 ms old
- **THEN** the LEDs show white

#### Scenario: Failed self-test
- **WHEN** the gate `controller_fault` is closed and the status is neither `fault` nor unknown
- **THEN** the LEDs show red

#### Scenario: Pause with a vehicle
- **WHEN** a charge waits for the schedule with a vehicle connected
- **THEN** the LEDs show violet

### Requirement: An effect shows a missing network
With the home network connected the LEDs SHALL be steady; else, with the access point of Nova up, they SHALL blink slowly; else they SHALL blink fast. A fault SHALL be steady red whatever the network does. From 2 s of a recovery hold to the end of the gesture, groups of one (access point), two (reset) or three (confirmation) flashes per 2 s SHALL replace this, except in a fault.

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
- **WHEN** a hold on the board button reaches 2 s, then 10 s, then the reset is armed and awaits confirmation
- **THEN** within 1000 ms of each stage the state colour gives one, two, then three flashes per 2 s at normal brightness, unless a fault requires steady red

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

### Requirement: A fault stays visible
During a fault, the LEDs SHALL stay at the normal brightness, and at 10 % at least. The rest delay SHALL start again when the fault ends.

#### Scenario: Fault while resting
- **WHEN** a fault occurs while the LEDs rest
- **THEN** they show red and stay on until the fault ends

#### Scenario: Brightness 0 and a fault
- **WHEN** the brightness is 0 % and a fault occurs
- **THEN** the LEDs show red at 10 %

### Requirement: The LEDs start from a known state
At start, Nova SHALL run a red, green, blue test of at most 1500 ms at the normal brightness, then show the state. The LEDs SHALL never keep a colour left by another firmware. A failure of the LED driver SHALL be logged once and SHALL change nothing else.

#### Scenario: After an update from another firmware
- **WHEN** Nova starts for the first time on a board whose LEDs were left blue
- **THEN** the test runs and the LEDs then show the state

#### Scenario: Brightness 0 at start
- **WHEN** the brightness is 0 % and Nova starts without a fault on a board whose LEDs were left blue
- **THEN** the LEDs go off

#### Scenario: Driver failure
- **WHEN** the LED driver cannot start
- **THEN** a line is logged and Nova runs as usual
