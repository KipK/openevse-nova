# Spec Delta

## Purpose

Defines how an installer replaces the running firmware over the local API: how an image is received, which images are accepted, when the boot slot is switched, what happens to charging, flash wear and control during an update, and how a failed image is undone.

## ADDED Requirements

### Requirement: Firmware upload is an installer-only raw-body request
The firmware SHALL accept a firmware image only as `POST /api/v1/installer/firmware` with an installer session, `Content-Type: application/octet-stream` and a `Content-Length`. Other media types SHALL get 415, a missing length 411 `length_required`, and a request without a valid session 401, with nothing written to flash. The 1024 B body bound of other routes SHALL NOT apply to this route.

#### Scenario: Upload without a session
- **WHEN** a client posts a valid image without a Bearer token
- **THEN** the response is 401 `unauthorized`, the connection is closed without reading the body, and no flash operation runs

#### Scenario: Multipart upload
- **WHEN** an installer posts the image as `multipart/form-data`
- **THEN** the response is 415 `unsupported_media_type` and nothing is written

#### Scenario: Chunked upload
- **WHEN** an installer posts the image with `Transfer-Encoding: chunked` and no `Content-Length`
- **THEN** the response is 400 `invalid_body` and nothing is written

### Requirement: The image is streamed without a full-image buffer
The firmware SHALL write the image to the inactive OTA slot as it arrives, holding at most one 4096 B flash sector of it in RAM, and SHALL refuse an upload with 503 `busy` when that buffer cannot be allocated above the HTTP heap floor.

#### Scenario: Image larger than free RAM
- **WHEN** an installer uploads a 1,848,192 B image to a unit with about 105 KB of free heap
- **THEN** the upload completes and the free heap never drops by more than the sector buffer and the parser state (about 4.5 KB) because of it

### Requirement: Only one update runs at a time
The firmware SHALL run at most one firmware update at a time. A second upload SHALL get 409 `update_in_progress`, and an upload while a factory reset holds its latch SHALL get 503 `busy`. An upload SHALL count against the long-lived connection budget of its interface, so that the connections kept for commands are unchanged.

#### Scenario: Second upload during an update
- **WHEN** an update is receiving data and another installer request posts an image
- **THEN** the second request gets 409 `update_in_progress` and the first update continues

#### Scenario: Upload with the long-lived budget full
- **WHEN** 3 WebSocket clients are connected on the station interface and an installer posts an image there
- **THEN** the response is 503 `too_many_clients`, and 4 HTTP connections stay available for commands

### Requirement: Updates start only from a confirmed image
The firmware SHALL refuse an upload with 409 `image_not_confirmed` unless the slot that `otadata` selects is the running slot and its state is valid or undefined (blank `otadata` with the first slot running counts as confirmed), or when the partition table does not have exactly two OTA app slots.

#### Scenario: Upload right after an OTA boot
- **WHEN** an installer posts an image 10 s after a new image booted in the pending-verify state
- **THEN** the response is 409 `image_not_confirmed` and nothing is written

#### Scenario: Upload after the image was marked valid
- **WHEN** the running image has been marked valid and an installer posts a valid Nova image
- **THEN** the upload is accepted and written to the slot that is not running

### Requirement: The image is validated before the boot slot is switched
The firmware SHALL switch the boot slot only if the image has the ESP image magic, a segment count of 1 to 16, the running chip's id, a chip revision range that includes the running chip, an appended SHA-256, a valid checksum, a matching SHA-256, an app descriptor, and an image end equal to `Content-Length`. Otherwise it SHALL answer 422 `invalid_image` with the failing reason and leave `otadata` unchanged.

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
The firmware SHALL refuse with 413 `image_too_large` and the slot size in `max_bytes`, before reading the body, any upload whose `Content-Length` exceeds the size of the target slot read from the partition table.

#### Scenario: Upstream 16 MB build on a 4 MB layout
- **WHEN** an installer posts a 2,026,720 B image to a unit whose OTA slots are 1,966,080 B
- **THEN** the response is 413 `image_too_large` with `max_bytes` 1966080 and nothing is written

#### Scenario: Same image on a 16 MB layout
- **WHEN** the same 2,026,720 B image (with confirmation, controller not charging) is posted to a unit whose OTA slots are 6,553,600 B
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
- **WHEN** an installer posts the same image with `confirm=foreign-image` while the controller is not charging
- **THEN** the image is written, validated and switched, the response is 202 with `foreign: true`, and the unit restarts into upstream

### Requirement: Foreign images are never switched to during a charge
The firmware SHALL refuse to switch to a foreign image with 409 `charging` while the controller is charging, and with 409 `controller_state_unknown` while the link is down or the controller state is stale. It SHALL check this when the image is identified and again immediately before the switch.

#### Scenario: Foreign image during a charge
- **WHEN** a vehicle is charging and an installer posts a confirmed upstream image
- **THEN** the response is 409 `charging`, nothing is switched, and the charge continues

