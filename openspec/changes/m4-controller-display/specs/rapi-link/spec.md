## ADDED Requirements

### Requirement: Display commands leave last
The link SHALL send `$F0`, `$FP` and `$FB` only while synced and when no other command, poll or console command can leave, at least 250 ms apart. The screen to show SHALL be the one in force when the frame is taken; an older one SHALL never be queued.

#### Scenario: Pause during a redraw
- **WHEN** a pause is decided while both lines wait to be written
- **THEN** `$FS` is the next frame

#### Scenario: Poll due
- **WHEN** a poll is due while both lines wait to be written
- **THEN** the poll is the next frame

#### Scenario: Newer text
- **WHEN** the text changes twice before the first change is written
- **THEN** only the last text is written

#### Scenario: Screen that changes all the time
- **WHEN** random inputs are applied with a screen that changes on every turn
- **THEN** every invariant of the link holds, and no control frame waits more than one display exchange

### Requirement: Only what differs is written
The link SHALL send only the characters and the colour that differ from what the controller acknowledged since the sync. Every 60 s it SHALL send again who writes, both lines and the colour while Nova writes the display.

#### Scenario: One figure changes
- **WHEN** the first line goes from 15.8 A to 15.2 A
- **THEN** one `$FP` with the character that changed is sent

#### Scenario: Nothing changes
- **WHEN** the screen stays the same for 59 s after it was written
- **THEN** no display command is sent

#### Scenario: Display taken back by the controller
- **WHEN** someone leaves the controller's own menu, which gives it its display back
- **THEN** Nova's text is whole again within 65 s

### Requirement: A failed display command changes nothing else
After a display command that is refused or gets no answer, the link SHALL send no display command for 10 s, then write again what is not known to be shown. Such a failure SHALL NOT count toward link down and SHALL raise no warning.

#### Scenario: Display command without an answer
- **WHEN** a `$FP` gets no answer
- **THEN** the link stays up and the same characters are written again 10 s later

#### Scenario: Controller without a display
- **WHEN** the controller refuses every `$FP` and `$FB`
- **THEN** at most one of them is sent every 10 s, and the polls, the pulses and the charge go on as usual

### Requirement: The link gives the display back in a fault
From a reading of a fault state until a reading of another state, the link SHALL send no `$FP` and no `$FB`, and SHALL send `$F0 1` once. Then it SHALL take the display again if Nova writes it.

#### Scenario: Older controller
- **WHEN** a controller of version 8.1 whose display Nova writes enters fault state 0x06
- **THEN** `$F0 1` is sent and the controller shows its own message

#### Scenario: Fault ends
- **WHEN** the fault ends
- **THEN** `$F0 0`, both lines and the colour are sent

## MODIFIED Requirements

### Requirement: Link down after consecutive failures
After 3 consecutive failed attempts, those of display commands left out, with no matched reply in between, Nova SHALL report the link down. While down it SHALL send only a `$GV` probe every 5000 ms and SHALL start a full resync on the first matched reply.

#### Scenario: All attempts time out
- **WHEN** three consecutive attempts get no reply within 2000 ms each
- **THEN** the link is reported down and the pending command fails with reason "timeout"

#### Scenario: Link restored
- **WHEN** the link is down and a matched `$OK` reply to the `$GV` probe arrives
- **THEN** the link is reported syncing and the resync sequence continues with `$GY`

### Requirement: Polling schedule
While synced, Nova SHALL poll `$GG` every 1000 ms, `$GS` every 5000 ms, `$GP` every 30000 ms, and `$GC` every 5000 ms in states 0x02/0x03 and every 30000 ms otherwise, plus on every state change between unplugged and plugged. It SHALL poll `$GF` after every resync, 5000 ms after every entry into a fault state and every 300000 ms; a `$GF` that is refused or not answered SHALL wait for the next of these times. Polls SHALL yield to every other command but those of the display.

#### Scenario: Vehicle plugged in
- **WHEN** an `$AT` reports a change from state 0x01 to 0x02
- **THEN** `$GC` is sent before the next scheduled `$GC` poll

#### Scenario: Fault counted
- **WHEN** the controller enters fault state 0x07
- **THEN** `$GF` is sent 5000 ms later, without waiting for its 300000 ms poll

#### Scenario: Fault counters refused
- **WHEN** `$GF` is answered `$NK`
- **THEN** the link stays up and synced, and `$GF` is asked again only at its next poll

#### Scenario: Fault counters never answered
- **WHEN** the controller answers everything but `$GF`
- **THEN** the link stays up and synced, and the pulses and the other polls keep their schedule

#### Scenario: Fault already there at the resync
- **WHEN** the resync finds the controller in a fault state
- **THEN** `$GF` is sent once after the resync and again 5000 ms after the fault was seen

#### Scenario: Fault that comes and goes
- **WHEN** the controller enters a fault state every 3000 ms
- **THEN** the first of these entries still leads to a `$GF` 5000 ms later
