## ADDED Requirements

### Requirement: Nova images are refused during a charge
The firmware SHALL refuse an upload with 409 `charge_in_progress` when the latest charger snapshot, within its maximum age and with the link up, shows status `charging`. Such a refusal SHALL count no failed PIN attempt and start no flash operation. A stale snapshot, a link that is not up, or any other status SHALL NOT refuse the upload.

#### Scenario: Upload during a charge
- **WHEN** the controller charges in state 0x03 on a fresh reading and an installer posts a valid Nova image with the PIN
- **THEN** the response is 409 `charge_in_progress`, nothing is written, no `$FS` is sent, and the charge continues

#### Scenario: Vehicle connected but not charging
- **WHEN** a vehicle is connected in state 0x02 and an installer posts a valid Nova image
- **THEN** the upload is accepted and held as an update hold

#### Scenario: Charger paused by the user
- **WHEN** the user paused the charge and the controller sleeps with a vehicle connected
- **THEN** a valid Nova upload is accepted

#### Scenario: Link down at admission
- **WHEN** the RAPI link is down and an installer posts a valid Nova image
- **THEN** the upload is accepted with the full heap reserve, and the hold acts once the link is up again

### Requirement: The charge check runs before and after the PIN
The firmware SHALL check for a charge with the cheap admission checks before the PIN check, and again on the latest snapshot right after the PIN matched, before the update hold is raised.

#### Scenario: Charge starts during the PIN check
- **WHEN** the controller reports state 0x02 at admission and state 0x03 on the snapshot read right after the PIN matched
- **THEN** the response is 409 `charge_in_progress`, no failed attempt is counted, the hold is not raised, and nothing is written

### Requirement: A Nova update holds the charger paused
From the end of its PIN and charging checks until it ends, an upload without `confirm=foreign-image` SHALL hold the permission gate `firmware_update` closed. From the switch it SHALL keep the hold until the restart.

#### Scenario: Vehicle plugged in during an upload
- **WHEN** a Nova upload is in progress with the controller asleep through the hold, and a vehicle is plugged in
- **THEN** the controller stays asleep with the EV-connected flag set, no `$FE` is sent, no charge starts, and the update continues

#### Scenario: Controller in state A when the hold starts
- **WHEN** the controller is in state 0x01 and a valid Nova upload passes its PIN check
- **THEN** `$FS` is the next control frame and the state shows `closed_gates` containing `firmware_update`

### Requirement: The update hold is released on every end before the switch
The update hold SHALL be released in the same step as the update latch on every end before the switch: a refusal, an error, a stalled or timed-out body, an invalid image, a flash error, a restored switch, or a client gone.

#### Scenario: Client gone during the body
- **WHEN** the client closes the connection after 300000 B of a held upload
- **THEN** the latch and the hold are released together, `otadata` is unchanged, and `$FE` is sent only after every gate has stayed open for the resume dwell and the minimum off time has passed

#### Scenario: Invalid image releases the hold
- **WHEN** a held upload ends with 422 `invalid_image`
- **THEN** the hold is released and Nova resumes its own pause by the resume rules

#### Scenario: User pause kept after a failed upload
- **WHEN** the user paused the charge during a held upload and the upload then fails
- **THEN** no `$FE` is sent until the user resumes

### Requirement: Foreign-confirmed uploads take no hold
An upload with `confirm=foreign-image` SHALL take no update hold. Its switch SHALL require the no-vehicle final check of foreign images whatever image it carries.

#### Scenario: Foreign-confirmed upload carrying a Nova image
- **WHEN** an installer posts a Nova image with `confirm=foreign-image` and a vehicle is plugged in before the last byte
- **THEN** no hold is taken, the response is 409 `vehicle_connected`, and nothing is switched

### Requirement: The restart after a Nova update leaves a hand-over note
Every restart SHALL write the hand-over note in RTC slow memory at its last check, with no wait before the reset, whether it settled or gave up at its bound. It SHALL write the note only after a switch by an upload that held the charger, on a snapshot at most 1000 ms old that shows the charger paused by Nova for a closed gate with the controller button owned by Nova, and SHALL write all three words zero otherwise.

#### Scenario: Update with the controller held by the update only
- **WHEN** a held Nova upload completes, the controller sleeps with a vehicle in state B only because of the update gate, and the unit restarts into the new image
- **THEN** the new image reports "paused by Nova", sends no `$FE` within 30000 ms of its start nor before every gate has stayed open for the resume dwell, then sends one `$FE`, and the vehicle charges

#### Scenario: Update with no vehicle
- **WHEN** a held Nova upload completes with the controller asleep in state A
- **THEN** the new image wakes the controller with one `$FE` after the minimum off time and the dwell, and the controller reports state 0x01

#### Scenario: User paused during the upload
- **WHEN** the user paused the charge during a held upload that then completes
- **THEN** no note is written, and the new image reports the sleeping controller as "paused externally" and sends no `$FE` until a resume