#### Scenario: Charge starts during a foreign upload
- **WHEN** a confirmed upstream upload is in progress and a charge starts before the last byte arrives
- **THEN** the response is 409 `charging`, `otadata` is unchanged, and the unit does not restart

#### Scenario: Link down during a foreign upload
- **WHEN** the RAPI link is down when the confirmed upstream image is complete
- **THEN** the response is 409 `controller_state_unknown` and nothing is switched

### Requirement: Nova images may be installed during a charge
The firmware SHALL accept and switch to a Nova image in any charging state, and the restart that follows SHALL behave as the installer restart does, including waiting for a pending Off to be stored.

#### Scenario: Nova update during a charge
- **WHEN** a vehicle charges at 16000 mA and an installer uploads a valid Nova image
- **THEN** control frames keep their period during the upload, the unit restarts after the 202, the new image resyncs with the controller without a heartbeat pulse, and the charge continues at no more than the controller's last current until the new image applies its own target

#### Scenario: New image that crash-loops during a charge
- **WHEN** the new Nova image resets before it is marked valid, under a bootloader without rollback
- **THEN** no heartbeat pulse is sent by any of its boots, and the controller falls back to 6000 mA within 30 s of the last pulse

### Requirement: An Off during an update is stored within the configuration bound
The firmware SHALL serve every pending configuration store before the next update flash operation, so that a user change to Off made during an update is stored within 1000 ms (target 800 ms), as without an update.

#### Scenario: Off during an update
- **WHEN** an update is writing the slot and a user sets mode Off
- **THEN** the Off is stored within 1000 ms of the command, and the update continues afterwards

#### Scenario: Off just before the switch
- **WHEN** a user sets mode Off while the last sector of an update is being written
- **THEN** the restart after the switch waits until the Off is stored, and the new image boots with mode Off

### Requirement: Control keeps running during an update
Every update flash operation SHALL be one erase or one write of at most 4096 B, spaced and preceded by a completed control turn as for configuration stores, so that the gap between two RAPI frames stays below the link reply timeout (2000 ms) during an update.

#### Scenario: Upload with a polling link
- **WHEN** a 935,312 B Nova image is uploaded while the link polls the controller
- **THEN** no RAPI frame gap reaches 2000 ms, the link never goes down, and no heartbeat pulse is missed

### Requirement: An update writes only what it must
An update SHALL erase only the sectors of the target slot that the image covers, each once, plus one `otadata` sector for the switch. It SHALL never write the running slot, the `nvs` partition, the partition table or the bootloader.

#### Scenario: Flash outside the image range
- **WHEN** a 935,312 B image is installed into a 1,966,080 B slot
- **THEN** 229 slot sectors and one `otadata` sector are erased, every other byte of the flash (the `nvs` partition and the running slot included) reads back unchanged until the restart, and the rest of the target slot is not erased

### Requirement: The switch never damages the active boot entry
The firmware SHALL switch by writing a new `otadata` entry, which selects the target slot in the state New, into the `otadata` sector that does not hold the active entry, read it back, and then restart. A restart requested during that write SHALL wait until its read-back.

#### Scenario: Power cut during the otadata write
- **WHEN** power is cut while the new `otadata` entry is being erased or written
- **THEN** the next boot starts the previous image from the untouched active entry

#### Scenario: Power cut during the slot write
- **WHEN** power is cut while the image is being written to the inactive slot
- **THEN** the next boot starts the previous image and `otadata` is unchanged

#### Scenario: Restart request during the switch
- **WHEN** an installer restart is requested while the new `otadata` entry is between its erase and its read-back
- **THEN** the restart waits until the read-back, and the next boot starts the new image

### Requirement: A new image that does not confirm itself is rolled back
A new Nova image SHALL confirm itself only through the existing healthy-start mark, and a bootloader with rollback SHALL then boot the previous image if the new one resets before that mark.

#### Scenario: Failing image under a rollback bootloader
- **WHEN** a Nova image that panics 10 s after boot is installed under an upstream bootloader
- **THEN** the unit boots the previous image at the next reset, which keeps its configuration and accepts a new upload once it is confirmed

#### Scenario: Healthy image
- **WHEN** a valid Nova image boots and runs healthy for 30 s
- **THEN** its `otadata` entry reads back valid and a reset boots it again

### Requirement: Update progress is visible to every client
While an update runs, the state document SHALL carry `firmware_update` with `received_bytes` and `total_bytes`, and SHALL carry `null` otherwise. A successful upload SHALL answer 202 with the image's `project`, `version` and `foreign` flag before the restart.

#### Scenario: Second client watches an update
- **WHEN** an update has received 400,000 of 935,312 B and another client reads `/api/v1/state`
- **THEN** `firmware_update` reads `received_bytes` 400000 or more and `total_bytes` 935312

#### Scenario: No update
- **WHEN** no update runs
- **THEN** `firmware_update` is `null`
