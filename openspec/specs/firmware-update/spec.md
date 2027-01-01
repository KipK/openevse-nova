# firmware-update Specification

## Purpose

Defines how an installer replaces the running firmware over the local API: how an image is received and authorised, which images are accepted, when the boot slot is switched, what happens to charging, flash wear and control during an update, how a failed image is undone, and how Nova recognises its own pause after any restart.

## Requirements

### Requirement: Firmware upload is an installer-only raw-body request
The firmware SHALL accept a firmware image only as `POST /api/v1/installer/firmware` with an installer session or on an open Firmware page, `Content-Type: application/octet-stream` and a `Content-Length`. Other media types SHALL get 415, a missing length 411 `length_required`, and a missing or invalid session 401 while Firmware is not open. The 1024 B body bound of other routes SHALL NOT apply to this route.

#### Scenario: Upload without a session
- **WHEN** Firmware is not open and a client posts a valid image without a Bearer token
- **THEN** the response is 401 `unauthorized`, the connection is closed, and no flash operation runs

#### Scenario: Multipart upload
- **WHEN** an installer posts the image as `multipart/form-data`
- **THEN** the response is 415 `unsupported_media_type`, the connection is closed, and nothing is written

#### Scenario: Chunked upload
- **WHEN** an installer posts the image with `Transfer-Encoding: chunked` and no `Content-Length`
- **THEN** the response is 400 `invalid_body` and nothing is written

### Requirement: Every upload carries the installer PIN again
Except on an open Firmware page, an upload SHALL carry the installer PIN, base64-encoded, in the `Nova-Installer-Pin` header in addition to the session. A missing or undecodable header SHALL get 401 `pin_required`. A wrong PIN SHALL get 401 `wrong_pin` and count toward the same lockout as a login, and SHALL get 429 `locked_out` while that lockout or another PIN verification runs.

#### Scenario: Valid session without the PIN
- **WHEN** Firmware is not open and an installer with a valid session posts an image without the `Nova-Installer-Pin` header
- **THEN** the response is 401 `pin_required`, no failed attempt is counted, and nothing is written

#### Scenario: Wrong PIN
- **WHEN** an installer with a valid session posts an image with a wrong PIN
- **THEN** the response is 401 `wrong_pin`, one failed attempt is counted in the login lockout, and nothing is written

#### Scenario: Lockout shared with login
- **WHEN** failed logins have put the installer PIN into lockout and an installer posts an image with the right PIN
- **THEN** the response is 429 `locked_out` with `Retry-After`, and nothing is written

### Requirement: Refusals close the connection and start no flash operation
Every refusal of an upload SHALL discard the body bytes it read, close the connection, release the update latch, and start no further flash operation. A refusal before the body is streamed SHALL be answered once the 5 s request deadline has passed (the unread body is drained until then). A refusal during the body SHALL be answered at once, and the client may then see a connection reset.

#### Scenario: Refusal of a large body
- **WHEN** an installer without the PIN header starts sending a 1,848,192 B image
- **THEN** the 401 is written about 5 s after the request start, the connection is closed, and no flash operation runs

#### Scenario: Refusal during the body
- **WHEN** an image is refused 422 after 300,000 B were received
- **THEN** the answer is written at once, the connection is closed, no further flash operation starts, and `otadata` is unchanged

### Requirement: An upload has an idle bound and a total bound
An upload SHALL be aborted, with nothing switched, when no body byte arrives for 10 s, or when the whole upload has not finished within 300 s of its start.

#### Scenario: Stalled client
- **WHEN** a client stops sending in the middle of an image for 10 s
- **THEN** the update is aborted, `otadata` is unchanged, and a new upload is accepted afterwards

#### Scenario: Slow but steady client
- **WHEN** a client sends a 2,026,720 B image steadily over 120 s to a 16 MB layout
- **THEN** the upload is not cut by a timeout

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

### Requirement: Only one update runs at a time
The firmware SHALL run at most one firmware update at a time. A second upload SHALL get 409 `update_in_progress`, and an upload while a factory reset holds its latch SHALL get 503 `busy`. An upload SHALL take one of the long-lived connection slots that WebSocket clients use, under the same totals (at most 4, at most 1 through the access point).

#### Scenario: Second upload during an update
- **WHEN** an update is receiving data and another installer request posts an image
- **THEN** the second request gets 409 `update_in_progress` and the first update continues