#### Scenario: Link down at the restart
- **WHEN** the link is down at the last check of the restart after a switch
- **THEN** no note is written, and a sleeping controller is an external stop for the new image

#### Scenario: Installer restart after the switch
- **WHEN** an installer restart is requested after the switch of a held Nova upload and before the switch's own restart
- **THEN** that restart waits as an unattended restart, and the note is written by the same rule as for the switch's own restart

#### Scenario: Crash during an upload
- **WHEN** the firmware panics during a held upload while the controller sleeps
- **THEN** no note is written, and the next boot reports the controller as "paused externally"

#### Scenario: Button not owned at the restart
- **WHEN** a held Nova upload completes while the controller sleeps for the update gate only, and the controller button is not owned by Nova at the restart's last check
- **THEN** no note is written, and the new image reports the sleeping controller as "paused externally"

#### Scenario: Foreign-confirmed switch leaves no note
- **WHEN** an upload with `confirm=foreign-image` switches and the unit restarts
- **THEN** the three words are written zero

### Requirement: The hand-over note needs a confirmed pause
The restart SHALL write the hand-over note only if its snapshot shows Nova's pause confirmed by a state reading of the sleeping controller received after the controller accepted Nova's latest `$FS`.

#### Scenario: No note for an external stop after a refused resume
- **WHEN** the controller sleeps for an external stop, the controller refuses the user's resume (`$NK`), and a held Nova upload's `$FS` reaches the sleeping controller and the unit restarts before the next state reading
- **THEN** no note is written, and the new image reports the sleeping controller as "paused externally"

### Requirement: The hand-over note names its switch
The hand-over note SHALL be three words: a fixed magic, the `otadata` sequence that the update's switch wrote, and the bitwise complement of the magic XOR that sequence.

#### Scenario: Note written after a held update
- **WHEN** a held Nova upload's switch wrote the `otadata` sequence 7 and its restart meets the hand-over conditions
- **THEN** the note reads the magic, 7, and the complement of the magic XOR 7

### Requirement: The hand-over note needs every command in its snapshot
The restart SHALL write the hand-over note only if every command the charging core applied is in a published snapshot and no command is queued and not yet applied, both read before the snapshot the note is decided on.

#### Scenario: Restart that gives up with a command not yet published
- **WHEN** the restart after a held Nova upload's switch gives up at its bound while a command applied by the charging core is not yet in a published snapshot
- **THEN** the three words are written zero

#### Scenario: Restart with a command still queued
- **WHEN** the restart after a held Nova upload's switch reaches its last check while a user command is queued and not yet applied
- **THEN** the three words are written zero

### Requirement: Every boot reads and clears the hand-over note
At every boot the firmware SHALL read the hand-over note and clear it before the charging core is created and before the RAPI link can send a frame. A note SHALL be valid only if its magic and its check word match and its sequence is that of the `otadata` entry this boot came from. A valid note SHALL be passed to the charging core as its start hint.

#### Scenario: Power-on
- **WHEN** the unit is powered on
- **THEN** the note reads as zero and no hand-over applies

#### Scenario: Note used by one boot only
- **WHEN** a boot found a valid note and the unit resets again before any new switch
- **THEN** the next boot finds no valid note

#### Scenario: Stale note after a downgrade
- **WHEN** a held Nova upload installs an older Nova image that neither reads nor clears the note, the user later pauses the charge, and an update back to a Nova image with the hand-over switches with no power cycle in between
- **THEN** the new image finds the note's sequence different from its own `otadata` entry, treats the sleeping controller as "paused externally", and sends no `$FE` until a resume

### Requirement: A restart into a new image during a charge behaves as the installer restart
When a Nova update switches while the controller charges (an upload accepted with the link down, whose hold could not act), the restart that follows SHALL behave as the installer restart does.

#### Scenario: Update accepted with the link down during a charge
- **WHEN** a Nova upload is accepted with the link down while the controller charges at 16000 mA, and the link stays down until the restart
- **THEN** the unit restarts after the 202, the new image resyncs without a heartbeat pulse, and the controller current stays at or below 16000 mA until the new image applies its own target

#### Scenario: New image that resets before its first target during a charge
- **WHEN** the new Nova image resets, boot after boot, before it sets its first target and before its early invalidating write, while the controller charges
- **THEN** none of its boots sends a heartbeat pulse, and the controller falls back to 6000 mA within 30 s of the last pulse

### Requirement: An upload waits for a proof of its hold
An upload SHALL wait at most 3000 ms after raising its hold for a charger snapshot that shows this upload's hold and a reading of the sleeping controller. That reading must be received after the hold was applied, while Nova's latest run command is a `$FS` the controller accepted. Once the snapshot shows the hold, the upload SHALL ask for one state reading. Without such a snapshot by then, the hold SHALL count as not proven.

#### Scenario: Hold proven in state A
- **WHEN** the controller is in state 0x01 on a live link and a Nova upload raises its hold
- **THEN** the hold is proven within 3000 ms

