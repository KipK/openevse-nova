# manual-start Specification

## Purpose

TBD - created by archiving change m5-manual-start. Update Purpose after archive.

## Requirements

### Requirement: A car waits for a start when the option is on
Nova SHALL have an option "manual start", off by default. While it is on, in mode Normal and with no badge required, the gate `manual_start` SHALL be closed until a start is given to the connected car. With the option off, in another mode or while a badge is required, this gate SHALL be open. The target SHALL be pause before the plug-in too, so that the relay does not close at the plug-in.

#### Scenario: Option off
- **WHEN** the option is off and a car is plugged in in mode Normal
- **THEN** it charges by the usual rules, and nothing is written for this option

#### Scenario: Plugged in
- **WHEN** the option is on, the mode is Normal and a car is plugged in
- **THEN** no `$FE` is sent and the closed gate `manual_start` is reported

#### Scenario: Other modes
- **WHEN** the option is on and a car is plugged in in mode Solar or Scheduled, or a Boost is started there
- **THEN** it charges as with the option off

#### Scenario: No short charge while waiting
- **WHEN** the option is on, the short charge at plug-in is on too, and a car waits for its start
- **THEN** no short charge and no wake try takes place

#### Scenario: Badge required
- **WHEN** the option is on and a badge is required
- **THEN** only the badge rules apply, a badge alone starts the charge, and `manual_start` is not reported

### Requirement: Only a person's request starts the car
A start SHALL be given only by an accepted Resume command (HTTP, or a live MQTT `charge_enabled` `ON` with commands enabled) or by a short press on a front button that Nova owns, unless the vehicle is known absent (session meter: no vehicle, confirmed by the last reading). Exceptions: "The option does not stop an authorised charge" and "Normal chosen with a car connected". Plug-in, a Boost, a long press, a badge that is not required and a retained message SHALL give none.

#### Scenario: Start from the page
- **WHEN** a car waits, the minimum off time has passed and a Resume is accepted
- **THEN** `$FE` is sent without waiting for the resume dwell

#### Scenario: Front button
- **WHEN** a car waits and `$AN 0` arrives
- **THEN** the charge starts; a next short press during the charge is a user pause, and the one after it resumes

#### Scenario: Long press
- **WHEN** a car waits and `$AN 1` arrives
- **THEN** no start is given

#### Scenario: No start in advance
- **WHEN** the car is known absent and a Resume or a short press arrives
- **THEN** it is refused with the closed gate `manual_start`, and the next car waits

#### Scenario: Start under the boot lock
- **WHEN** a car waits, the controller shows its boot lock, also for a button that Nova does not own, and a Resume is accepted
- **THEN** the lock is released once the minimum off time has passed, and the charge starts

#### Scenario: Old absence under the boot lock
- **WHEN** no car was connected, the controller alone reboots into its boot lock, a car is plugged in and a Resume arrives
- **THEN** it is accepted

#### Scenario: Start without a car under the boot lock
- **WHEN** a Resume is accepted while the presence is unknown and no car is connected
- **THEN** the start ends once the absence is known, after 60 s at most, and a car plugged in after that waits

#### Scenario: Press during a factory reset
- **WHEN** a factory reset begins after a press gave a start and before its `$FE` was sent
- **THEN** no `$FE` is sent and the start is taken back

### Requirement: A start without a car seen lasts 60 s
A start given without a car seen SHALL end after 60000 ms unless one is seen, SHALL NOT be stored before that, and SHALL NOT be extended by a later Resume. "Seen" SHALL mean a fresh, settled reading with the link up. For a start given by a change of the option, of the badge requirement or of the mode, the last known presence SHALL be enough. A stored start SHALL count as given to a car already seen.

#### Scenario: Empty charger during load shedding, lock kept
- **WHEN** no car is connected, load shedding allows less than 6000 mA, the boot lock stays because Nova does not own the button, Start is accepted, and a car is plugged in two hours later
- **THEN** the start has ended after 60 s, and that car waits also once 16000 mA are allowed

#### Scenario: Room lost right after the start
- **WHEN** the same start is accepted with 16000 mA allowed, and load shedding falls below 6000 mA before the lock is released
- **THEN** the start ends after 60 s if no car is seen

#### Scenario: Car that left under a kept lock
- **WHEN** car A waits without a start, the controller alone reboots and keeps its boot lock, car A leaves unseen, Start is pressed, and car B is plugged in hours later
- **THEN** the start has ended and car B waits

#### Scenario: Option turned on during a link cut
- **WHEN** a car charges at 6 A during a link cut, the option is turned on, and the link returns after 5 minutes with the car connected
- **THEN** the start has not ended and the charge goes on

#### Scenario: Power back during load shedding with the lock kept
- **WHEN** a started charge is cut by a power cut, power returns while load shedding allows less than 6000 mA, and the boot lock stays for longer than 60 s
- **THEN** the start stays, and the charge resumes when there is room