#### Scenario: Upload with the long-lived slots full
- **WHEN** 4 WebSocket clients are connected and an installer posts an image
- **THEN** the response is 503 `too_many_clients`, and the connections kept for commands are unchanged

### Requirement: Updates start only from a confirmed image on an OTA layout
The firmware SHALL refuse an upload with 409 `ota_unavailable` when the OTA layout is not known yet, the partition table does not have exactly two OTA app slots, the target slot ends past the flash capacity, or the configuration storage is absent or read-only. It SHALL refuse with 409 `image_not_confirmed` unless the running image is confirmed: its `otadata` entry is valid, or undefined with no previous image, or `otadata` holds no live entry and the first slot runs.

#### Scenario: Unconfirmed entry states
- **WHEN** the entry that selects the running slot is undefined with a previous image, new, pending verification, or invalidated by this image
- **THEN** an upload is refused with 409 `image_not_confirmed`

#### Scenario: Upload right after an OTA boot
- **WHEN** an installer posts an image 10 s after a new image booted from an entry it invalidated itself
- **THEN** the response is 409 `image_not_confirmed` and nothing is written

#### Scenario: Upload after the image was marked valid
- **WHEN** the running image has been marked valid and an installer posts a valid Nova image with the PIN
- **THEN** the upload is accepted and written to the slot that is not running

#### Scenario: Read-only storage
- **WHEN** the configuration storage is read-only and an installer posts an image
- **THEN** the response is 409 `ota_unavailable` and nothing is written

#### Scenario: Upload before the OTA layout is known
- **WHEN** an installer posts an image before the firmware has read its OTA layout after boot
- **THEN** the response is 409 `ota_unavailable` and nothing is written

### Requirement: The image is validated before the boot slot is switched
The firmware SHALL switch the boot slot only if the image has the ESP image magic, 1 to 16 segments each of a length that is a multiple of 4, the running chip's id, a chip revision range that includes the running chip, an appended SHA-256, a valid checksum, a matching SHA-256, an app descriptor, and an image end equal to `Content-Length`. Otherwise it SHALL answer 422 `invalid_image` with the failing reason and leave `otadata` unchanged.

#### Scenario: Image for another chip
- **WHEN** an installer uploads an ESP32-S3 image to an ESP32 unit
- **THEN** the response is 422 `invalid_image` with reason `chip`, sent before any flash erase, and `otadata` is unchanged

#### Scenario: One corrupted byte
- **WHEN** an installer uploads a valid image with one byte flipped inside a segment
- **THEN** the response is 422 `invalid_image` with reason `checksum` or `sha256`, `otadata` is unchanged, and the running image keeps running

#### Scenario: Truncated image
- **WHEN** the client closes the connection after sending half of a valid image
- **THEN** the update is aborted, `otadata` is unchanged, and a new upload is accepted afterwards

#### Scenario: Trailing data after the image
- **WHEN** an installer uploads a valid image followed by 512 extra bytes, with `Content-Length` covering both
- **THEN** the response is 422 `invalid_image` with reason `length` and `otadata` is unchanged

#### Scenario: Chip revision too low
- **WHEN** the image header asks for a minimum chip revision above the running chip's revision
- **THEN** the response is 422 `invalid_image` with reason `chip_revision`, sent before any flash erase

### Requirement: The image must fit the target slot
The firmware SHALL refuse with 413 `image_too_large`, and the slot size in `max_bytes`, any upload whose `Content-Length` exceeds the size of the target slot read from the partition table, before any flash operation.

#### Scenario: Upstream 16 MB build on a 4 MB layout
- **WHEN** an installer posts a 2,026,720 B image to a unit whose OTA slots are 1,966,080 B
- **THEN** the response is 413 `image_too_large` with `max_bytes` 1966080 and nothing is written

#### Scenario: Same image on a 16 MB layout
- **WHEN** the same 2,026,720 B image, confirmed with no vehicle connected, is posted to a unit whose OTA slots are 6,553,600 B
- **THEN** the size check passes

### Requirement: Every written sector is read back
The firmware SHALL read back every sector it wrote and compare it with the received bytes before the switch. A flash error or a mismatch SHALL end the update with 503 `storage_error`, with no switch and no retry loop.

#### Scenario: Read-back mismatch
- **WHEN** a written sector reads back different from the bytes received
- **THEN** the response is 503 `storage_error`, `otadata` is unchanged, and the running image keeps running