#### Scenario: Hold proven with the controller already paused by Nova
- **WHEN** the mode is Off, the controller sleeps after Nova's accepted `$FS`, and a Nova upload raises its hold
- **THEN** the hold is proven within 3000 ms

#### Scenario: Hold not proven with the link down
- **WHEN** the link is down when a Nova upload raises its hold
- **THEN** the upload goes on after 3000 ms with the hold not proven

### Requirement: A proven hold leaves the hot read-cache lines free
With a proven hold, the upload's heap rule SHALL leave the read-cache hot reserve and the cache slot table free, without the 24 hot lines. Without a proven hold it SHALL also leave the 24 hot lines free.

#### Scenario: Upload beside three event streams with the hold proven
- **WHEN** 3 WebSocket clients are connected to a station unit, no other request is in flight, the controller is in state A on a live link, and an installer posts a valid Nova image
- **THEN** the upload is accepted and runs, and the free heap stays at or above 32768 B

#### Scenario: Upload beside three event streams under other traffic
- **WHEN** 3 WebSocket clients are connected to a station unit with the hold proven and other requests in flight leave free heap under the upload's need
- **THEN** the response is 503 `busy`, the streams stay open, the hold is released and the unit does not reset

#### Scenario: Upload with the hold not proven
- **WHEN** the link is down and free heap covers the work block and the read-cache hot reserve but not the 24 hot lines
- **THEN** the response is 503 `busy`, the hold is released and nothing is written

### Requirement: The restart after a switch waits as an unattended restart
Once the update is switched, every restart, the switch's own and an installer restart alike, SHALL wait for pending configuration stores as an unattended restart does.

#### Scenario: Off after the switch under a starved cache
- **WHEN** an update admitted with a proven hold has switched, the cache has fewer than 24 hot lines, and the user sets mode Off before the restart
- **THEN** the restart waits until the Off is stored, and the new image boots with mode Off

## MODIFIED Requirements

### Requirement: The image is streamed without a full-image buffer
The firmware SHALL write the image to the inactive OTA slot as it arrives, holding at most one 4096 B sector of it in RAM. It SHALL refuse an upload with 503 `busy` unless the free heap left after its work block still covers the read-cache hot reserve and the cache slot table, plus the 24 hot read-cache lines unless the update hold is proven. Every later heap check of the same upload SHALL use the reserve chosen when its work block was taken.

#### Scenario: Image larger than free RAM
- **WHEN** an installer uploads a 1,848,192 B image to a unit with about 105 KB of free heap
- **THEN** the upload completes, the free heap drops only by the update's work block and its request state, and both are freed when the update ends

#### Scenario: Heap too low for an update
- **WHEN** free heap minus the work block would fall below the read-cache hot reserve plus the cache slot table
- **THEN** the response is 503 `busy` and nothing is written

#### Scenario: Held upload keeps its reserve at its first sector
- **WHEN** an upload with a proven hold took its work block with the free heap covering the held reserve but not the full reserve
- **THEN** its first sector is written and the update is not refused with 503 `busy`

#### Scenario: Heap too low for an update without a proven hold
- **WHEN** the update hold is not proven and free heap minus the work block would fall below the read-cache hot reserve plus its hot lines and the slot table
- **THEN** the response is 503 `busy` and nothing is written

### Requirement: An Off during an update is stored within the configuration bound
The firmware SHALL serve every due configuration store between any two flash calls of an update (each erase, each write, each read-back). A user change to Off made during an update SHALL be stored within 1000 ms (target 800 ms) while the store has its 24 hot read-cache lines, as without an update. Under an update admitted with a proven hold, a store with fewer lines SHALL meet the low-heap bound of the configuration storage instead.

#### Scenario: Off during an update
- **WHEN** an update is writing the slot, the store has its 24 hot lines, and a user sets mode Off
- **THEN** the Off is stored within 1000 ms of the command, and the update continues afterwards

#### Scenario: Off just before the switch
- **WHEN** a user sets mode Off while the last sector of an update is being written
- **THEN** the Off is stored before the `otadata` erase, the restart after the switch waits until it is stored, and the new image boots with mode Off

#### Scenario: Off during a held update with a starved cache
- **WHEN** an update admitted with a proven hold is writing the slot, the store that runs collects a page with no hot line, and a user sets mode Off
- **THEN** the controller stays paused, and the Off is stored within 5000 ms of the command

## REMOVED Requirements

### Requirement: Nova images may be installed during a charge
**Reason**: Owner decision 2026-12-19. A Nova upload is refused while a charge is in progress, and a held update keeps the charger paused until its restart, so an update no longer restarts into a charge it allowed.
**Migration**: Wait for the charge to end, or pause it, then upload. The behaviour of a restart that still finds a charge (an upload accepted with the link down) moves to "A restart into a new image during a charge behaves as the installer restart".