#### Scenario: Car seen in time
- **WHEN** a start is accepted 5000 ms after the power-up with a car connected, and the released lock shows the car at 35000 ms
- **THEN** the start stays and is stored

#### Scenario: Car exchanged under a kept lock
- **WHEN** a started car leaves and another one is plugged in while the controller keeps its boot lock
- **THEN** Nova cannot see it: the second car is taken for the first one until an absence is known

### Requirement: A start waits for what ends by itself
A start and its resume SHALL be accepted together or refused together. The minimum off time and a permitted current below 6000 mA SHALL NOT refuse a start: the charge begins once they allow it. A reached session limit SHALL end with it. Off, a disabled controller, a factory reset and any further closed gate SHALL refuse it, and a refusal SHALL change nothing. A start SHALL open no other gate and change no cap.

#### Scenario: Start during load shedding
- **WHEN** load shedding holds the charge, Start is pressed, and an hour later 16000 mA are allowed
- **THEN** the start is accepted at once and the car charges by the usual automatic resume, without another press

#### Scenario: Start inside the minimum off time
- **WHEN** Start is pressed 10000 ms after the start of the off time
- **THEN** it is accepted, the state shows the resume time, and `$FE` is not sent before 30000 ms

#### Scenario: Start with a fault
- **WHEN** the controller reports a fault, or its heartbeat is not available, and Start is pressed
- **THEN** it is refused, no start is kept, and nothing starts when the fault clears

#### Scenario: Start twice
- **WHEN** two clients send a Resume in the same second for a waiting car
- **THEN** the car charges, and the second one is answered like any resume

#### Scenario: Start again while the first one waits
- **WHEN** a start waits for the minimum off time, or for load shedding, and another Resume arrives
- **THEN** it is refused as "too soon" with the remaining seconds, or "gate closed" with the minimum current, and the first start stays

#### Scenario: Pause while the start waits
- **WHEN** a start waits for the minimum off time and a pause is accepted
- **THEN** no `$FE` is sent until a resume, which needs no new start

#### Scenario: Limit reached
- **WHEN** a session limit is reached, the car waits for a start and a Resume is accepted
- **THEN** the limit ends and the charge starts

### Requirement: The start lasts until the car is unplugged
The start SHALL hold until the car is known absent. Exceptions: the 60 s of a start without a car seen, the option turned off, and a factory reset. A link cut, an unknown or stale state, a fault, a controller reboot, a pause, a reached limit, load shedding and a change of mode SHALL NOT end it.

#### Scenario: Next car
- **WHEN** a started car is unplugged and another one is plugged in, in mode Normal
- **THEN** the second one waits for its own start

#### Scenario: Link cut
- **WHEN** the link drops during a started charge for 60 s and returns with the car connected
- **THEN** the charge goes on or resumes by itself

#### Scenario: Link cut while waiting
- **WHEN** the link drops and returns while a car waits
- **THEN** no `$FE` is sent and the car still waits

#### Scenario: One reading without a car
- **WHEN** one single reading shows no car during a started charge
- **THEN** the start is kept

#### Scenario: Controller reboot
- **WHEN** the controller alone reboots during a started charge
- **THEN** the charge goes on after the minimum off time without a new start

#### Scenario: Through another mode
- **WHEN** a car started in Normal goes through Solar and back to Normal without being unplugged
- **THEN** it charges in Normal without a new start

### Requirement: A started charge survives a restart, a waiting car keeps waiting
After a power cut or a restart, Nova SHALL apply the last stored start before its first target. A started car SHALL charge again by itself, as far as the other rules allow. A car without a stored start SHALL wait. A start whose car is found absent after the boot SHALL end.

#### Scenario: Power cut during a started charge
- **WHEN** the power is cut during a started charge and returns, with the car connected and the boot lock working
- **THEN** the charge starts again after the minimum off time, without any action

#### Scenario: Power cut while waiting
- **WHEN** the power is cut while a car waits and returns
- **THEN** `$FS`, then `$SB` are sent, no `$FE` is sent, and Start is possible, before the lock is released too

#### Scenario: Unplugged during the cut
- **WHEN** a started car is unplugged during the power cut, and a car is plugged in after Nova has read twice that none is connected
- **THEN** that car waits for its start

#### Scenario: Cut before the start is stored
- **WHEN** the power is cut before the write of a start ends
- **THEN** after the return the car either charges or waits for a new start, by the last completed write, and no other setting changes

#### Scenario: Power cut in Off
- **WHEN** a started car is connected, the mode is Off, and the power is cut and returns
- **THEN** no charge starts

### Requirement: A dip that restarts only Nova does not hold a started charge
When Nova starts after a power-on (cause 1) or a brown-out (cause 15), with the option on, no badge required and a stored start, a first sleeping reading SHALL be Nova's own pause. Conditions: link up, within 15000 ms, no controller reboot before, delay-timer flag 0x1000 clear, boot lock shown or not. After any other cause only the hint left by the previous run SHALL count. A user pause made before the dip is lost, as in a full power cut.