### Requirement: Foreign images need an explicit confirmation
The firmware SHALL treat an image whose app descriptor does not name Nova as foreign, and SHALL accept it only when the request carries `confirm=foreign-image`. Without the confirmation it SHALL answer 409 `confirmation_required` before erasing any flash.

#### Scenario: Upstream image without confirmation
- **WHEN** an installer posts the upstream `openevse_wifi_v1.bin` image without `confirm=foreign-image`
- **THEN** the response is 409 `confirmation_required` and no flash sector was erased

#### Scenario: Upstream image with confirmation
- **WHEN** an installer posts the same image with `confirm=foreign-image` and no vehicle is connected
- **THEN** the image is written, validated and switched, the response is 202 with `foreign: true`, and the unit restarts into upstream

### Requirement: Foreign images are switched to only with no vehicle connected
The firmware SHALL switch to a foreign image only when a fresh controller reading shows no vehicle: state A (0x01) or sleeping (0xFE), in both cases with the EV-connected flag clear. A connected vehicle, or the EV-connected flag set in any state, SHALL get 409 `vehicle_connected`, and any other or stale state 409 `controller_state_unknown`. It SHALL check this when the image is identified and again just before the switch.

#### Scenario: Foreign image during a charge
- **WHEN** a vehicle is charging and an installer posts a confirmed upstream image
- **THEN** the response is 409 `vehicle_connected`, nothing is erased, and the charge continues

#### Scenario: Vehicle connected but not charging
- **WHEN** a vehicle is connected in state B and an installer posts a confirmed upstream image
- **THEN** the response is 409 `vehicle_connected` and nothing is erased

#### Scenario: Sleeping controller with a vehicle
- **WHEN** the controller sleeps (0xFE) with the EV-connected flag set and a confirmed upstream image is posted
- **THEN** the response is 409 `vehicle_connected`

#### Scenario: Vehicle plugged in during a foreign upload
- **WHEN** a confirmed upstream upload is in progress and a vehicle is plugged in before the last byte arrives
- **THEN** the response is 409 `vehicle_connected`, `otadata` is unchanged, and the unit does not restart

#### Scenario: State A with the EV-connected flag set
- **WHEN** the controller reports state A (0x01) with the EV-connected flag set and a confirmed upstream image is posted
- **THEN** the response is 409 `vehicle_connected` and nothing is erased

#### Scenario: Disabled controller
- **WHEN** the controller is disabled (0xFF) and a confirmed upstream image is posted
- **THEN** the response is 409 `controller_state_unknown` and nothing is erased

#### Scenario: Link down during a foreign upload
- **WHEN** the RAPI link is down when the confirmed upstream image is complete
- **THEN** the response is 409 `controller_state_unknown` and nothing is switched

### Requirement: The final vehicle check uses a reading taken after it began
The check just before a foreign switch SHALL ask the controller for a new state reading and SHALL use only the answer to a reading request sent after it began. Without such an answer within 1000 ms the answer SHALL be 409 `controller_state_unknown`, with nothing switched.

#### Scenario: Final check with only an old reading
- **WHEN** the last controller reading before the final check is 4000 ms old and shows state A, and no new reading arrives within 1000 ms
- **THEN** the response is 409 `controller_state_unknown` and nothing is switched

#### Scenario: Final check with a reply to a request sent before it
- **WHEN** a periodic state request was sent just before the final check began and its answer, showing state A, arrives just after, and no answer to a request sent after the check began arrives within 1000 ms
- **THEN** the response is 409 `controller_state_unknown` and nothing is switched

#### Scenario: Final check with a fresh reading
- **WHEN** the final check asks for a reading and the controller answers state A within 1000 ms
- **THEN** the switch proceeds

### Requirement: The restart follows a switch whatever the client does
Once the boot slot is switched, the firmware SHALL request its restart within 3000 ms whatever the client does, while still storing configuration changes until the restart, and SHALL refuse a factory reset with 503 `busy` from the switch until the restart.

#### Scenario: Client gone after the last byte
- **WHEN** the client closes its connection right after sending the last byte of a valid image
- **THEN** the unit switches and requests its restart within 3000 ms of the switch, then restarts after the restart's own waits

#### Scenario: Off in the restart window
- **WHEN** a user sets mode Off 1000 ms after the switch, while the 202 is still being written
- **THEN** the Off is stored before the restart and the new image boots with mode Off

