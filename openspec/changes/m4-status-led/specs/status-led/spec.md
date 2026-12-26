## Purpose

Defines what the colour LEDs of the Wi-Fi board show about the charger and its network, and how they rest when nothing changes.

## ADDED Requirements

### Requirement: The colour shows the charger state
The LEDs SHALL show green without a vehicle, yellow with a vehicle connected and not charging, teal while charging, violet while paused or disabled, red on a fault, and white while the state is unknown. A new state SHALL show within 1000 ms.

#### Scenario: Charge starts
- **WHEN** the status goes from connected to charging
- **THEN** the LEDs go from yellow to teal within 1000 ms

#### Scenario: Controller link lost
- **WHEN** the link to the controller goes down
- **THEN** the LEDs show white, never the last known state

### Requirement: An effect shows a missing network
While Nova waits on its own access point, the LEDs SHALL blink slowly; while it joins a network, they SHALL blink fast; once connected, they SHALL be steady. A fault SHALL be steady red whatever the network does.

#### Scenario: First setup
- **WHEN** Nova waits for a client on its access point
- **THEN** the colour of the state blinks slowly

#### Scenario: Fault without a network
- **WHEN** a fault occurs while Nova joins a network
- **THEN** the LEDs are steady red

### Requirement: The LEDs rest when nothing changes
After the rest delay without a change, the LEDs SHALL go to the rest brightness, which may be 0 %. A new state, a button press, a new warning or a change of a setting SHALL bring back the normal brightness for the delay. During a fault, the LEDs SHALL stay at the normal brightness and at 10 % at least.

#### Scenario: Night charge
- **WHEN** the rest delay is 60 s, the rest brightness 0 % and a charge goes on for 60 s without a change
- **THEN** the LEDs are off until the next change

#### Scenario: Fault at night
- **WHEN** a fault occurs while the LEDs rest
- **THEN** they show red and stay on until the fault ends

#### Scenario: Brightness 0 and a fault
- **WHEN** the brightness is 0 % and a fault occurs
- **THEN** the LEDs show red at 10 %

### Requirement: The LEDs start from a known state
At start, Nova SHALL run a red, green, blue test of at most 1500 ms, then show the state. The LEDs SHALL never keep a colour left by another firmware. A failure of the LED driver SHALL be logged and SHALL change nothing else.

#### Scenario: After an update from another firmware
- **WHEN** Nova starts for the first time on a board whose LEDs were left blue
- **THEN** the test runs and the LEDs then show the state

#### Scenario: Driver failure
- **WHEN** the LED driver cannot start
- **THEN** a line is logged and Nova runs as usual