#### Scenario: Dip during a load shedding stop
- **WHEN** load shedding holds a started charge, a dip restarts Nova but not the controller, and 16000 mA are then allowed
- **THEN** one `$FE` is sent by the usual resume rules, without any action

#### Scenario: Dip after a cut, under the boot lock
- **WHEN** after a power cut Nova sent `$FS` to the locked controller for load shedding, a dip restarts Nova alone, and 16000 mA are then allowed
- **THEN** the started charge resumes without any action

#### Scenario: Delay timer on, no boot lock
- **WHEN** the controller has no boot lock, its delay timer is on and it sleeps outside its window, and a dip restarts Nova
- **THEN** the sleep is held as a user pause and no `$FE` is sent until a resume

#### Scenario: User pause before a dip
- **WHEN** the user paused a started charge and a dip restarts Nova alone
- **THEN** the pause is lost and the charge resumes by the usual rules

#### Scenario: Dip in Solar or Scheduled
- **WHEN** a started car waits for sun or a slot in mode Solar or Scheduled and a dip restarts Nova
- **THEN** no `$FE` is sent before the sun or the slot, and one is sent then without any action

#### Scenario: Unknown reset cause
- **WHEN** the reset cause is neither 1, 3, 7 nor 15
- **THEN** the sleep is held as a user pause

#### Scenario: Dip while a car waits
- **WHEN** a car waits for its start and a dip restarts Nova but not the controller
- **THEN** no `$FE` is sent and the car still waits

#### Scenario: Dip in Off
- **WHEN** the mode is Off with a stored start and a dip restarts Nova
- **THEN** no `$FE` is sent while the mode is Off

#### Scenario: Planned restart during a user pause
- **WHEN** the user paused a started charge and Nova restarts by request, panic or watchdog
- **THEN** no `$FE` is sent until a resume

#### Scenario: Option off
- **WHEN** the option is off and a dip restarts Nova with the controller asleep
- **THEN** the sleep is held as a user pause, as before this option

### Requirement: The option does not stop an authorised charge
Changes of the option and of the badge requirement SHALL apply without a restart. When the wait takes effect, the option being on and no badge required from then on, a car that is not known absent SHALL count as started if no badge was missing just before. Turning the option off SHALL clear the start; requiring badges SHALL leave it. What is set before the first input at boot SHALL NOT count as a change.

#### Scenario: Turned on during a charge
- **WHEN** the installer turns the option on while a car charges in mode Normal, no badge being required
- **THEN** the charge goes on, and the next car waits

#### Scenario: Turned on without a car
- **WHEN** the installer turns the option on with no car connected
- **THEN** the next car waits

#### Scenario: Badges turned off during a badge-started charge
- **WHEN** the option is on, a badge started the charge, and the installer stops requiring badges
- **THEN** the charge goes on, and the next car waits for a start

#### Scenario: Badges turned off while a car waits for a badge
- **WHEN** a badge is required, a car waits without one, the installer turns the option on, then stops requiring badges
- **THEN** no `$FE` is sent, and the car waits for a start

#### Scenario: Badges required, then not any more
- **WHEN** a car was started, the installer requires badges, then stops requiring them with the same car connected
- **THEN** the car charges again without a new start

#### Scenario: Turned off while a car waits
- **WHEN** the installer turns the option off while a car waits with every other gate open
- **THEN** the car charges after the resume dwell

#### Scenario: Turned off, then on again
- **WHEN** the installer turns the option off while a car waits, then on again 10000 ms later
- **THEN** the car counts as started and charges, and the next car waits

#### Scenario: Restart with the option on
- **WHEN** Nova restarts with the option on and no badge required while a car waits
- **THEN** the restart does not count as a change, and the car still waits

### Requirement: Normal chosen with a car connected
When Normal is chosen, a car that is charging in mode Solar or Scheduled, a Boost included, SHALL count as started and go on, unless Nova already asks for a pause. A car that is not charging SHALL wait for a start, unless one was given before.

#### Scenario: Waiting for sun or a slot
- **WHEN** a car never started waits under Solar or Scheduled and Normal is chosen
- **THEN** no `$FE` is sent until a start

#### Scenario: Charging from the sun, in a slot or by Boost
- **WHEN** a car charges in mode Solar or Scheduled, or by Boost, and Normal is chosen
- **THEN** no `$FS` is sent, the charge goes on, and it needs no start after a pause

#### Scenario: Pause, then Normal at once
- **WHEN** a car never started charges in mode Solar, a pause is accepted, and Normal is chosen while the controller still reports 0x03
- **THEN** the pause stays and no start is given

#### Scenario: Off then Normal
- **WHEN** a car never started is connected in mode Off and Normal is chosen
- **THEN** no `$FE` is sent until a start

#### Scenario: Off then Normal after a start
- **WHEN** a started car is stopped by Off and Normal is chosen
- **THEN** the charge resumes by the rules of "Leaving mode Off ends a user pause"