#### Scenario: Factory reset after the switch
- **WHEN** an installer requests a factory reset after the switch and before the restart
- **THEN** the response is 503 `busy`, and the restart is not delayed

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

### Requirement: Control keeps running during an update
Every update erase and every update write of at most 1024 B SHALL be spaced and preceded by a completed control turn, as for configuration stores. Every update read SHALL be at most 1024 B, held as other run-time reads are. The gap between two RAPI frames SHALL stay below the link reply timeout (2000 ms) during an update.

#### Scenario: Upload with a polling link
- **WHEN** a 935,312 B Nova image is uploaded while the link polls the controller
- **THEN** no RAPI frame gap reaches 2000 ms, the link never goes down, and no heartbeat pulse is missed

### Requirement: An update writes only what it must
An update SHALL erase only the sectors of the target slot that the image covers, each once, plus one `otadata` sector for the switch. It SHALL never write the running slot, the `nvs` partition, the partition table or the bootloader.

#### Scenario: Flash outside the image range
- **WHEN** a 935,312 B image is installed into a 1,966,080 B slot
- **THEN** 229 slot sectors and one `otadata` sector are erased, every other byte of the flash (the `nvs` partition and the running slot included) reads back unchanged until the restart, and the rest of the target slot is not erased

### Requirement: The switch never damages the active boot entry
The firmware SHALL switch by writing a new `otadata` entry, which selects the target slot in the undefined state (`0xFFFFFFFF`), into the `otadata` sector that does not hold the active entry. It SHALL read the entry back and then restart. A restart requested during that write SHALL wait until the read-back.

#### Scenario: Power cut during the otadata write
- **WHEN** power is cut while the new `otadata` entry is being erased or written
- **THEN** the next boot starts the previous image from the untouched active entry

#### Scenario: Power cut during the slot write
- **WHEN** power is cut while the image is being written to the inactive slot
- **THEN** the next boot starts the previous image and `otadata` is unchanged

#### Scenario: Restart request during the switch
- **WHEN** an installer restart is requested while the new `otadata` entry is between its erase and its read-back
- **THEN** the restart waits until the read-back, and the next boot starts the new image

### Requirement: A failed switch never leaves otadata in doubt
If any call of the switch fails once its `otadata` erase has begun, the firmware SHALL erase that sector again and read it back blank before releasing the update, with no restart. If that fails, it SHALL treat the update as switched and request the restart at once.

#### Scenario: Switch write fails after the otadata erase
- **WHEN** the new `otadata` entry is erased and written, and the write or its read-back fails
- **THEN** the firmware erases that `otadata` sector again and reads it back blank, the response is 503 `storage_error`, nothing is switched, no restart follows, and a factory reset or a new upload is accepted again

#### Scenario: Restore of otadata fails
- **WHEN** a switch call failed and the erase of that `otadata` sector again fails, or its read-back is not blank
- **THEN** the response is 503 `storage_error`, the update counts as switched (a factory reset is refused with 503 `busy`), and the restart is requested at once

### Requirement: A new image that does not confirm itself is rolled back
A new Nova image SHALL roll itself back, whatever the bootloader supports. Early in its first boot after a switch it SHALL write the invalid state over its own `otadata` entry's state word when a previous image would boot instead, and the valid state only at the healthy-start mark (30 s). Both are word writes that clear bits, with no erase. A panic, a watchdog reset or a power cut between them SHALL boot the previous image, which SHALL report that the last update failed.

#### Scenario: Crash during the first 30 s
- **WHEN** a Nova image that panics 10 s after boot is installed over a Nova image, under a bootloader with no rollback of its own
- **THEN** it boots once, invalidates its entry, and the reset boots the previous image, which keeps its configuration, reports that the last update failed, and accepts a new upload once it is confirmed

#### Scenario: Power cut during the first 30 s
- **WHEN** power is cut 15 s after a new image booted, and the unit is powered again
- **THEN** the previous image boots, its `otadata` entry is untouched, and the state carries the warning `last_update_failed`

#### Scenario: Healthy image
- **WHEN** a valid Nova image boots and runs healthy for 30 s
- **THEN** its `otadata` entry reads back valid by a word write with no erase, and a reset boots it again

