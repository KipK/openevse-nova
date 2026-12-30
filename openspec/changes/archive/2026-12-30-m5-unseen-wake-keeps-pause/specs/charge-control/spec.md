## MODIFIED Requirements

### Requirement: Nova owns the controller button
After each resync, when the controller settings show its button enabled, Nova SHALL request once the read-verified `$FF B 0`, so presses arrive as `$AN`. In any mode but Off a short press SHALL pause in states 0x02/0x03 and act as a resume in any paused or held state (exception: "A resume that waits for the sun can be undone"); otherwise (state 0x01, a fault, 0x00 not held), in mode Off, and for a long press it SHALL only be reported.

#### Scenario: Button disabled at sync
- **WHEN** a resync completes and `$GE` shows flag 0x8000 clear
- **THEN** `$FF B 0` is sent once, then verified with `$GE`, and no `$FF` is sent when the flag is already set

#### Scenario: Short press while charging
- **WHEN** the controller charges in mode Normal and `$AN 0` arrives
- **THEN** `$FS` is the next control frame and the status is "paused by Nova (user pause)"

#### Scenario: Short press while paused by the button
- **WHEN** the controller was paused by a short press more than 30000 ms ago and `$AN 0` arrives with every gate open
- **THEN** `$FE` is sent without waiting for the dwell

#### Scenario: Short press with a closed gate
- **WHEN** Nova holds the controller because the heartbeat is unavailable and `$AN 0` arrives
- **THEN** no control frame is sent and a "resume refused: heartbeat unavailable" event is emitted

#### Scenario: Short press while held after a reboot
- **WHEN** a user pause is latched, the controller rebooted into state 0x00 with the boot lock, and `$AN 0` arrives with every gate open
- **THEN** `$SB` is sent

#### Scenario: Short press while unplugged
- **WHEN** the controller is in state 0x01 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

#### Scenario: Short press in mode Off
- **WHEN** the mode is Off and `$AN 0` arrives
- **THEN** no control frame is sent and a "button ignored: mode Off" event is emitted

#### Scenario: Long press
- **WHEN** `$AN 1` arrives
- **THEN** a "long press" event is emitted and no control frame is sent

#### Scenario: Button cannot be disabled
- **WHEN** `$FF B 0` is answered `$OK`, `$GE` still shows the button enabled after the last attempt, and a local press later makes the controller report state 0xFE
- **THEN** a "controller button not under Nova control" warning was emitted and the status is "paused by Nova (user pause)"

#### Scenario: Local resume ends a user pause
- **WHEN** the controller keeps its button, the user paused with a pause command whose `$FS` was accepted in this controller boot, Nova read state 0xFE after that command, and a local press makes the controller report state 0x03
- **THEN** the user pause ends and no `$FS` is sent again

#### Scenario: Controller wake does not end a user pause
- **WHEN** the button is owned, the user paused with a pause command, and the controller reports state 0x03 on its own (delay timer)
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Short press during a fault
- **WHEN** the controller is in fault state 0x06 and `$AN 0` arrives
- **THEN** no control frame is sent and the press is reported

### Requirement: A user pause outlives an older wake
While the controller is known to keep its button, a local press that wakes the controller SHALL end a user pause only if Nova read state 0xFE after it accepted the latest pause command. Otherwise the pause SHALL stay and Nova SHALL pause the controller again.

#### Scenario: Pause after a press whose report was lost
- **WHEN** the controller keeps its button, the controller sleeps, a local press wakes it and its `$AT 03` is lost, and the user sends pause before the next state reading, which shows 0x03
- **THEN** the user pause stays, `$FS` is sent once after that reading, and no `$FE` is sent

#### Scenario: Pause while a press wakes the controller
- **WHEN** the controller keeps its button, the controller sleeps, and the user sends pause 100 ms after a local press, while the controller is in state 0x00 and before it reports state 0x03
- **THEN** the user pause stays, `$FS` is sent once after that report, and no `$FE` is sent

#### Scenario: Press before the pause was read back
- **WHEN** the controller keeps its button, the controller sleeps, the user sends pause, and a local press wakes the controller before Nova reads state 0xFE again
- **THEN** the user pause stays and `$FS` is sent once; a press made after Nova read state 0xFE ends the pause

### Requirement: A controller without a front button is recognised
Nova SHALL take the front button as absent only when, in the current sync generation, a controller of generation 8 or later answered `$FF B 0` twice with a `$NK` carrying the matching sequence id, and never with `$OK`. Anything else, silence and an unknown version included, SHALL NOT make it absent. An absent button SHALL be reported as not owned and SHALL NOT give the "controller button not under Nova control" warning.

