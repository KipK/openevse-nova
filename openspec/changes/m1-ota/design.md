# Design

## Context

- **Why now.** Owner, 2026-12-13: Nova OTA is needed before Nova goes on the test EVSE (16 MB `openevse_wifi_v1`, ESP32 v3.0, controller 8.2.3.EU, now running upstream v6.0.0). The USB dongle stays on the 4 MB bench board, so the way back from Nova to upstream on the test EVSE must also be an OTA. This change is the one owner Q2 foresaw (m1-firmware-integration design, "Owner answers (2026-12-09)", Q2, QA, QB).
- **Depends on:**
  - `m1-firmware-integration`: the flash owner and `ParkedFlash` (D7); image validity, `nvs_map::otadata` and the `Marker` (D9 "As built (task 6.3)"); the restart path, its `OTADATA_REWRITE` hold and the `reset_path::Held` answer token (D5, D12); the connection budget (D12); the read-cache reserve (D7, `storage.rs`); the size gate (D14);
  - `m1-api-v1`: the installer session and PIN lockout (D11), the route precedence and error model (D4), cross-origin rules (D9);
  - `m1-config`: the D6 bound "Off stored within 1000 ms" and its degraded case.
- **Facts**, with their evidence level:
  - **Upstream v6.0.0 `/update`** accepts a raw app image (`Content-Type: application/octet-stream`) and refuses multipart with 413. A 935 KB Nova image took 16.6 s on the 4 MB board, followed by one `SW_CPU_RESET`. L3, m1-firmware-integration 9.6, 2026-12-13.
  - **Partition tables.**
    - 4 MB: `otadata` 0xe000; `app0` 0x10000 and `app1` 0x1f0000, each 0x1e0000 (1,966,080 B).
    - 16 MB: the same, but `app0` 0x10000 and `app1` 0x650000, each 0x640000 (6,553,600 B).
    - `nvs` is at 0x9000 in both. Nova reads the table at run time (D9, `OtaScan`).
  - **Image headers, read on 2026-12-13 with a throwaway script that walks the ESP-IDF app image format** (L1 measurement on the files, not a Nova test). Every segment length is a multiple of 4.

    | Image | Bytes | chip id | min/max rev (full) | hash appended | checksum, SHA-256 | flash-size nibble | app descriptor `project_name`, version, IDF |
    |---|---|---|---|---|---|---|---|
    | `nova-test-esp32.bin` (33918c9) | 935,312 | 0 | 100 / 399 | yes | both OK, image end = file length | 4 MB | `nova-esp32`, `0.0.0+33918c9`, `0.0.0` |
    | upstream `openevse_wifi_v1.bin` | 1,848,192 | 0 | 0 / 65535 | yes | both OK, end = length | 4 MB | `arduino-lib-builder`, `esp-idf: v4.4.7 …`, `v4.4.7-dirty` |
    | upstream `openevse_wifi_v1_16mb.bin` | 2,026,720 | 0 | 0 / 65535 | yes | both OK, end = length | 16 MB | `openevse_esp32_firmware`, `v6.0.0`, `5.5.5` |

    **Correction to the first brief:** the upstream 16 MB app (2,026,720 B) does **not** fit a 4 MB slot (1,966,080 B). Only `openevse_wifi_v1.bin` fits there, and the slot-size rule (D8) refuses the other one before anything is written.
  - **Rollback.** Upstream's bootloaders rolled a failing spike image back to the previous slot: on 4 MB (IDF 4.4.7) and on 16 MB (IDF 5.5.5), with the spike writing the new entry as its OTA library does. Owner answers QC (d), L3 2026-12-09. The prebuilt bootloader that espflash bundles (USB installs, L2) is not characterised; task 3.0 answers it early.
  - **Flash timing.** The worst erase measured on silicon is 53.9 ms (16 MB board, task 9.4, 600 erases, L3). At L2, 28,000 erases of churn ran with no control turn missed (task 7.2). The m1-config D6 Off bound holds at L3 for config stores.
  - **Heap and stack.**
    - About 105 KB is free at rest on the classic chip (L3, task 9.3).
    - The map's read cache leaves `CACHE_HOT_RESERVE` free (the 32 KB HTTP floor plus `CACHE_HTTP_HEADROOM`) and needs 24 hot lines of 512 B for a collecting store to stay fast (`storage.rs`; D7 measurements: an Off behind a collecting store at 589 ms with 24 lines, 1,041 ms with none).
    - The core-0 stack link margin was 1,888 B in the `test` image and 2,208 B in `release` before this change (D14 row "Measured, task 1.9"; 1,760 B and 2,048 B at `306e36f`). With this change it is **960 B** (`test`) and **1,328 B** (`release`), both above the 32 KB floor (task 4.1: +288 B `.bss` and +440 B `.data` of statics).
    - The 9 HTTP connection tasks have static futures of 3,856 B each at `306e36f` (the 3,960 B of the first brief was an earlier tree) and 3,872 B with this change.
  - **picoserve 0.21.0** (source read, L1):
    - One `read_request` deadline runs from the start of the request (`lib.rs` ≈ l.399–404). `RequestBody::reader()` inherits it, and `RequestBodyReader::with_different_timeout` replaces it (`request.rs` l.483).
    - `finalize` drains an unread body until that deadline before the response is written (`request.rs` l.646 ff.).
    - Nova's HTTP buffer is 2048 B per connection; `TCP_RX` and `TCP_TX` are 1024 B.
  - **Nova's HTTP glue** (`http.rs` l.429–432, `api::guard::check_body_len`, `api::route::Request`):
    - `read_body` and the 1024 B 413 run before routing;
    - `Request` ignores the query string.
  - **Controller vehicle flag.** `ECVF_EV_CONNECTED` = 0x0100 in the `$GS`/`$AT` vflags, "valid only when pilot not N12" (`J1772EvseController.h` l.110). `Sleep()` keeps the pilot at +12 V and `Disable()` sets N12 (`J1772EvseController.cpp` l.729–751). So the flag is meaningful in state 0xFE (sleeping) and not in 0xFF (disabled). Source read, L1.

## Goals / Non-Goals

**Goals:**
- Nova → Nova and Nova → upstream over the local API, with the same raw-body tooling as upstream (`curl --data-binary`).
- Nothing is switched unless the whole image was received, is valid for this chip and slot, and reads back as written.
- Control keeps running during the upload, and a user Off is still stored within the m1-config D6 bound.
- A power cut at any point leaves a bootable unit.
- Wear: one erase per sector the image covers, plus one `otadata` erase at the switch.

