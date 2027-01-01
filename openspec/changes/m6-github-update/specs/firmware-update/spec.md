## ADDED Requirements

### Requirement: An update takes its memory once, and waits for a store
The memory of an update SHALL be taken whole, in one step with the heap check, and nothing SHALL be refused for the heap after it, but the handshake of a download's connection. When the heap is short at that step, the firmware SHALL wait for it at most 1500 ms before it answers 503 `busy`, and SHALL NOT wait when it is there at once.

#### Scenario: Upload during a store of the settings
- **WHEN** an admitted upload reaches its heap check while a store holds its read cache, and the heap is enough once the store has ended, within 1500 ms
- **THEN** the upload is accepted

### Requirement: Each way in announces the size of its image
The announced size of an image SHALL be the `Content-Length` of an upload, and the total of the first `Content-Range` of a download. The size checks and `total_bytes` SHALL use it.

#### Scenario: Total that does not match the image
- **WHEN** a download announces 512 B more than its image holds, in every answer
- **THEN** the response is 422 `invalid_image` with reason `length` and `otadata` is unchanged

## MODIFIED Requirements

### Requirement: The image is streamed without a full-image buffer
The firmware SHALL write the image to the inactive OTA slot as it arrives, holding at most one 4096 B sector of it in RAM. It SHALL refuse an upload with 503 `busy` unless the free heap left after its work block still covers the read-cache hot reserve and the cache slot table, plus the 24 hot read-cache lines unless the update hold is proven. The same reserve SHALL apply until the end of the upload.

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

### Requirement: Firmware upload is an installer-only raw-body request
An image sent by a client SHALL be accepted only as `POST /api/v1/installer/firmware` with an installer session or on an open Firmware page, `Content-Type: application/octet-stream` and a `Content-Length`. Other media types SHALL get 415, a missing length 411 `length_required`, and a missing or invalid session 401 while Firmware is not open. The 1024 B body bound of other routes SHALL NOT apply to this route.

#### Scenario: Upload without a session
- **WHEN** Firmware is not open and a client posts a valid image without a Bearer token
- **THEN** the response is 401 `unauthorized`, the connection is closed, and no flash operation runs

#### Scenario: Multipart upload
- **WHEN** an installer posts the image as `multipart/form-data`
- **THEN** the response is 415 `unsupported_media_type`, the connection is closed, and nothing is written

#### Scenario: Chunked upload
- **WHEN** an installer posts the image with `Transfer-Encoding: chunked` and no `Content-Length`
- **THEN** the response is 400 `invalid_body` and nothing is written

### Requirement: The image is validated before the boot slot is switched
The firmware SHALL switch the boot slot only if the image has the ESP image magic, 1 to 16 segments each of a length that is a multiple of 4, the running chip's id, a chip revision range that includes the running chip, an appended SHA-256, a valid checksum, a matching SHA-256, an app descriptor, and an image end equal to the announced size. Otherwise it SHALL answer 422 `invalid_image` with the failing reason and leave `otadata` unchanged.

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
The firmware SHALL refuse with 413 `image_too_large`, and the slot size in `max_bytes`, any image whose announced size exceeds the size of the target slot read from the partition table, before any flash operation.

#### Scenario: Upstream 16 MB build on a 4 MB layout
- **WHEN** an installer posts a 2,026,720 B image to a unit whose OTA slots are 1,966,080 B
- **THEN** the response is 413 `image_too_large` with `max_bytes` 1966080 and nothing is written

#### Scenario: Same image on a 16 MB layout
- **WHEN** the same 2,026,720 B image, confirmed with no vehicle connected, is posted to a unit whose OTA slots are 6,553,600 B
- **THEN** the size check passes

#### Scenario: Download larger than the slot
- **WHEN** the first range of a download announces a total of 2,026,720 B on a unit whose OTA slots are 1,966,080 B
- **THEN** the response is 413 `image_too_large` with `max_bytes` 1966080, nothing is erased and the hold is released

### Requirement: The update hold is released on every end before the switch
The update hold SHALL be released in the same step as the update latch on every end before the switch: a refusal, an error, a stalled or timed-out body, an invalid image, a flash error, a restored switch, or, for an upload only, a client gone. A download SHALL keep its hold until it ends.

#### Scenario: Client gone during the body
- **WHEN** the client closes the connection after 300000 B of a held upload
- **THEN** the latch and the hold are released together, `otadata` is unchanged, and `$FE` is sent only after every gate has stayed open for the resume dwell and the minimum off time has passed

#### Scenario: Invalid image releases the hold
- **WHEN** a held upload ends with 422 `invalid_image`
- **THEN** the hold is released and Nova resumes its own pause by the resume rules

#### Scenario: User pause kept after a failed upload
- **WHEN** the user paused the charge during a held upload and the upload then fails
- **THEN** no `$FE` is sent until the user resumes

#### Scenario: Client gone during a download
- **WHEN** the client that asked for a download disappears
- **THEN** the hold stays until the download ends, and is then released or kept for the restart, as for an upload