#### Scenario: Old image reports the failed update
- **WHEN** the previous image has booted after a fallback
- **THEN** its state document carries the warning `last_update_failed`, and a later successful update clears it

#### Scenario: Entry left new by a bootloader without rollback
- **WHEN** the running image's entry is in the new state (an upstream update built with rollback, under a bootloader that did not move it) and a previous image exists
- **THEN** the image rewrites the entry as invalid early in boot, marks it valid in place at 30 s, and a reset before 30 s boots the previous image

#### Scenario: Nothing to fall back to
- **WHEN** the running image's entry is undefined and the other entry selects the same slot, or the previous slot holds no image header
- **THEN** the image writes nothing early in boot

### Requirement: A normal boot writes nothing to otadata
Only the first boot after a switch SHALL write `otadata`: the invalid state early in boot and the valid state at 30 s. A boot whose entry is already valid, or whose `otadata` holds no entry for the running slot, SHALL perform no flash write and no erase of `otadata` on the boot path or at the mark.

#### Scenario: Normal boot writes nothing to otadata
- **WHEN** a unit boots from an `otadata` entry that is valid and runs for 45 s
- **THEN** `otadata` and every other flash byte outside the configuration storage are unchanged

#### Scenario: Blank otadata: nothing written
- **WHEN** a unit boots with no `otadata` entry for the running slot (the bundled bootloader initialises it, or none exists)
- **THEN** the image writes nothing to `otadata`

### Requirement: Update progress is visible to every client
While an update runs, the state document SHALL carry `firmware_update` with `received_bytes` and `total_bytes`, and SHALL carry `null` otherwise. A change of it SHALL trigger a WebSocket state message under the existing rate limit. A successful upload SHALL answer 202 with the image's `project`, `version` and `foreign` flag.

#### Scenario: Second client watches an update
- **WHEN** an update has received 400,000 of 935,312 B and another client reads `/api/v1/state`
- **THEN** `firmware_update` reads `received_bytes` 400000 or more and `total_bytes` 935312

#### Scenario: WebSocket client during an update
- **WHEN** a WebSocket client is connected while an update receives data
- **THEN** it receives state messages with a growing `firmware_update.received_bytes`, at most one per 1000 ms

#### Scenario: No update
- **WHEN** no update runs
- **THEN** `firmware_update` is `null`

### Requirement: The state shows the controller's stored maximum
The state document SHALL carry `limits.controller_max_ma`, the controller's stored maximum current, or `null` when it has not been read, so that the foreign-image confirmation can show it next to the installer maximum.

#### Scenario: Controller maximum read
- **WHEN** the controller reports a stored maximum of 32 A
- **THEN** `limits.controller_max_ma` reads 32000 and `limits.installer_max_ma` reads Nova's installer maximum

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

### Requirement: A pause of Nova's own leaves a hand-over note
While the charging core offers its pause for a hand-over (`charge-control`, "Nova hands over only a confirmed gate pause"), the firmware SHALL keep the hand-over note set in RTC slow memory, whatever restart may follow. It SHALL clear the note in the same step as the input that ends the offer, before it sends any frame or answers any command. The note SHALL cost no flash write.

#### Scenario: Update with the controller held by the update only
- **WHEN** a held Nova upload completes, the controller sleeps with a vehicle in state B only because of the update gate, and the unit restarts into the new image
- **THEN** the new image reports "paused by Nova", sends no `$FE` within 30000 ms of its start nor before every gate has stayed open for the resume dwell, then sends one `$FE`, and the vehicle charges

#### Scenario: Update with no vehicle
- **WHEN** a held Nova upload completes with the controller asleep in state A
- **THEN** the new image wakes the controller with one `$FE` after the minimum off time and the dwell, and the controller reports state 0x01

#### Scenario: User paused during the upload
- **WHEN** the user paused the charge during a held upload that then completes
- **THEN** there is no note, and the new image reports the sleeping controller as "paused by Nova (user pause)" and sends no `$FE` until a resume

#### Scenario: Link down at the restart
- **WHEN** the link is down when the unit restarts after a switch
- **THEN** there is no note, and the new image holds a sleeping controller as a user pause

#### Scenario: Installer restart after the switch
- **WHEN** an installer restart is requested after the switch of a held Nova upload and before the switch's own restart
- **THEN** that restart waits as an unattended restart, and the note follows the same rule as for the switch's own restart