**Non-Goals:** signatures and anti-rollback (not planned, owner Q4), pulls from a URL, upstream settings import (QB), repartitioning, flash encryption, the UI page, MQTT/HA update entities (M3), and upstream → Nova (upstream's own `/update`).

## Decisions

### D1. Library choice: Nova's own image and `otadata` code, through the existing flash owner (asked by the owner, 2026-12-13)

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Nova's own code (chosen).** `nvs_map::app_image` (streaming header, segment, checksum and SHA-256 parser), `nvs_map::otadata::switch_entry` (next sequence and target sector) and `nvs_map::ota_plan` (the sector ops and the scheduling stepper, D6), all sans-IO, with every erase and write through `ParkedFlash` (D7) and the `config` task | ≈ 400 lines in host-tested crates, plus glue. The `otadata` reader/CRC and the booted-slot detection already exist and are property-tested (task 6.3) | Our parser must match the ESP-IDF format. It is checked against the three real images above and the IDF docs and source (task 1.1) | Nothing |
| B. `esp-bootloader-esp-idf` 0.7.0 `OtaUpdater` (official esp-rs, already a dependency, MIT OR Apache-2.0) | Small glue | Its `FlashStorage` is the type alias `esp_hal::flash::Flash<'d, Blocking>` (`src/flash/mod.rs`; the internal `FlashAccess` trait is `#[doc(hidden)]` and implemented only for that type and a `std` mock). It therefore needs a second flash driver on the `FLASH` peripheral, which esp-storage's `FlashStorage` already consumes. It runs blocking calls with no D7 spacing, no control-turn wait and no core-1 hold, and stages through a 256 B bounce buffer on the stack. `OtaUpdater::new` also needs a `[u8; PARTITION_TABLE_MAX_LEN]` (0xC00 = 3 KB) buffer. Task 6.3 already left it for these reasons (D9 (3)) | A second flash owner |
| C. `esp-hal-ota` 0.7.2 (third party, MIT, github.com/filipton/esp-hal-ota) | Small glue | `Ota<S: ReadStorage + Storage>` uses the blocking, read-modify-write `embedded_storage::Storage`. Over esp-storage 0.11.0 each `write` reads, erases and rewrites the whole sector through a 4 KiB stack buffer (`src/storage.rs` l.74–93). Streamed chunks would therefore erase each sector several times, and could not yield for the D7 spacing; a blocking adapter over the async `ParkedFlash` would stall the core-0 executor. It checks a CRC-32 only. `booted_partition()` uses the `esp32` PAC ^0.41, while esp-hal 1.3.0 locks 0.43.0, so a second PAC copy would come in. Single-maintainer crate | Flash-owner bypass, wear, PAC duplication, maintenance |

As published, no crate can be driven through Nova's flash owner. A is the smallest change that keeps D7's single owner. No licence question arises: no crate is added, and `sha2` 0.10 is already in the tree through `api`.

### D2. API

- **Route.** `POST /api/v1/installer/firmware`, installer level, with a **step-up PIN** (owner answer A).
  - **Body:** the raw app image. `Content-Type` must be exactly `application/octet-stream` (case-insensitive, no parameters).
  - **Length:** `Content-Length` is required. `Transfer-Encoding`, or a repeated or malformed length, is refused 400 (the existing `framing_is_bad`). A missing length is 411 `length_required`.
  - **Session:** `Authorization: Bearer <token>`, as every installer route.
  - **Step-up PIN:** the header `Nova-Installer-Pin: <base64 of the PIN bytes>`, standard alphabet with padding, ≤ 44 B for a 32-byte PIN. Base64 is used because a PIN may begin or end with a space, which header parsing strips. The PIN is verified by `InstallerAuth` exactly as a login is: one PBKDF2 verification at a time on core 0, about 340 ms (L3, m1-api-v1 D11), the same global lockout and the same 429.
  - **Query:** the only parameter accepted is `confirm=foreign-image` (D3). Any other query is 400 `invalid_body`. `api::route::Request` gains a `query` field for this; other routes keep ignoring it.
  - **No `/update` alias:** no legacy API (hard rule). Example: `curl -H "Authorization: Bearer $T" -H "Nova-Installer-Pin: $(printf %s "$PIN" | base64)" -H "Content-Type: application/octet-stream" --data-binary @img.bin "http://nova/api/v1/installer/firmware"`.
- **Why a raw body.** It is streamable with a fixed buffer and needs no multipart parser. Like `application/json`, the media type forces a CORS preflight, which Nova never answers. A plain HTML form can post multipart without a preflight; that is refused 415.
- **Glue path** (architecture review 3).
  - `http.rs` branches on this method and path **before `read_body`**, so neither the 1024 B bound nor `read_body` applies.
  - `api::firmware_update::admit` takes the headers, the query and `Content-Length`, but no body.
  - The upload's future is boxed with `http::try_box_with`, so the static future of each connection task (3,872 B) does not carry it; it grew 16 B per task, not 2,408 B.
- **Precedence**, extending m1-api-v1 D4:
  1. 403 (Host, Origin);
  2. 404, 405;
  3. 400 framing, 411;
  4. 413 `image_too_large {max_bytes}` when the length exceeds the target slot. If the OTA state is not published yet (before the `Marker`'s first sample, or its `try_box_with` failed), the answer here is 409 `ota_unavailable` (architecture re-pass A4);
  5. 415;
  6. access control: the PIN-state 409, then 401 (session), then 429 (lockout, a verification running, a PIN write pending);
  7. admission, cheap checks first, before the PIN is hashed:
     - 409 `ota_unavailable` (D4: not an OTA layout, the slot beyond the flash, the storage map read-only or absent, read live through `storage::read_only()` and checked again at the switch);
     - 503 `busy` while a factory reset holds the latch;
     - 409 `update_in_progress` (the latch is taken here);
     - 409 `image_not_confirmed`;
     - 503 `too_many_clients` (the long-lived budget, D4);
     - 503 `busy` when the work block does not fit the heap rule (D4);
  8. the step-up PIN: a missing or malformed header is 401 `pin_required` (not counted); a wrong PIN is 401 `wrong_pin` (counted toward the lockout);
  9. the body (D3).
- **Refusals** (architecture re-pass A1). Each one closes the connection (`Conn::close_after_response`), releases the latch, and starts no further flash operation. Their timing follows picoserve's `finalize` as it is; no workaround is added.
  - **Before the body is streamed** (steps 1–8): `finalize` drains the unread body until the 5 s request deadline, then writes the answer. The client sees it about 5 s after the request start, plus the write.
  - **During the body** (422, 409, 503 after the reader was taken): the handler has read past the buffer, so `finalize` does not drain. The answer is written at once and the close may reset the connection with bytes still in flight.
  - A client such as `curl` may then report a reset rather than the status. L2 tasks 3.1 and 3.4 record what `curl` actually shows (architecture re-pass A6). The UI reads `firmware_update` and `/api/v1/info` anyway.
  - Rejected: reading one byte past the buffer before a pre-body refusal so that every refusal is immediate. It would trade the 5 s wait for a reset that hides the 401/413 from the client, which is worse for the installer.
- **Timeouts** (architecture review 1, 11):
  - The streamed body uses `reader().with_different_timeout(300 s)`, a total cap for the whole upload.
  - Each read is also wrapped in `embassy_time::with_timeout(10 s)`, an idle bound.
  - 300 s covers the D6 estimate of the largest upstream image (≈ 100 s) three times over.
  - Either timeout aborts the update with nothing switched.
- **Success.** `202 {"project": "...", "version": "...", "foreign": bool}`. The fields come from the app descriptor: bounded strings of 32 B, as in the descriptor, with non-UTF-8 bytes replaced. The 202 is sent after the switch (D7).
- **The restart never depends on the client** (safety review 3; architecture review 8).
  - The switch result carries a `reset_path::Held` restart token. Dropping it requests the restart: once the 202 is written, after a 2000 ms write bound, or on any exit path of the HTTP future.
  - **Unconditional fallback** (safety re-pass S2): the switch arms a deadline at switch + 3000 ms inside the `config` task's select loop. When it fires, the task calls `restart::request()`, whether or not the token already did; the request is idempotent.
    - The loop keeps serving config `Op`s and the `Stepper` until then. So an Off staged in that window is stored, and the restart's own wait for a due user write covers what remains.
    - The rule is in the sans-IO `Stepper` (`RequestRestart` at switch + 3000 ms) and tested at L1 (task 2.3).
  - So the restart is requested ≤ 3000 ms after the switch, whatever the client does. It then follows the existing path, which waits ≤ 2000 ms for a pending Off store (firmware-runtime "Restart does not lose a stored Off") plus the log flush.
  - **Switched state** (safety re-pass S3). From the switch to the reset, the update latch is in a `Switched` state.
    - A factory reset is refused 503 `busy`, as during an upload. Otherwise its pause (≈ 11 s) and its restart hold (`RESTART_HOLD_MAX_MS` = 60 s, `crates/api/src/reset.rs` l.100) could stretch the handover window.
    - Conversely, the switch is refused 503 `busy` if a factory reset holds its latch at the switch. The reset's own restart follows, and nothing is switched.
    - Both checks and the move to `Switched` happen on the core-0 executor with no `.await` between check and move, so they cannot race.
  - **Constructors** (architecture re-pass A5). `api::reset::Restart` and `reset_path::Held` have private fields today. `api::firmware_update` gains the only constructor of a `Restart` for a switch (returned by the switch's success step), and `reset_path::Held` gains `Held::restart(Restart)`. No other path can mint a restart token.
- **Progress.** While an update runs, the state document carries `firmware_update: {received_bytes, total_bytes}`, and `null` otherwise. A change of the field counts as a state change for the WebSocket push, under the existing 1000 ms rate limit. The state document also gains `limits.controller_max_ma`, the controller's stored maximum from `$GC`, already in the link snapshot as `controller_max_a`. Both are additive in v1. The worst-case state document test is re-run against `STATE_BUF`, raised from 1536 B to 1600 B (task 2.4): with `firmware_update`, `controller_max_ma` and the `last_update_failed` warning at their widest the document reaches 1,553 B, and 1600 B leaves a small margin.
- **Concurrency and abort.**
  - One update at a time: a latch taken at admission and released by a drop guard on every exit path.
  - Abort means closing the connection or timing out. There is no abort route (YAGNI). The inactive slot is left partly written and `otadata` untouched.
  - An installer restart or a factory reset during an upload, before the switch, wins: its restart cuts the upload. After the switch, a factory reset is refused until the restart (`Switched`, above).
- **What the UI and HA show** (UI work belongs to the Web UI change):
  - a file picker, then the image's descriptor, read in the browser from bytes 32–288 of the file, and the PIN field (step-up);
  - for a non-Nova image, a confirmation dialog. It shows the controller's stored maximum (`limits.controller_max_ma`) next to Nova's installer maximum (`limits.installer_max_ma`), and says that the other firmware takes over the charger, that Nova's settings are not kept, and that no vehicle may be connected (owner answer B);
  - an upload bar, then "restarting", then a poll of `/api/v1/info` until the version changes, or a rollback message if the old version comes back after about 120 s.
  - HA (M3) shows `firmware_update` as an attribute and does not drive updates in v1.

### D3. Image validation (streamed, before any switch)

`nvs_map::app_image::Parser` is a total, sans-IO state machine. It is fed arbitrary slices and gives the same verdict for any split of the same bytes.

1. **Header** (24 B), with offsets per the ESP-IDF "App Image Format" (`esp_image_header_t`), checked on the three images above:
   - the magic is 0xE9;
   - the segment count is 1 to 16;
   - `chip_id` equals the running chip (ESP32 = 0, ESP32-S3 = 9);
   - `min_chip_rev_full` ≤ the running revision;
   - `max_chip_rev_full` ≥ the running revision, unless it is 0 or 0xFFFF ("unset": the IDF bootloader's `IS_FIELD_SET(rev_full)` is "neither 0xFFFF nor 0"; confirmed, task 1.1);
   - `hash_appended` is 1, so an image without the SHA-256 is refused `no_hash`.

   **References (task 1.1, ESP-IDF v5.5, Apache-2.0; no GPL code is used).**
   - ESP-IDF docs, "App Image Format": field order of `esp_image_header_t`, `max_chip_rev_full` in major × 100 + minor, one checksum byte "on a sixteen byte padded boundary", a SHA-256 appended when `hash_appended` is 1.
   - `bootloader_support/include/esp_app_format.h`: the packed field order gives the offsets used by `app_image` and confirmed on the three images: magic 0, segment count 1, `chip_id` u16 at 12, `min_chip_rev_full` u16 at 15, `max_chip_rev_full` u16 at 17, `hash_appended` at 23, header 24 B. Segment header `load_addr`, `data_len` (8 B). `esp_app_desc_t`: magic 0xABCD5432, `version` at +16, `project_name` at +48, 256 B, at the start of segment 0.
   - `bootloader_support/src/esp_image_format.c`: `data_len & 3` must be 0; checksum seeded with `ESP_ROM_CHECKSUM_INITIAL` 0xEF, XOR of the segment data (the word fold equals a byte XOR); the SHA-256 covers the header, every segment header and data, and the padding up to and including the checksum byte; the appended digest is not hashed. The app descriptor is always in segment 0.
   - `bootloader_support/src/bootloader_common_loader.c`: `chip_id` must equal the running one; the revision check fails when the running revision is below `min_chip_rev_full`, or above `max_chip_rev_full` when `IS_FIELD_SET(max)` (neither 0 nor 0xFFFF).
   - Correction to the first draft: the macro is `IS_FIELD_SET`, not `IS_MAX_REV_SET`.
   - Test fixture: a synthetic image built by `tests/app_image.rs` (no binary committed). The three real images are parsed by a test that skips when `.local/upstream/v6.0.0/` or `firmware/esp32/dist/nova-test-esp32.bin` is absent (`NOVA_UPSTREAM_DIR`, `NOVA_TEST_IMAGE` override the places).

   The SPI mode and flash-size fields are not judged: the bootloader uses its own (fw-std bench note, D14).
2. **Segments.**
   - Each 8-byte segment header is followed by its data. Each length must be a multiple of 4, as in all three images and as the IDF loader requires (`verify_segment_header`: `data_len & 3`; confirmed, task 1.1), and the running length must stay within `Content-Length`.
   - The XOR checksum starts at 0xEF, covers the segment data bytes, and is checked at the last byte of the 16-byte-padded block.
   - The SHA-256 covers every byte up to and including the checksum, and is compared with the 32 trailing bytes.
   - The image end must equal `Content-Length` exactly, or the image is refused `length`: no trailing data. Upstream's signed images append a 512 B trailer, but they are not shipped (§21.7 item 3).
3. **App descriptor**: magic 0xABCD5432 at offset 32, the start of the first segment's data. Without it, the image is refused `no_app_descriptor`. **Nova** means `project_name == "nova-esp32"` (the firmware package name, `esp_app_desc!` in `main.rs`). Anything else is **foreign**. This identity is a label, not a proof: see the residuals under Q4.
4. **Foreign images** need `confirm=foreign-image` (§21.7 item 4) and the no-vehicle rule (D5).
   - The descriptor is complete after byte 288, and nothing is erased before the first 4 KiB sector is buffered.
   - So a missing confirmation is refused 409 `confirmation_required`, and a connected vehicle 409 `vehicle_connected`, both with the flash untouched.
   - The flag is a permission: a Nova image sent with it is accepted as Nova.
5. **What is not checked:**
   - segment load addresses (the bootloader refuses bad ones and falls back to the running slot: availability, never a wrong boot);
   - whether a foreign build suits the board (D8; the installer picks `openevse_wifi_v1.bin` for 4 MB layouts and `_16mb` for 16 MB);
   - Nova versions: a downgrade is allowed. A downgrade that cannot read newer records never marks itself and rolls back (D9, accepted); the new-format rule of D7 keeps the reverse case safe.
- **Signatures and anti-rollback.** Not planned (owner Q4, 2026-12-13). An installer session plus the step-up PIN authorises any image, Nova or foreign (the latter with the D5 rules).

  | Option | Cost | Risk |
  |---|---|---|
  | Ed25519 over the image, Nova release key, checked in the parser (not planned) | A key in CI, ≈ 10–20 KB of code (estimate) | Foreign images would need the confirmation path anyway, so it only stops unsigned Nova look-alikes. A lost key means a USB re-flash |
  | Secure version + eFuse anti-rollback | eFuse burns, irreversible | Blocks the way back to upstream and bench downgrades: rejected |
  | Soft refusal of older Nova versions | Small | Blocks bench rollbacks; the gain is small because installer access already implies control: not now |

### D4. Admission rules (before any byte is written)

- **OTA state is published once at boot** (architecture review 4, 5).
  - The `Marker` makes one read-only scan at its first sample, whatever its verdict. It publishes:
    - the layout, with sizes kept (`OtaLayout` gains each slot's size);
    - the running slot;
    - the target slot's offset and size;
    - whether `otadata` is blank, which is distinct from "not an OTA unit";
    - `confirmed`, updated again after its mark.
  - The HTTP task reads only this published state; it never reads flash.
- **409 `ota_unavailable`** when:
  - the table does not have exactly two `ota_N` app slots and one `otadata`;
  - the target slot ends past the flash capacity (`FlashStorage::capacity()`, from `g_rom_flashchip.chip_size` as the bootloader set it);
  - the OTA state is not published yet (before the `Marker`'s first sample, or its `try_box_with` failed);
  - the record map is absent or read-only (D7 of m1-firmware-integration), read live through `storage::read_only()` at admission and again at the switch. Such an image can never mark itself, so an update onto it could not roll back cleanly; recovery is USB.
- **The running image must be confirmed.**
  - The image must be confirmed in the sense of D7 "Gates" (`Standing::confirmed`): the entry that selects the running slot is `Valid` (or an unknown value, or `Undefined` with no previous image to fall back to), or `otadata` holds no live entry and the default slot runs. An entry in `Undefined` with a previous image, `New`, `PendingVerify` or this image's own `Invalid`, or an entry for another slot, is not confirmed. Otherwise the answer is 409 `image_not_confirmed`.
  - Why: an update on top of an unconfirmed image would leave two unconfirmed entries, so a failure of the new image would roll back into an image never shown healthy, or into neither.
  - Cost: no update within about 30 s of a boot (about 90 s when the home network is down, D9).
- **Target slot:** the `ota_N` partition that is not running.
- **Factory reset latch** → 503 `busy`. **One update at a time** → 409 `update_in_progress`.
- **Long-lived connection budget** (architecture review 6).
  - The WebSocket hub has 3 slots in total, at most 1 through the AP (`api::ws`, `MAX_CLIENTS`, `MAX_AP_CLIENTS`). Each slot holds a `Session`.
  - An upload takes a hub slot of a new session-less kind (`Upload`), under the same totals. So at most 3 long-lived connections exist in total and at most 1 through the AP. The `http-server` requirement "Commands always find a connection" is unchanged.
  - Cost: an upload is refused while 3 WebSocket clients are connected (or 1 through the AP when the upload comes through the AP).
- **Heap** (safety review 5; architecture review 7).
  - One work block of about 5.5 KB: the 4 KiB sector buffer, a word-aligned 1 KiB read-back buffer and the parser with its SHA-256 state. The update's heap cost is that block plus the `Update` (424 B) plus the boxed upload future (D2, **2,408 B**), all freed at the end: **7,952 B** (task 4.1, L2: `free()` fell by exactly that). The heap rule below subtracts `UPDATE_HEAP_BYTES` = block + `Update` = 5,544 B and does not need the future in it: `try_box_with` takes the future before `admit` reads `free()`, and `Block::take` and `start` read `free()` again after it, so the future is already out of the figure they compare (architecture re-pass A3).
  - It is taken only if, after it, free heap ≥ `CACHE_HOT_RESERVE` + the 24 hot cache lines (12 KiB) + the cache slot table. An Off's collecting store during the update then still gets its hot lines (D6).
  - Otherwise the answer is 503 `busy`. The reserve is `HEAP_RESERVE_BYTES` = 55,329 B. Measured at L2 (esp32s3 `test` image, 81.9 KB free at rest): 18,603 B of slack at admission and during the update, and the lowest free heap seen while polling 15,275 B above the reserve. On the classic chip at ≈ 105 KB free at rest (L3, not re-measured) the same rule leaves about 41.7 KB.
  - The block's ownership moves into each flash request and back in its reply, tagged with an upload number, so a late reply from an aborted upload is dropped, not taken by the next one. No `unsafe` code is needed in the glue; the workspace `unsafe_code` policy holds.

### D5. Charging safety during an update (safety-relevant: `safety-reviewer`; owner answers Q1 and B)

**What happens to the charger.**
- **During the upload**, control runs normally. Every flash call holds core 1 as config stores do (D7, measured above). An update adds about 230 (Nova) to 500 (upstream 16 MB) erases, against the 28,000 of the L2 churn run. Only 600 have been measured at L3, so L3 tasks 6.2 and 6.5 record the RAPI gaps during a real update.
- **During the restart**, Nova is away about 0.4–0.65 s from reset to its first frame (L3, 4 MB, 9.6), then it resyncs.
  - The controller keeps its last current, within the controller's stored maximum.
  - A resync never pulses the heartbeat, and pulses need a current-generation target (link D7). So an image that resets **before its first target**, boot after boot, cannot hold off the controller's 6 A fallback, which comes ≤ 30 s after the last pulse. An image that crashes later in each boot may pulse once per boot; the rollback-capable bootloader and the 30 s mark bound that case, not the heartbeat.
  - The self-mark (D7) reverts an image that resets before its 30 s mark, under any bootloader, once its invalidating write has run (a few hundred ms into boot; a reset before that still loops, residual). A hang is reset by the watchdog (60 s boot budget, then ≤ 15 s, D9).
  - Mode Off is stored and survives, but a user pause does not (charge-control failure modes, "Nova restart").
- **A Nova → Nova update is the existing installer restart plus a new image.** Owner answer Q1: allowed in any charging state.
- **After a Nova → upstream switch, Nova has no say.**
  - Upstream boots on an `nvs` it cannot read as its own config, so it runs on its defaults.
  - It may wake a sleeping controller, set its own current within the controller's maximum, and reconfigure the heartbeat (upstream defaults: 5 s, 6 A, `app_config.cpp` l.458–459; source read; L3 task 6.4).

**Rule for foreign images** (owner answer B, tightening Q1: no vehicle connected, unknown means refused).
- **Accepted only with a fresh state reading** that shows state 0x01 (A) or state 0xFE (sleeping), in both cases with `ECVF_EV_CONNECTED` clear (any sign of a vehicle refuses).
- **Refused 409 `vehicle_connected`** for states 0x02 or 0x03, or the EV flag set in any accepted state.
- **Open (L3 task 6.6, 2026-12-14):** whether controller 8.2.3.EU keeps `ECVF_EV_CONNECTED` set while sleeping with a vehicle connected was not checked: no vehicle or J1772 simulator was available for the test EVSE (owner). The 0xFE acceptance rests on the source read above (L1) until it is; if a later check finds the bit clear while a vehicle is connected, 0xFE must be refused as unknown.
- **Refused 409 `controller_state_unknown`** for anything else:
  - the link down, or the reading older than the link's staleness bound;
  - 0x00 (boot lock), 0xFF (disabled, where the flag is invalid), or a fault state.
- **Checked twice:**
  1. when the descriptor identifies the image as foreign;
  2. **in the `config` task just before the `otadata` erase**, on a **controller reading taken after the request** (safety review 3, re-pass S1).
     - Why: `PUBLISH_REQ` only republishes the snapshot, whose `$GS` reading may be up to `status_ms` = 5000 ms old (`crates/rapi/src/link/config.rs` l.27), or may miss a lost `$AT`.
     - So the switch notes `t_req` and raises a new `STATUS_REQ` signal with `CORE1_WAKE`. Core 1 then asks the link for an immediate `$GS` (a new link input, `request_status_now(now)`, which puts a `$GS` at the head of the poll queue; it is read-only, so it is no new kind of command).
     - The check accepts only the **reply to a `$GS` sent at or after `t_req`**, with state and vflags received within 1000 ms of it. The link records the send time of the `$GS` whose reply it observed last (`Snapshot::status_sent_at_ms`, polled and resync `$GS` alike), on the same monotonic clock as `t_req`. A poll `$GS` already in flight at `t_req` is answered after it with a reading the controller took before it: received after `t_req`, it still does not count (safety review 2.8, item 2); `request_status_now` sends the next `$GS` once it is answered. If no counted reply arrives within 1000 ms (for example, a command in flight that times out), the answer is 409 `controller_state_unknown`.
     - **`$AT`.** An `$AT` received after `t_req` does not count on its own: like the poll in flight, it may have been sent before `t_req` and still be in the UART. Once a counted `$GS` reply is in, an `$AT` received after it was sent after it (the controller sends its frames in order), so it is newer: its state and vflags replace the reply's in the snapshot and the rule is applied to them (it can show a vehicle plugged in since). L1: `scenario_final_check_with_a_reply_to_a_request_sent_before_it` (api) and `a_gs_in_flight_at_the_request_is_marked_with_its_send_time` (rapi link).
     - The D7 spacing and the turn wait run in the same interval. Only then does the switch erase.
- **Window** (safety re-pass S3): from that reading to the reset.
  - It is bounded by the `otadata` erase, write and read-back (≈ 100–200 ms), then the restart request (≤ 3000 ms after the switch, the 2000 ms bound on writing the 202 included, D2), then the restart's own waits (≤ 2000 ms plus the log flush).
  - So it is ≤ about 5.5 s. The `Switched` state keeps a factory reset from stretching it (D2).
  - A vehicle plugged in during that window is handed to upstream (residual).
- **No handover command:** Nova sends nothing to "hand over" the controller. The only new link input is the read-only immediate `$GS`.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A'. Nova image in any state; foreign image only with no vehicle connected and a fresh reading, checked at the descriptor and just before the switch (chosen, owner answers Q1 and B)** | Two checks; the final one on an immediate `$GS` read after the request | The window above | Nothing |
| A. Foreign image refused only while charging (first draft, Q1 as first answered) | Same | Upstream starting a charge on a connected vehicle | Superseded by owner answer B |
| B. Refuse every update while charging | One check | Blocks updates during long sessions; inconsistent with the installer restart | — |
| C. Defer the restart until the session ends | A "switched, restart pending" state across hours | A power cut or crash boots the new image at an unplanned moment: rejected | — |

### D6. Flash-owner integration (D7 of m1-firmware-integration, reused unchanged)

- **Pipeline.**
  1. The HTTP task reads the body into the sector buffer of the work block and feeds the parser.
  2. When the buffer is full, or at the end of the body, it moves the block into an `OtaSector { upload, slot_offset, len }` request to the `config` task (a one-slot channel), and waits for the block to come back before reading more. TCP backpressure holds the sender meanwhile.
  3. The `config` task runs the sector as **separate flash calls**:
     - one erase (4 KiB);
     - one write per 1 KiB chunk, each its own D7 call (spacing, a control turn, core 1 held);
     - a read-back of the sector in 1 KiB reads into the block's read-back buffer, compared with the sector buffer. Reads are held like every run-time read (core 1 held for the read), but are neither spaced nor preceded by a turn wait (`flash.rs` l.15–16, D7 "Reads"; architecture re-pass A2).

     A mismatch or a flash error ends the update with 503 `storage_error`. There is no retry loop, so a failing flash is not hammered.
  4. The parser's final verdict (checksum, SHA-256, length) comes when the last bytes arrive, before the switch. The per-sector read-back plus the hash of the received bytes vouch for the stored image, so there is no second full read.
- **Priority** (safety review 4; architecture review 9).
  - **Between every two flash calls of an update** (each erase, each 1 KiB write, each read-back), the `config` task first serves any `Op` that `poll_write` has due.
  - The decision is a sans-IO stepper, `nvs_map::ota_plan::Stepper`: it is given "a config `Op` is due" and "the next OTA call", and returns which to run.
  - So an Off waits for at most the one OTA call in flight (an erase: 53.9 ms worst at L3 so far; datasheet class up to a few hundred ms, unverified for these chips), then the D7 spacing and turn wait, then its own store.
  - The heap rule of D4 keeps that store in the hot-cache tier: about 589 ms behind a collecting store at L2. Without the rule it could fall into the 5000 ms degraded case.
  - L1 simulates a whole sector with an Off staged at every call boundary (task 2.3). L2 and L3 measure an Off during an update (tasks 3.3 and 6.2: target ≤ 800 ms, bound 1000 ms).
  - **Residual: a slow erase breaks the 1000 ms bound** (safety review 2.8, item 3). The L1 model gives, for an Off staged as an erase starts: spacing and turn wait, the erase, the store's own spacing and turn wait, then the store. With the measured 54 ms erase and the worst collecting Off store measured at L2 (658 ms) it stays within 1000 ms. With a 400 ms erase (datasheet class, never observed on these chips) it is **1,277 ms**, which the m1-config D6 bound does not allow: its "operation in flight" clause covers a configuration store in flight, not an update erase plus a collecting store. m1-config is not amended. Instead the 400 ms row is labelled in the L1 test (`scenario_off_during_an_update`) as a would-breach row that only L3 can exclude, and L3 task 6.2 records the worst sector erase time observed during an update and asserts the Off stored within 1000 ms. If L3 sees erases slow enough to break it, the update must be paced differently (for example no slot erase while a collecting store is possible) before the change is archived.
- **Invariant.** The op plan only ever touches `[target.offset, target.offset + round_up(image_len, 4096))` and the inactive `otadata` sector. The running slot, `nvs` (through `RecordMap::outside`), the table and the bootloader are never written. This is property-tested at L1 and asserted again in the glue before each call.
- **Timing (estimate; architecture review 11).**
  - Per sector: 5 spaced calls × (20 ms + one turn) ≈ 105 ms, plus an erase (≈ 45–54 ms), plus 4 programs (≈ 3 ms each), plus receiving 4 KiB through a 1 KB TCP window (≈ 20–40 ms on a LAN): about 200 ms.
  - So ≈ 45 s for a 935 KB Nova image, ≈ 90 s for upstream 4 MB and ≈ 100 s for upstream 16 MB. Upstream's own `/update` takes 16.6 s; the pacing is the price of control turns and of the Off priority. L3 records the real figures.
  - A second sector buffer (+4 KiB heap) would overlap receiving with flashing. It is rejected until L3 shows a need.
  - During an erase, core-0 interrupts are off, so Wi-Fi is deaf (existing D7 risk). The spacing gives the radio time between calls.
- **Wear.** Each covered sector is erased once (229 for the Nova image, 452 for upstream 4 MB), never the whole slot. The switch costs one `otadata` erase; the new image's two state writes (invalidate, mark) are word writes with no erase (D7). Skipping sectors that already match was rejected: a rebuild changes almost every sector, so it would cost a read per sector for little saving.

### D7. `otadata` switch, rollback, power cuts and record formats

- **The switch** (`nvs_map::otadata::switch_entry`; L1 property tests against the existing `active_entry` rule, including the sequence-overflow edge):
  - the new sequence is the smallest `s > max(CRC-good sequences)` with `(s − 1) mod 2 = target index`, where CRC-good counts every entry whose CRC holds, whatever its state (`Invalid` and `Aborted` included). The image finds its own entry as the newest CRC-good one (below), so a dead entry left with a higher sequence for the same slot (both entries dead, sector 0 written) would otherwise be taken for it and the self-mark would never run (safety review 2.8, item 5; L1 `the_new_entry_is_the_running_images_own`); and the state is **`Undefined` (`0xFFFFFFFF`)**, not `New`: every bootloader boots it, and it is the one state from which Nova can reach `Invalid` and then `Valid` by clearing bits only (self-mark, below);
  - if no such `s` fits in a `u32` below `0xFFFF_FFFF` (the "erased" value), the switch refuses with 503 `storage_error` and writes nothing. This is unreachable in practice (one sequence step per update), but `switch_entry` is total;
  - the entry is written into the sector that does **not** hold the active entry (sector 0 when neither is valid), so the active entry is never touched;
  - the steps are the final charging check (D5), then one erase, one 32 B write and a read-back, through the flash owner, with `OTADATA_REWRITE` held as for the D9 mark, so a restart cannot cut it;
  - then the restart token is created (D2).
- **A switch call that fails** (safety review 2.8, item 1). The latch is `Switched` from before the erase (D2). Once the erase has begun, a failed call (the erase, the write, or a read-back that differs after a write that took) may leave a CRC-good `Undefined` entry for the new image in the inactive sector. With no restart requested, any later restart (a power cut, a crash, during a charge) would then boot the new, possibly foreign, image: the option C that D5 rejects. So the switch never ends in doubt:

  | After a failed switch call | Then | Outcome |
  |---|---|---|
  | The restore: the inactive sector erased again, its entry read back all 0xFF (`Stepper` `Action::Restore`, held by `OTADATA_REWRITE`) | Restore succeeds | `otadata` selects the running image as before: nothing switched, 503 `storage_error`, the latch leaves `Switched` (`Switching::restored`), so a factory reset and a new upload are allowed again; no restart |
  | | The re-erase fails, or the read-back is not blank | Treated as switched: 503 `storage_error`, the latch stays `Switched`, and the restart is requested at once (`Progress::Unrestored`, then `Action::RequestRestart` at the next step), so the new image, if selected, boots now and goes through its self-mark rather than at an unplanned moment |

  A due config `Op` still runs before each restore call (D6). L1: `scenario_switch_write_fails_after_the_otadata_erase` and `scenario_restore_of_otadata_fails` (`ota_stepper.rs`: each failing switch call, erase, write or read-back; each failing restore call), and for the latch `scenario_switch_write_fails_after_the_otadata_erase_releases_the_latch` and `an_unrestored_or_unreported_switch_stays_switched` (`firmware_update/tests.rs`). Once the switch has begun, the `config` task runs the stepper to `Switched`, `Restored` or `Unrestored` whatever the HTTP side does; a `Switching` dropped without an outcome stays `Switched` until the restart.
- **Boot after the switch: the self-mark (owner idea, 2026-12-13; supersedes "rely on the bootloader's rollback").** Nova rolls itself back, whatever the bootloader supports.
  - *Facts* (ESP-IDF v4.4.7 and v5.5, `bootloader_support/src/bootloader_common_loader.c`, Apache-2.0, facts only): `bootloader_common_ota_select_invalid` is `ota_seq == UINT32_MAX || ota_state == ESP_OTA_IMG_INVALID (3) || ota_state == ESP_OTA_IMG_ABORTED (4)`, and `bootloader_common_ota_select_valid` is "not invalid and `crc == crc32(seq)`". It holds with or without `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`. The boot slot is the valid entry with the higher sequence; with none valid it is the factory app, else `ota_0` ("No factory image, trying OTA 0").
  - *The two word writes.* A flash program only clears bits (1 → 0). The state word goes `0xFFFFFFFF` (switch) → `3` (**Invalid**, at boot) → `2` (**Valid**, at the healthy mark). Each is a 4-byte write at the word's own address, with **no erase**, and the CRC (over the sequence alone) and the label do not change.
  - *Torn writes* (checked bit by bit, L1 property tests): a cut inside a word write leaves a superset of the target's set bits. From `0xFFFFFFFF` to `3`, bits 0 and 1 stay set, so the word is `0xFFFFFFFF`, an unknown value (which the bootloader boots like `Undefined`) or `3`; never `4` (needs bit 1 clear) and never `New`/`Pending` (bits 0/1 clear). From `3` to `2` only bit 0 moves, so the word is `3` or `2`. Both are states the bootloader reads as "boot me" or "skip me", never as "no image".
  - *A torn invalidation is handled as the `Undefined` entry it was* (safety review 2.8, item 4). An unknown value whose bits include those of `3` is no ESP-IDF state; only a cut inside the `0xFFFFFFFF` → `3` write leaves one. The bootloader boots it, so the image treats it as `Undefined`: with a fallback it is not confirmed, the next boot writes `3` over it (clearing bits only) and the mark writes `2`; without one nothing is written and it counts as confirmed. Read as an ordinary unknown value ("confirmed, write nothing") it would have disabled the rollback. L1 `a_torn_invalidation_is_invalidated_again`, over every torn value.
  - *When it writes* (`nvs_map::otadata::Standing`, L1 decision function, one rule for every state):

    | Running image's entry | Early in boot (before core 1 and the radio) | At the healthy mark (30 s, D9) |
    |---|---|---|
    | `Undefined` (or a torn invalidation of it, above), a previous image would boot if it were invalid | word write `3` (after checking the previous slot's header magic `0xE9`) | word write `2`, no erase |
    | `Undefined`, no previous image (the other entry selects the same slot, a `factory` partition exists, or the other slot has no image header) | nothing | the invalidation was refused: with a fallback slot word write `2`; with none, nothing (cannot roll back) |
    | `Invalid` this image wrote (booted on a boot where the bootloader skipped it: only possible if that is the sole bootable choice) | nothing | word write `2` |
    | `New` (a bootloader without rollback left an entry written with rollback in its app, for example an upstream `/update`; with a rollback-capable bootloader it is `PendingVerify` by now) | with a fallback: the entry is rewritten as `Invalid` (one sector erase and one 32 B write; `0` cannot become `3` in place) | word write `2` (so the update costs one erase in all) |
    | `PendingVerify` (a rollback-capable bootloader set it) | nothing: that bootloader aborts it at the next boot | the D9 sector rewrite as today (one erase) |
    | `Valid`, an unknown value that is not a torn invalidation, or no entry for the running slot (blank `otadata`, a USB flash) | **nothing** | **nothing** |

    Nova's own switch always writes `Undefined`, so **Nova → Nova never erases after the switch**. An update from upstream may take the `New` row (one erase, at boot rather than at the mark).
  - *Normal boots write nothing.* Only the first boot after an OTA writes: `Undefined` → `3` early, `3` → `2` at 30 s. A boot whose entry is already `Valid`, or with no entry for the running slot (the bundled bootloader initialises a blank `otadata` itself with sequence 1 `Valid`), performs no flash write and no erase on the boot path or at the mark. L1: `scenario_normal_boot_writes_nothing_to_otadata`, `scenario_blank_otadata_nothing_written` and a property over arbitrary entries; L2: `test_scenario_normal_boot_writes_nothing_to_otadata`.
  - *Flash cost of one update* (Nova → Nova): the switch is one `otadata` sector erase and one 32 B entry write; then two 4-byte word writes (invalidate, validate), no erase. The old design (`New` → `Valid`) cost a second sector erase at the mark.
  - *After a rollback* the previous image boots on its own, still valid, and finds the newer entry for the other slot dead (`Invalid` or `Aborted`, CRC good): `Standing::last_update_failed`. It logs "the last update failed" at boot and publishes the state warning `last_update_failed` (task 3.2: a new code in `warnings`, next to `ap_password_default` and `storage_read_only`, with the API contract), which stays until the next switch overwrites that entry (the switch writes the sector that does not hold the active entry, that is the dead one). The UI shows it with the version that came back. A rollback-capable bootloader's `Aborted` counts too.
  - *Booted-slot detection* (D9 (4)) follows the bootloader's own rule: the active entry is the highest valid sequence, where valid excludes `Invalid` and `Aborted`, so after the self-invalidation the active entry is the previous one. The image finds its own entry as the newest CRC-good entry that selects the running slot, whatever its state (`OtaLayout::standing`); an entry for another slot is not its own, and an image running from a slot no entry selects is not marked.
  - *Gates.* "Confirmed" (D4 and the config gate of 2.7) is: the own entry is `Valid` (or an unknown value that is not a torn invalidation), or `Undefined` (or torn) with no previous image, or there is no entry at all (blank `otadata`, the default slot running). `Undefined` with a previous image, `Invalid` (this image's), `New` and `PendingVerify` are **not** confirmed, so an update is refused (409 `image_not_confirmed`) and a new record format waits, until the mark. `Marker`'s first sample therefore calls `ConfigManager::image_confirmed` only for the confirmed cases, and again after the mark (task 3.2). A unit that cannot roll back counts as confirmed too (`OtaLayout::image_confirmed`; final safety review 4.6, item S3): a table with no OTA layout (`OtaLayoutError::NotOta`) or an image running from no OTA slot (a factory app) never reaches the mark's write, and no rollback can bring an older image back to read its records, so the formats are released at the first sample (or by the mark, when every scan failed). Such a unit has no target slot, so an upload stays 409 `ota_unavailable`. An unusable `otadata` (`OtaLayoutError::Unusable`) stays unconfirmed: what its bootloader does with it is unknown. Residual (4.6 re-pass, documentation only): on a table with both a factory app and OTA slots, a factory app that boots because the OTA image failed briefly releases new record formats at its first sample; if the OTA image later boots again, it may not read them (fail-safe: an unreadable record is treated as absent, 0 mA or recovery required). No Nova layout has a factory app today.
  - *Consequences that are intended.* An image that never marks itself (storage read-only, an unreadable record, no network by the 90 s budget of D9) is replaced by the previous image at its next restart or power cycle: the same rule a rollback-capable bootloader enforces. A downgrade that cannot read newer records (D3) follows it too.
  - *Upstream → Nova.* A unit updated from upstream through its own `/update` gets an entry from esp-idf's `esp_ota_set_boot_partition`, `New` under an app built with `CONFIG_APP_ROLLBACK_ENABLE` (verified in upstream's `sdkconfig.defaults` for the 16 MB and S3 builds; the 4 MB core-2 build depends on Arduino's prebuilt sdkconfig, unverified) and `Undefined` otherwise. Nova's first boot then invalidates itself the same way (rows `Undefined` and `New` above), so a Nova crash in its first 30 s returns to upstream. That is wanted, and safe, with one caveat below.
  - *Residuals.* (1) A panic or reset **before** the invalidating write, which runs early in `storage::boot`, still loops: the entry is still bootable. (2) **Nova → upstream is not covered**: upstream's Arduino core (`initArduino`, `esp32-hal-misc.c`, 2.0.17 and 3.3.0) calls `esp_ota_mark_app_valid_cancel_rollback()` before `setup()` when the entry is `PendingVerify` and the weak `verifyOta()` (default true, not overridden by upstream) says so, so upstream marks itself valid in its first instant, and Nova cannot invalidate an entry upstream writes. Only a crash before `initArduino` rolls back. Gate 6.4 stands. (3) **Upstream → Nova with a crash before the mark**: Nova's first boot formatted upstream's `nvs` (D2 boot order) before it could crash, so the fallback boots upstream on a Nova-formatted `nvs`: upstream's configuration is lost, it starts on its own access point, and whether it boots cleanly or loops on that `nvs` is exactly what L3 task 6.4 checks. (4) The previous image is assumed bootable: only its header magic is checked before invalidating. (5) A `New` entry costs one erase at first boot, on the early path; a cut inside it falls back to the previous image (a desired outcome), a failed write after the erase leaves the sector blank, which also falls back. (6) The classic chip's booted-slot read (MMU entry 0) is L3 (task 9.6).
- **Bootloader probe (task 3.0, L2, the first stage that led to the self-mark: esp-emu 1.5.0, esp32s3, the bootloader that espflash 4.7.0 merges into `build.sh` images, "ESP-IDF v6.1-829-g9a97f6c54ec 2nd stage bootloader" in its log).** Tool: `tests/l2/ota_probe.py`; the images are `build.sh test esp32s3 --version-suffix a|b` and `--fail-boot 10 --version-suffix f` (commit ec21cc3: `0.0.0+ec21cc3.a` and `.b` differ in the app descriptor and have the same size, 952,304 B). The merged image of A is copied, B (or the fail-boot image) is written at `ota_1` (0x1F0000), and `otadata` gets the entry a switch writes: sequence 2 (`ota_(2−1) mod 2` = `ota_1`), state `New`, CRC 0x55F63774: `02000000 ff×20 00000000 7437f655`. Two layouts of the other sector: erased (a USB install) or sequence 1 `Valid` for `ota_0` (`01000000 ff×20 02000000 9a984347`). Both gave the same answers.
  - **(a) Boots `New`: yes.** Log: `boot: Loaded app from partition at offset 0x1f0000`, then `nova-esp32 0.0.0+ec21cc3.b built ...`.
  - **(b) Moves it to `PendingVerify`: no.** After 20 s (before the mark) the entry reads byte for byte as written, state `New`; no flash byte changed at all. At 31.1 s Nova's own mark wrote `otadata New -> Valid` (one sector erased, log line `image: running slot marked valid after 30 s of healthy running (otadata New -> Valid, one sector erased)`; the entry became `02000000 ff×20 02000000 7437f655`, the other sector untouched).
  - **(c) Rolls back after a panic before the mark: no.** The fail-boot image (panic at about 10 s, `custom_halt` reset, `rst:0x3 RTC_SW_SYS_RST`) booted from 0x1F0000 on every one of the 4 to 5 boots seen in 45 s (`Loaded app from partition at offset 0x1f0000`, banner `...ec21cc3.f` each time), never from `ota_0`; `otadata` stayed `New`, both layouts. A boot loop, not a rollback.
  - **Reading.** The bundled bootloader is built without `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE`: it prints nothing about rollback and a string search of the 32 KB it merges, and of the classic chip's `esp32-bootloader.bin` in the same espflash release, finds no "roll" or "pending" text (static evidence only; the classic chip's bootloader was not booted). So it gives no rollback of its own, which is why the self-mark above exists.
  - **Second probe: the states the self-mark uses (same tool, `--state`).** The bundled bootloader, seeded with sequence 2 for `ota_1`:

    | Entry for `ota_1` | Other sector | Slot booted (`boot: Loaded app from partition at offset`) |
    |---|---|---|
    | `Undefined` (`0xFFFFFFFF`) | blank, or sequence 1 `Valid` | `0x1f0000` (`ota_1`), entry unchanged |
    | `0xFFFFFFF3`, `0x7FFFFFFB` (torn supersets of `3`) | sequence 1 `Valid` | `0x1f0000`, entry unchanged |
    | `Invalid` (3) | sequence 1 `Valid` | `0x10000` (`ota_0`), "previous" image |
    | `Invalid` (3) | blank | `0x10000`, after "No factory image, trying OTA 0" |
    | `Invalid` (3), the `fail-boot` image in `ota_1` | sequence 1 `Valid` | `0x10000`, no loop |
  - **Not answered here (open for L3).** Whether the upstream bootloaders (IDF 4.4.7 on 4 MB units, IDF 5.5.5 on 16 MB units, the shipped units' bootloaders) enable rollback: esp-emu runs the bootloader merged in the image, and the units' own bootloaders are not available to it. The self-mark does not depend on it. The `Invalid` rule is the same function in their source (facts above); L3 6.2/6.5 confirm it on the real bootloaders.
  - **End to end, L2 (esp-emu esp32s3, bundled bootloader; `tests/l2/test_image_validity.py`, 13 passed).** The image booted from `ota_1` under `[seq 1 Valid, seq 2 Undefined]` logs `image: otadata entry invalidated in place until the healthy mark` at 78 ms; after 15 s the saved `otadata` differs from the seed by the four state-word bytes only (`ff ff ff ff` → `03 00 00 00`). The same flash booted again starts `ota_0` (`Loaded app from partition at offset 0x10000`), logs `image: the last update failed` and writes nothing. The `fail-boot` image (panic at 10 s) boots once from `0x1f0000`, then `ota_0`, no loop. A run to 45 s logs `marked valid after 30 s ... (otadata Invalid -> Valid, written in place, no erase)` at 31,083 ms and reads `02 00 00 00`. A `New` entry is rewritten as `Invalid` (`invalidated by rewriting the entry`), marked in place at 30 s. A `Valid` entry or `Undefined` with no previous image: `otadata` and all flash outside `nvs` byte-identical after 45 s. Images grow by about 4.1 KB (release esp32 907,088 → 911,328 B; test esp32s3 953,184 → 957,280 B), under the 1,074,560 B gate.
- **Nova → upstream** (safety review 8).
  - Upstream marks itself valid in its first instant: Arduino-ESP32's `initArduino` (2.0.17 and 3.3.0, `cores/esp32/esp32-hal-misc.c`) calls `esp_ota_mark_app_valid_cancel_rollback()` before `setup()` when the entry is `PendingVerify` and `verifyOta()` (weak, default true; upstream does not override it or `verifyRollbackLater()`) allows it. Upstream's `sdkconfig.defaults` sets `CONFIG_BOOTLOADER_APP_ROLLBACK_ENABLE` and `CONFIG_APP_ROLLBACK_ENABLE` (core-3, 16 MB and S3 builds; the 4 MB core-2 build follows Arduino's prebuilt sdkconfig, unverified).
  - So the bootloader returns to Nova only if upstream fails before `initArduino`. A failure after it, such as a boot loop on the Nova-formatted `nvs`, is not rolled back, and the way back is USB. Nova cannot invalidate an entry upstream writes.
  - That is why **L3 task 6.4 on the 4 MB bench board (USB at hand) is a hard gate before task 6.6 on the test EVSE (no USB)**.
  - The switch never touches Nova's records, so a rollback to Nova finds them as they were.
- **Record formats wait for the mark** (safety review 7, re-pass S5).
  - Until the running image is marked valid, the configuration layer writes only **rollback-safe** records, and runs no format migration.
  - A rollback-safe record is one whose kind and version every image this one may roll back to can read. The image carries that set as a constant (`ROLLBACK_SAFE`: kinds with their version).
    - An existing record is rewritten in the version it was read in.
    - An **absent** record is created only if its kind and version are in the set; otherwise its write waits for the mark.
    - The user record is never deferred, whatever the set: it carries the Off (m1-config D6), and a deferred Off would let a stored Normal resume. A user format the previous image could not read would come back there as unreadable, which starts Off (m1-config D4); a compile-time assertion keeps the user record's current version in `ROLLBACK_SAFE` anyway.
    - A deferred job stays queued (a second one for the same record is `Busy`), is not due (no busy loop), shows in `ConfigManager::writes_wait_for_mark`, is written after `ConfigManager::image_confirmed`, and is refused by a factory reset like any queued job.
    - Nothing relies on older images ignoring unknown keys or versions. m1-config D4 would read those as unreadable, and fail safe.
  - So a rollback to the previous image finds every record it can read, and no record it cannot.
  - Today every kind (installer, user, system, credentials, provisioning) is version 1 and in the set, so the rule costs nothing.
  - It is an L1 test now (task 2.7, with a fake new kind and a fake version 2). The first format bump or new record kind must update the set and route its migration through it.
- **Power cuts.**

  | Cut during | State on the next boot |
  |---|---|
  | The slot erase or write | `otadata` untouched → the running Nova boots; the partial slot is harmless |
  | The `otadata` erase or write | The active entry is in the other sector → the running Nova boots (the torn entry fails its CRC and is ignored, D9 (3)) |
  | The restore after a failed switch call (re-erase, read-back) | The running Nova boots, or the new image if the entry written before the failure survived the cut (the validated image; it self-marks as after any switch) |
  | After the `otadata` read-back, before or during the restart | The new image boots (validated) |
  | After the `otadata` read-back, before the new image's invalidating write (a few hundred ms) | The new image boots again: the entry is still `Undefined` |
  | The new image's first 30 s (any crash, watchdog reset or power cut after the invalidating write) | **The previous image boots, under any bootloader**: the entry reads `Invalid` and is skipped (bundled bootloader probed, L2) |
  | The invalidating word write | A torn word is `Undefined`, an unknown value or `3`: the new image boots again or the previous one does, never nothing; a new image that boots again on a torn word invalidates it again (item 4 above) |
  | The D9 mark of the new image (word write `3` → `2`) | The word is `3` (previous image) or `2` (new image): one bit; no erase, so no window with a blank entry |
  | The rewrite of a `New` entry (upstream update, bootloader without rollback) | The old entry (new image) or one that fails its CRC (the other sector: the previous image) |

### D8. Size and slots

- The device checks the image against the **target slot size read from the partition table**: 1,966,080 B on the 4 MB layout and 6,553,600 B on the 16 MB layout. This is checked at admission from `Content-Length` (413) and again from the image end.
- The slot must also end within the flash capacity (D4), which task 6.5 records on the test EVSE.
- The D14 build gate (1,074,560 B without TLS) stays a build-time budget for Nova images. The device does not enforce it, so a later TLS image (≤ 1,474,560 B) installs without a firmware change.
- Measured:
  - Nova (935,312 B) and upstream 4 MB (1,848,192 B) fit both layouts;
  - upstream 16 MB (2,026,720 B) fits only the 16 MB layout.
- Image size of this change (task 4.1): release esp32 913,280 → 949,248 B (+35,968 B), `test` esp32 942,000 → 981,328 B (+39,328 B), `test` esp32s3 958,800 → 1,002,144 B. All are under the 1,074,560 B gate (headroom 125,312, 93,232 and 72,416 B). The glue first added 39,136 B to release esp32; the trim of task 4.1 gave 3,168 B back. About 15 KB of the growth is the `config` task's update code, 5.7 KB the upload route, 7 KB the host crates' parser, plan and admission (not touched), the rest generic helpers and log sites.

### D9. QB: importing upstream's Wi-Fi settings (owner Q2: not in this change)

- Upstream keeps its configuration in an Arduino `EEPROM` area of 4096 B (`app_config.cpp` l.58, 618), which is an NVS blob in Arduino-ESP32.
- An import would need an ESP-IDF NVS page and blob parser plus upstream's JSON. It would run on the boot path before the first-boot format, on untrusted flash, and would need fuzzing: about a week.
- It is a follow-up change if still wanted. Nothing here blocks it.

### D10. Code placement

| Where | What |
|---|---|
| `crates/nvs-map` | `app_image` (parser and verdict; adds `sha2`, already in the lockfile), `otadata::switch_entry`, `OtaLayout` with slot sizes, `ota_plan` (sector ops, the range invariant, the scheduling `Stepper`). Host-buildable, `no_std` |
| `crates/api` | `firmware_update`: body-less admission and precedence on typed inputs (published OTA state, latch, reset latch, hub budget, heap figures, the foreign rule over a `Snapshot`), the step-up PIN header decode, the refusal codes, the 202 and progress DTOs; the only constructor of `api::reset::Restart` for a switch (re-pass A5); the `Switched` latch state that refuses a factory reset; `route::Request::query`; the `Upload` hub slot kind in `ws`; `limits.controller_max_ma`; `api/openapi.yaml` |
| `crates/evse-core` | `ChargerState` exposes `controller_max_ma` (from `controller_max_a`) |
| `crates/rapi` | `link::request_status_now(now)`: one `$GS` at the head of the poll queue (re-pass S1), and `Snapshot::status_sent_at_ms`, the send time of the `$GS` last answered (safety review 2.8, item 2), L1-tested |
| `crates/config` | The record-format rule of D7 (`ConfigManager` takes "image confirmed" and the `ROLLBACK_SAFE` set) |
| `firmware/esp32` | The pre-`read_body` branch in `http.rs`, the boxed upload future, the timeouts, the PIN step through `InstallerAuth`, the OTA branch of `config_task.rs` (stepper, switch, `OTADATA_REWRITE`, the 3000 ms restart deadline in its select loop), `STATUS_REQ` handling on the control side, `reset_path::Held::restart`, the `Marker`'s published OTA state, the progress atomics. Kept thin |

Rejected: a new `ota` crate. `nvs-map` already owns the flash formats, and a crate boundary would add nothing.

## Failure modes

| Failure | Behaviour |
|---|---|
| Client disconnects, stalls 10 s, or exceeds 300 s | Aborted, latch released, `otadata` untouched, the running image keeps running |
| Client never reads the 202 | The restart follows: the token drops after the 2000 ms write bound, and the `config` task requests it unconditionally 3000 ms after the switch |
| Factory reset requested after the switch | 503 `busy` until the restart (`Switched`) |
| Final vehicle check without the reply to a `$GS` sent after its request, within 1000 ms | 409 `controller_state_unknown`, nothing switched |
| Hostile or corrupt body (wrong chip, bad segments, bad hash, lying length) | The total parser refuses with 422 before the switch; at most the inactive slot was written |
| Stolen session token without the PIN | 401 `pin_required` / `wrong_pin`; wrong PINs feed the shared lockout |
| `Content-Length` larger than the slot | 413, connection closed, nothing written |
| Foreign image without confirmation | 409 before any erase |
| Foreign image with a vehicle connected, or the state unknown | 409 `vehicle_connected` / `controller_state_unknown`, at the descriptor and again just before the `otadata` erase, on a `$GS` received after the request |
| Flash write or read-back failure | 503 `storage_error`, no switch, no retry loop |
| A switch call fails (`otadata` erase, write or read-back) | The inactive sector is erased again and read back blank: 503 `storage_error`, nothing switched, the latch released; if that fails, treated as switched and the restart requested at once (D7) |
| User Off during an update | Served before the next flash call (D6); stored within the m1-config D6 bound |
| Factory reset or installer restart during an upload | Its restart cuts the upload; nothing switched |
| Restart requested during the `otadata` write | Held by `OTADATA_REWRITE` until the read-back |
| Power cut at any step | D7 table: the old or the new validated image boots |
| New image crashes before its first target | Previous image (self-mark, D7); a crash before the invalidating write, a few hundred ms into boot, is a boot loop (residual), with no pulse, so 6 A ≤ 30 s after the last pulse |
| New image never marked (stays unconfirmed) | It writes no new record format, so a rollback reads every record |
| Upstream fails after marking itself valid | No rollback; USB (gate 6.4 before the test EVSE) |
| Comms loss during an update | A Nova image switches; a foreign image is refused (`controller_state_unknown`) |
| Low heap | 503 `busy` at admission |
| Update right after boot | 409 `image_not_confirmed` until the D9 mark |
| A normal boot (entry `Valid`, or blank `otadata`) | No `otadata` write and no erase on the boot path or at the mark |
| Rolled back by the self-mark | The previous image reports `last_update_failed` until the next switch |

## Risks / Trade-offs

- [Upstream on a Nova-formatted `nvs`: never observed, since the spike runs left `nvs` untouched] → L3 task 6.4, a hard gate before 6.6. Arduino-ESP32 is expected to erase and re-initialise an NVS it cannot read (unverified). If upstream boot-loops instead, the fallback is that the foreign switch also erases `nvs`. A later rollback to Nova would then come back unclaimed (claim reopened), so that fallback needs an owner decision and a safety review.
- [The bundled bootloader does not move `New` to `PendingVerify` and does not roll back (probed, L2)] → the self-mark (D7) makes the rollback independent of the bootloader. Its residuals (a reset before the invalidating write, Nova → upstream, upstream → Nova with a crash before the mark) are listed in D7.
- [Upload ≈ 45–100 s, against 16.6 s for upstream] → it is the cost of the Off priority and the pacing. A second buffer is the tuning option.
- [Core-0 stack and static futures] → the upload future is boxed and the work block is on the heap. Task 4.1 records the margins (1,888 B `test` and 2,208 B `release` before this change).
- [The foreign-image window (D5)] → bounded to one turn, the `otadata` write and the restart's waits; flagged for safety review.
- [Downgrades that cannot read newer records] → never marked → rollback (D9, accepted).
- [Wrong upstream build for the board] → the slot size refuses the 16 MB build on 4 MB layouts. A 4 MB build on a 16 MB layout fits and is the installer's choice (L3 uses the matching build).

## Migration Plan

1. Land groups 1–4. L2 scenario 13 passes on esp32s3.
2. L3 on the 4 MB board: Nova → Nova, Off during an update, power cuts, Nova → upstream → Nova (task 6.4, the gate).
3. Test EVSE: upstream → Nova through upstream's `/update` (Nova's first run on the upstream 16 MB layout), then Nova → Nova, then Nova → upstream.

Rollback of this change: a unit that has it can install an image that does not; nothing on flash changes format.

## Open Questions

Answered by the owner on 2026-12-13:

- **Q1. Updates during a charge:** a Nova image installs in any state, like the installer restart. A foreign image is refused while charging or when the state is unknown. **Tightened by answer B below.**
- **Q2. QB, import of upstream's Wi-Fi settings:** not in this change, as recommended. A follow-up change if still wanted after the test EVSE runs (D9).
- **Q3. Confirmation shape for foreign images:** one request with `?confirm=foreign-image`, after a UI dialog that shows the file's descriptor, as recommended.
- **Q4. Signatures:** no image signature is planned for now, in M1 or later (this differs from the recommendation, which was Ed25519 in M5). An installer session (plus the step-up PIN, answer A) authorises any image. The D3 table stays as a record of the options. **Accepted residual risks (owner answer C):**
  1. Any installed image, Nova or not, owns the RAPI line. It can disable the controller's self-tests (`$FF G 0`, `$FF R 0`, `$FF F 0`) and rewrite the controller's stored maximum (`$SC n M`). Nova never sends these in normal paths, but nothing on the controller stops another firmware from doing so. The installer PIN is the only barrier.
  2. "Nova" is only `project_name == "nova-esp32"` in the app descriptor. A foreign image renamed to it skips the confirmation and the no-vehicle rule, and installs like a Nova update.

Answered by the owner on 2026-12-13, after the safety review:

- **A. Step-up authentication:** every upload carries the installer PIN again, in the `Nova-Installer-Pin` header, verified like a login and counted in the same lockout (D2).
- **B. Foreign images only with no vehicle connected:** state 0x01, or sleeping (0xFE) with the EV flag clear, on a fresh reading; anything unknown is refused. The UI dialog shows the controller's stored maximum next to Nova's installer maximum (D2, D5). Nova images still install in any state.
- **C. Accepted residuals:** recorded under Q4.

No new owner question is open.

## Review record (2026-12-13)

- **Safety review, PASS WITH FIXES:**
  - 3: D2 restart token and fallback, D5 final check on a published snapshot;
  - 4: D6 priority per call;
  - 5: D4 heap rule;
  - 6: D5 "before its first target", plus a test;
  - 7: D7 record formats;
  - 8: D7 Nova → upstream, and the 6.4 gate;
  - 10: tests for every scenario;
  - the `switch_entry` overflow proptest.
- **Architecture review, FIX before implementation:**
  - 1: timeouts, D2;
  - 2: refusals and `finalize`, D2;
  - 3: the pre-`read_body` branch and the `query` field, D2 and D10;
  - 4: the published OTA state with sizes, and blank vs not-OTA, D4;
  - 5: flash capacity, D4 and D8;
  - 6: the hub `Upload` slot, D4;
  - 7: block ownership and the read-back buffer, D4 and D6;
  - 8: with safety 3, D2;
  - 9: the `Stepper`, D6;
  - 10: `try_box_with` and the margins, D2 and Risks;
  - 11: timing, D6;
  - 12: L2 task 3.0 and the test images, tasks;
  - 13: `STATE_BUF`, the WebSocket push and the segment-length rule, D2 and D3.
- **Rejected:** nothing. The optional segment-length rule (architecture 13) is taken, because all three real images satisfy it.

Re-pass of e2dfb57 (2026-12-13):
- **Safety re-pass, PASS WITH FIXES:**
  - S1: immediate `$GS` read after the request, D5;
  - S2: unconditional 3000 ms deadline in the `config` loop, D2;
  - S3: the handover window ≤ about 5.5 s, and the `Switched` state refusing a factory reset, D2 and D5;
  - S4: tests;
  - S5: absent records and the `ROLLBACK_SAFE` set, D7;
  - plus the EV-flag check on 8.2.3.EU in task 6.6.
- **Architecture re-pass, OK with small fixes:**
  - A1: refusal timing as picoserve does it, D2;
  - A2: reads are held but not spaced, in the spec;
  - A3: the heap cost is the block plus the boxed future, D4;
  - A4: unpublished OTA state, and read-only storage read live, D2;
  - A5: the `Restart` and `Held` constructors, D2 and D10;
  - A6: what `curl` reports, tasks 3.1 and 3.4.
- **Rejected:** the "read one byte past the buffer" variant of A1 (D2: it hides pre-body refusals behind a reset).