#### Scenario: Wi-Fi build of 9.x
- **WHEN** a controller `9.0.0.legacy` answers `$FF B 0` twice with `$NK` and the matching sequence id
- **THEN** the button is absent, `button_owned` is false and no warning is emitted

#### Scenario: Reply lost
- **WHEN** none of the attempts of `$FF B 0` gets an answer and `$GE` still shows the button enabled
- **THEN** the button is not absent, and the rules for a button that Nova does not own apply, except that a wake ends no user pause

#### Scenario: Button that stays with the controller
- **WHEN** `$FF B 0` is answered `$OK` three times and `$GE` still shows the button enabled
- **THEN** the button is not absent and the warning is emitted

#### Scenario: One false refusal
- **WHEN** a controller whose button stays its own refuses one `$FF B 0` by mistake, a gate pauses the charge, Nova restarts, and meanwhile a person wakes then stops the controller with the button
- **THEN** the pause was not offered, Nova reports "paused by Nova (user pause)" and sends no `$FE` before a resume

#### Scenario: Old or unknown version
- **WHEN** a controller `7.1.3`, or one with a version that Nova cannot read, refuses `$FF B 0`
- **THEN** the button is not absent

#### Scenario: Controller replaced or restarted
- **WHEN** the controller restarts after its button was found absent
- **THEN** the button is not absent until the command is refused again in the new sync generation

#### Scenario: Link cut and back
- **WHEN** a gate pause is in force, the link is cut and synced again, and `$FF B 0` is refused again
- **THEN** once Nova's pause is confirmed again, it is offered for a hand-over

#### Scenario: Every reply lost, then a new sync
- **WHEN** none of the attempts of `$FF B 0` gets an answer, and the link later syncs again
- **THEN** `$FF B 0` is sent again in the new sync generation, and two matching `$NK` make the button absent

### Requirement: No local wake without a button
A controller that reports an active state on its own during a user pause SHALL end that pause only if it is known to keep its button: it answered `$FF B 0` with `$OK` since Nova started and `$GE` still showed the button enabled. While the button is owned, absent or not known, the pause SHALL stay and `$FS` SHALL be sent again within 1000 ms, after the end of a command in progress.

#### Scenario: Wake during a user pause
- **WHEN** the button is absent, the user paused the charge and the controller reports state 0x03 on its own
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Wake before the button is known absent again
- **WHEN** the button was absent, the user paused the charge, the link is cut and synced again, and the controller reports an active state on its own before it has refused `$FF B 0` twice
- **THEN** the user pause stays and `$FS` is sent again

#### Scenario: Button kept, then found disabled
- **WHEN** the controller kept its button, the button is disabled at a later sync, the user pauses the charge and the controller reports an active state on its own
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

#### Scenario: Wake when every answer about the button was lost
- **WHEN** the button was absent, the user paused the charge, the link is cut and synced again, none of the attempts of `$FF B 0` gets an answer, and the controller wakes on its own 60000 ms later
- **THEN** the user pause stays and `$FS` is sent again within 1000 ms

### Requirement: A wake during a link cut ends no user pause
A wake of the controller that is reported before the link is synced again, or first read by that sync, SHALL NOT end a user pause, whether or not a sleep was reported before it in the same resync: it may be a controller restart that nobody saw. This applies to a resync after a link cut, after a controller reboot and after an installer command. The scenario "Local wake with a button that Nova does not own" applies to a synced link.

#### Scenario: Stop and wake in the same cut
- **WHEN** the link is down, the controller stops on its own and its `$AT FE` reaches Nova, then the controller wakes before the link is synced again
- **THEN** the user pause stays and `$FS` is sent after the sync

#### Scenario: Press after the cut
- **WHEN** a user pause was kept that way, the controller keeps its button, it sleeps again with the link synced, and a press then wakes it
- **THEN** the user pause ends and the status is "charging"

#### Scenario: Second restart in one resync
- **WHEN** the user paused the charge, the controller keeps its button and has no boot lock, its reboot is handled, Nova's `$FS` sent again is followed by `$AT FE`, and the controller restarts again with nothing received before the `$GS` that ends the resync, which shows state 0x03
- **THEN** the user pause stays and `$FS` is sent after the sync, with or without a link cut before the first reboot

#### Scenario: Wake in the resync after an installer command
- **WHEN** the user paused the charge, an installer command starts a resync, an `$AT FE` is received during it, and the `$GS` that ends it shows an active state
- **THEN** the user pause stays and `$FS` is sent after the sync