#### Scenario: Crash during an upload
- **WHEN** the firmware panics during a held upload while the controller sleeps only because of the update gate, confirmed by a reading, and `otadata` is not yet written
- **THEN** the next boot finds a valid note, reports "paused by Nova", or "disconnected" without a vehicle, and sends one `$FE` after the minimum off time and the dwell

#### Scenario: Button not owned at the restart
- **WHEN** a held Nova upload completes while the controller sleeps for the update gate only, and the controller has a button that Nova does not own
- **THEN** there is no note, and the new image reports the sleeping controller as "paused by Nova (user pause)"

#### Scenario: Update on a controller without a button
- **WHEN** a held Nova upload completes while the controller, whose button is absent, sleeps for the update gate only
- **THEN** the new image reports "paused by Nova" and sends one `$FE` after the minimum off time and the dwell

#### Scenario: Foreign-confirmed switch leaves no note
- **WHEN** an upload with `confirm=foreign-image` switches and the unit restarts
- **THEN** the note is cleared before `otadata` is written, and stays clear

#### Scenario: Installer restart during a load shedding stop
- **WHEN** an installer restarts the unit during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Panic during a load shedding stop
- **WHEN** the firmware panics on either core during a load shedding stop confirmed by the controller
- **THEN** the next boot logs a valid note, and the charge resumes without a user once shedding allows it

#### Scenario: Control loop hung during a load shedding stop
- **WHEN** the control loop stops making progress during a load shedding stop and the watchdog resets the unit
- **THEN** the next boot logs a valid note

#### Scenario: User pause just before a crash
- **WHEN** a pause command is answered 200 during a load shedding stop and the firmware panics right after
- **THEN** the next boot finds no note and reports "paused by Nova (user pause)"

### Requirement: The hand-over note names the entry of the next boot
The hand-over note SHALL be three words: a fixed magic, a number, and the complement of the magic XOR that number. The number SHALL be the sequence of the `otadata` entry the running image booted from or, once an update that held the charger switches, the sequence that switch writes.

#### Scenario: Note written after a held update
- **WHEN** a held Nova upload's switch wrote the `otadata` sequence 7 and the pause is still offered
- **THEN** the note reads the magic, 7, and the complement of the magic XOR 7

#### Scenario: Note without a switch
- **WHEN** an image that booted from the `otadata` sequence 6 holds a confirmed gate pause
- **THEN** the note names 6

#### Scenario: Unit flashed over USB
- **WHEN** a unit flashed over USB with a blank `otadata`, in which the bootloader wrote the sequence 1, panics during a confirmed gate pause
- **THEN** the note names 1 and the next boot finds it valid

### Requirement: No hand-over note while a command is on its way
The firmware SHALL clear the hand-over note before it hands any command to the charging core, and SHALL NOT set it while a command is queued and not yet applied.

#### Scenario: Restart that gives up with a command not yet published
- **WHEN** a restart gives up at its bound while a pause command that the charging core applied is not yet in a published snapshot
- **THEN** there is no note

#### Scenario: Restart with a command still queued
- **WHEN** the unit restarts while a user command is queued and not yet applied
- **THEN** there is no note

#### Scenario: Control loop hung with a command queued
- **WHEN** the control loop hangs during a gate pause, a client then sends a pause command, and the watchdog resets the unit
- **THEN** the next boot finds no note and sends no `$FE` until a resume

### Requirement: Every boot reads and clears the hand-over note
At every boot the firmware SHALL read the hand-over note and the reset cause and clear the note right after the chip's initialisation, before any other step. A note SHALL be valid only if the reset cause is 3 (software) or 7 (watchdog), its magic and its check word match, and it names the entry this boot came from. A valid note SHALL be passed to the charging core as its start hint, before the RAPI link can send a frame.

#### Scenario: Power-on
- **WHEN** the unit is powered on
- **THEN** the note reads as zero and no hand-over by the note applies; for a started charge see `manual-start`, "A dip that restarts only Nova does not hold a started charge"

#### Scenario: Note used by one boot only
- **WHEN** a boot found a valid note and the unit resets again before a new one was set
- **THEN** the next boot finds no valid note

#### Scenario: Crash before the note is judged
- **WHEN** a boot finds a correct note and crashes before it knows which `otadata` entry it came from
- **THEN** the next boot finds no note, and a sleeping controller is "paused by Nova (user pause)"

#### Scenario: Stale note after a downgrade
- **WHEN** a held Nova upload installs an older Nova image that neither reads nor clears the note, the user later pauses the charge, and an update back to a Nova image with the hand-over switches with no power cycle in between
- **THEN** the new image finds the note's sequence different from its own `otadata` entry, treats the sleeping controller as "paused by Nova (user pause)", and sends no `$FE` until a resume

#### Scenario: Another reset cause
- **WHEN** the reset cause is neither 3 nor 7, and the words still hold a correct note
- **THEN** the note is not accepted, and a sleeping controller is "paused by Nova (user pause)", except for a started charge after cause 1 or 15 (`manual-start`)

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

### Requirement: No hand-over note for an unknown entry
There SHALL be no hand-over note when `otadata` cannot be read, when no entry of it selects the running slot, nor after a switch that took no hold. At every switch the note SHALL be cleared before `otadata` is written.

#### Scenario: New image rolled back
- **WHEN** a new image that booted from the sequence 7 crashes before its mark, and the bootloader boots the previous image from the sequence 6
- **THEN** a note that names 7 is not accepted, and the sleeping controller is "paused by Nova (user pause)"

#### Scenario: Crash while the switch writes otadata
- **WHEN** the unit resets after a held update's switch began and before its `otadata` entry is complete, and the previous image boots from its own entry
- **THEN** no note that names the new entry is accepted

### Requirement: An update over storage of an earlier format is not kept
A new image that starts over storage whose intact records are all of an earlier format SHALL NOT mark itself valid, SHALL write and erase no record, and SHALL leave the return to the previous image to the next restart.

#### Scenario: Update on a unit that was not converted
- **WHEN** a new image is installed over the air on a unit whose records are of an earlier format, and the unit restarts after more than 30 s
- **THEN** the image did not permit charging and was not marked valid, the records are unchanged, and the previous image starts

#### Scenario: Off on a unit that was not converted
- **WHEN** a user chooses mode Off while that image runs, and the unit restarts
- **THEN** the change was reported as not saved, and the previous image starts in the mode stored before the update

### Requirement: An unconfirmed image writes only what the previous image reads
Until the running image is marked valid, the firmware SHALL write a configuration record only of a kind and a format version that every image it may roll back to can read, and SHALL defer or refuse any other write. On writable storage, a change to mode Off SHALL never wait for the mark. The previous image SHALL ignore an option it does not know in such a record.

#### Scenario: Change during the first 30 s
- **WHEN** a user changes the permanent limit 5 s after a new image booted, before its mark, and the image rolls back after the write
- **THEN** the previous image reads the new limit

#### Scenario: Absent record of a new kind before the mark
- **WHEN** an unconfirmed image would create a record of a kind or version the previous image cannot read
- **THEN** that write waits until the image is marked valid or is refused, and a rollback before then finds no such record

#### Scenario: Off before the mark
- **WHEN** mode Off is chosen with a schedule and a session limit set, before the mark, and the image then rolls back
- **THEN** the previous image starts in mode Off with the schedule, the session limit and the stored limits, and no warning about lost user settings

### Requirement: An upload on an open Firmware page needs no password
While Firmware is an open page, an upload SHALL need neither the session nor the `Nova-Installer-Pin` header, and SHALL NOT read them, with `confirm=foreign-image` or without. Every other check SHALL stay, the confirmation and the vehicle checks included.

#### Scenario: Nova image on an open page
- **WHEN** Firmware is open, no vehicle charges, and a client without a token posts a Nova image
- **THEN** the image is written, validated and switched, and the response is 202

#### Scenario: Another firmware on an open page
- **WHEN** Firmware is open, no vehicle is connected, and a client without a token posts an upstream image with `confirm=foreign-image`
- **THEN** the image is written, validated and switched, and the response is 202

#### Scenario: Another firmware with a vehicle
- **WHEN** Firmware is open, a vehicle is connected, and a client without a token posts an upstream image with `confirm=foreign-image`
- **THEN** the response is 409 `vehicle_connected` and nothing is switched

#### Scenario: Another firmware without the confirmation
- **WHEN** Firmware is open and a client without a token posts an upstream image without `confirm=foreign-image`
- **THEN** the response is 409 "confirmation_required" and no flash sector was erased

#### Scenario: Lockout
- **WHEN** Firmware is open and wrong passwords have put the login into lockout
- **THEN** an upload is still accepted
