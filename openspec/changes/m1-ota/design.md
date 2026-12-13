# Design

## Context

- Owner, 2026-12-13: Nova OTA is needed before Nova goes on the test EVSE (16 MB `openevse_wifi_v1`, ESP32 v3.0, controller 8.2.3.EU, now running upstream v6.0.0). The USB dongle stays on the 4 MB bench board, so the way back from Nova to upstream on the test EVSE must also be an OTA. This change is the one owner Q2 foresaw (m1-firmware-integration design, "Owner answers (2026-12-09)", Q2, QA, QB).
- Depends on:
  - `m1-firmware-integration`: the flash owner and `ParkedFlash` (D7), image validity and the `otadata` code in `nvs_map::otadata` (D9 "As built (task 6.3)"), the restart path and its `OTADATA_REWRITE` hold, the connection budget (D12) and the size gate (D14);
  - `m1-api-v1`: the installer session (D11), the route precedence and error model (D4), cross-origin rules (D9);
  - `m1-config`: the D6 bound "Off stored within 1000 ms" and its degraded case.
- Facts, with their evidence level:
  - **Upstream v6.0.0 `/update`** accepts a raw app image (`Content-Type: application/octet-stream`) and refuses multipart with 413. A 935 KB Nova image took 16.6 s on the 4 MB board, followed by one `SW_CPU_RESET`. L3, m1-firmware-integration 9.6, 2026-12-13.
  - **Partition tables.**
    - 4 MB: `otadata` 0xe000; `app0` 0x10000 and `app1` 0x1f0000, each 0x1e0000 (1,966,080 B).
    - 16 MB: the same, but `app0` 0x10000 and `app1` 0x650000, each 0x640000 (6,553,600 B).
    - `nvs` is at 0x9000 in both. Nova reads the table at run time (D9, `OtaScan`).
  - **Image headers, read on 2026-12-13 with a throwaway script that walks the ESP-IDF app image format** (L1 measurement on the files, not a Nova test):

    | Image | Bytes | chip id | min/max rev (full) | hash appended | checksum, SHA-256 | flash-size nibble | app descriptor `project_name`, version, IDF |
    |---|---|---|---|---|---|---|---|
    | `nova-test-esp32.bin` (33918c9) | 935,312 | 0 | 100 / 399 | yes | both OK, image end = file length | 4 MB | `nova-esp32`, `0.0.0+33918c9`, `0.0.0` |
    | upstream `openevse_wifi_v1.bin` | 1,848,192 | 0 | 0 / 65535 | yes | both OK, end = length | 4 MB | `arduino-lib-builder`, `esp-idf: v4.4.7 …`, `v4.4.7-dirty` |
    | upstream `openevse_wifi_v1_16mb.bin` | 2,026,720 | 0 | 0 / 65535 | yes | both OK, end = length | 16 MB | `openevse_esp32_firmware`, `v6.0.0`, `5.5.5` |

    **Correction to the brief:** the upstream 16 MB app (2,026,720 B) does **not** fit a 4 MB slot (1,966,080 B). Only `openevse_wifi_v1.bin` fits there. The slot-size rule (D8) refuses the 16 MB build on a 4 MB layout before anything is written.
  - **Rollback.** Upstream's bootloaders rolled a failing spike image back to the previous slot: on 4 MB (IDF 4.4.7) and on 16 MB (IDF 5.5.5), with the spike writing the new entry as its OTA library does. Owner answers QC (d), L3 2026-12-09. The prebuilt bootloader that espflash bundles (USB installs, L2) is not characterised: rollback is unverified there (task 3.6).
  - **Flash timing.** The worst erase measured on silicon is 53.9 ms (16 MB board, task 9.4, 600 erases, L3). At L2, 28,000 erases of churn ran with no control turn missed (task 7.2). The m1-config D6 Off bound holds at L3 for config stores.
  - **Heap and stack.** About 105 KB is free at rest on the classic chip (L3, task 9.3), above a 32 KB floor on HTTP buffers. The `config` task's static future sits on the core-0 stack, whose link margin is 112 B in the `test` image and 888 B in `release` (D14).
  - **picoserve 0.21.0** reads a body incrementally (`RequestBody::reader()`, with the read timeout, `src/request.rs` l.569; L1 reading of its source). Nova's HTTP buffer is 2048 B per connection, and `TCP_RX` is 1024 B.

## Goals / Non-Goals

**Goals:**
- Nova → Nova and Nova → upstream over the local API, using the same raw-body tooling as upstream (`curl --data-binary`).
- Nothing is switched unless the whole image was received, is valid for this chip and slot, and reads back as written.
- Control keeps running during the upload, and a user Off is still stored within the m1-config D6 bound.
- A power cut at any point leaves a bootable unit.
- Wear: one erase per sector the image covers, plus one `otadata` erase at the switch.

**Non-Goals:** signatures and anti-rollback (M5), pulls from a URL, upstream settings import (QB), repartitioning, flash encryption, the UI page, MQTT/HA update entities (M3), and upstream → Nova (upstream's own `/update`).

## Decisions

### D1. Library choice: Nova's own image and `otadata` code, through the existing flash owner (asked by the owner, 2026-12-13)

The question is whether Nova uses an OTA crate or its own code.

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Nova's own code (chosen).** `nvs_map::app_image` (streaming header, segment, checksum and SHA-256 parser) and `nvs_map::otadata::switch_entry` (next sequence and target sector), both sans-IO, with every erase and write through `ParkedFlash` (D7) and the `config` task | ≈ 300 lines in host-tested crates plus glue. The `otadata` reader/CRC and the booted-slot detection already exist and are property-tested (task 6.3) | Our parser must match the ESP-IDF format; checked against the three real images above and the IDF docs (task 1.1) | Nothing. Signatures (M5) add a trailer check to the same parser |
| B. `esp-bootloader-esp-idf` 0.7.0 `OtaUpdater` (official esp-rs, already a dependency, MIT OR Apache-2.0) | Small glue | Its `FlashStorage` is the type alias `esp_hal::flash::Flash<'d, Blocking>` (`src/flash/mod.rs`; the internal `FlashAccess` trait is `#[doc(hidden)]` and implemented only for that type and a `std` mock). It therefore needs a second flash driver on the `FLASH` peripheral, which esp-storage's `FlashStorage` already consumes. It runs blocking calls with no D7 spacing, no control-turn wait and no core-1 hold, and stages through a 256 B bounce buffer on the stack. `OtaUpdater::new` also needs a `[u8; PARTITION_TABLE_MAX_LEN]` (0xC00 = 3 KB) buffer. Task 6.3 already left it for these reasons (D9 (3)) | A second flash owner |
| C. `esp-hal-ota` 0.7.2 (third party, MIT, github.com/filipton/esp-hal-ota) | Small glue | `Ota<S: ReadStorage + Storage>` uses the blocking, read-modify-write `embedded_storage::Storage`. Over esp-storage 0.11.0 each `write` call reads, erases and rewrites the whole sector through a 4 KiB stack buffer (`src/storage.rs` l.74–93), so streamed chunks erase each sector several times (wear) and cannot yield for the D7 spacing. A blocking adapter over the async `ParkedFlash` would stall the core-0 executor, user Off store included. It checks a CRC-32 only: no header, chip or SHA-256 check. `booted_partition()` reads the MMU through the `esp32` PAC ^0.41, while esp-hal 1.3.0 locks 0.43.0 (`firmware/esp32/Cargo.lock`), so a second PAC copy comes in with that feature. It is a single-maintainer crate (repo README and lib.rs read 2026-12-13; crates.io metadata from the coordinator) | Flash-owner bypass, wear, PAC duplication, maintenance |

No crate can be driven through Nova's flash owner as published: B is tied to a concrete esp-hal type, and C to a blocking read-modify-write trait. A is the smallest change that keeps D7's single owner. No licence question arises, because no crate is added. `sha2` 0.10 is already in the tree through `api`.

### D2. API

- **Route.** `POST /api/v1/installer/firmware`, installer level.
  - Body: the raw app image (`Content-Type: application/octet-stream`, exact, case-insensitive, no parameters).
  - `Content-Length` is required. `Transfer-Encoding` and a repeated or malformed length are refused 400 (the existing `framing_is_bad`). A missing length is 411 `length_required`.
  - The only query parameter accepted is `confirm=foreign-image` (D3). Any other query is 400 `invalid_body`.
  - No `/update` alias: no legacy API (hard rule). Tools send the same raw body to a different path with a Bearer token: `curl -H "Authorization: Bearer $T" -H "Content-Type: application/octet-stream" --data-binary @img.bin http://nova/api/v1/installer/firmware`.
- **Why a raw body.** It is streamable with a fixed buffer and needs no multipart parser. Like `application/json`, the media type forces a CORS preflight, which Nova never answers. A plain HTML form can post multipart without a preflight; that is refused 415.
- **Precedence**, extending m1-api-v1 D4. The 1024 B body bound does not apply to this route.
  1. 403 (Host, Origin);
  2. 404, 405;
  3. 400 framing, 411;
  4. 413 `image_too_large {max_bytes}` when the length exceeds the target slot;
  5. 415;
  6. access control: the PIN-state 409, then 401, then 429;
  7. admission: 503 `busy` while a factory reset holds the latch; 409 `update_in_progress`; 409 `image_not_confirmed`; 503 `too_many_clients` when the long-lived budget is full (D4); 503 `busy` when the 4.5 KB work block cannot be allocated above the heap floor;
  8. the body (D3).

  Every refusal answered before the body is consumed closes the connection. It never drains megabytes.
- **Success.** `202 {"project": "...", "version": "...", "foreign": bool}`. The fields come from the image's app descriptor, bounded strings (32 B each, as in the descriptor), with non-UTF-8 bytes replaced. The answer is sent after the switch, and the restart follows through the existing restart path, which waits for a pending Off store (firmware-runtime "Restart does not lose a stored Off"). Once switched, the restart happens even if the client is gone.
- **Body refusals** come after a partial read; the server stops reading, answers and closes the connection.
  - 422 `invalid_image {reason}`, where `reason` is one of `magic`, `chip`, `chip_revision`, `segments`, `no_app_descriptor`, `no_hash`, `checksum`, `sha256`, `length`.
  - 409 `confirmation_required`, `charging`, `controller_state_unknown` (D5).
  - 503 `storage_error` (an operation failed or a read-back mismatched).
  - A client that stops sending is cut by the read timeout. Nothing is switched.
- **Progress.** While an update runs, the state document carries `firmware_update: {received_bytes, total_bytes}`, and `null` otherwise. It is additive in v1 and sent over the WebSocket under the existing 1000 ms rate limit. The uploading browser shows its own XHR upload progress. The field lets other clients (a second browser, HA in M3) show "updating, restart coming".
- **Concurrency and abort.**
  - One update at a time: a latch taken at admission and released by a drop guard on every exit path, as the WebSocket `Client` guard does.
  - Abort means closing the connection. There is no abort route (YAGNI). An aborted update leaves the inactive slot partly written and `otadata` untouched, which is harmless: the next update rewrites the slot.
  - An installer restart or a factory reset during an upload wins: its restart cuts the upload.
- **What the UI and HA show** (UI work belongs to the Web UI change):
  - a file picker, then the image's descriptor, read in the browser from bytes 32–288 of the file;
  - for a non-Nova image, a confirmation dialog ("this replaces Nova; settings are not kept; the other firmware takes over the charger");
  - an upload bar, then "restarting", then a poll of `/api/v1/info` until the version changes, or a rollback message if the old version comes back after about 120 s.
  - HA (M3) shows `firmware_update` as an attribute and does not drive updates in v1.

### D3. Image validation (streamed, before any switch)

`nvs_map::app_image::Parser` is a total, sans-IO state machine. It is fed arbitrary slices and gives the same verdict for any split of the same bytes.

1. **Header** (24 B), with offsets per the ESP-IDF "App Image Format" (`esp_image_header_t`), checked on the three images above:
   - the magic is 0xE9;
   - the segment count is 1 to 16;
   - `chip_id` equals the running chip (ESP32 = 0, ESP32-S3 = 9);
   - `min_chip_rev_full` ≤ the running revision;
   - `max_chip_rev_full` ≥ the running revision, unless it is 0 or 0xFFFF ("unset", as the IDF bootloader's `IS_MAX_REV_SET` reads it: unverified, task 1.1 confirms in the IDF source);
   - `hash_appended` is 1, so an image without the SHA-256 is refused `no_hash`.

   The SPI mode and flash-size fields are not judged: the bootloader uses its own (fw-std bench note, D14).
2. **Segments.** Each 8-byte segment header is followed by its data, and the running length must stay within `Content-Length`. The XOR checksum starts at 0xEF and covers the segment data bytes. It is checked at the last byte of the 16-byte-padded block. The SHA-256 covers every byte up to and including the checksum and is compared with the 32 trailing bytes. Image end = `Content-Length`, exactly, or the image is refused `length`: no trailing data. Upstream signed images append a 512 B trailer; they are not shipped (§21.7 item 3). M5 relaxes this rule together with signature checking.
3. **App descriptor**: magic 0xABCD5432 at offset 32, the start of the first segment's data. Without it, the image is refused `no_app_descriptor`. **Nova** means `project_name == "nova-esp32"` (the firmware package name, `esp_app_desc!` in `main.rs`). Anything else is **foreign**.
4. **Foreign images** need `confirm=foreign-image` (§21.7 item 4, "behind installer confirmation"). The descriptor is complete after byte 288, and nothing is erased before the first 4 KiB sector is buffered. So a missing confirmation is refused 409 `confirmation_required` with the flash untouched. The flag is a permission: a Nova image sent with it is accepted as Nova.
5. **What is not checked:**
   - segment load addresses (the bootloader refuses bad ones and falls back to the running slot: availability, never a wrong boot);
   - whether a foreign build suits the board (D8; the installer picks `openevse_wifi_v1.bin` for 4 MB layouts and `_16mb` for 16 MB);
   - Nova versions: a downgrade is allowed, and a downgrade that cannot read newer records never marks itself and rolls back (D9, accepted).
- **Signatures and anti-rollback.** The owner has not asked for them, and plan M5 holds them.

  | Option | Cost | Risk |
  |---|---|---|
  | Ed25519 over the image, Nova release key, checked in the parser (M5 candidate) | A key in CI, ≈ 10–20 KB of code (estimate) | Foreign images would need the confirmation path anyway, so it only stops unsigned Nova look-alikes. A lost key means USB re-flash |
  | Secure version + eFuse anti-rollback | eFuse burns, irreversible | Blocks the way back to upstream and bench downgrades: rejected |
  | Soft refusal of older Nova versions | Small | Blocks bench rollbacks; the gain is small because installer access already implies control: not now |

  Today an installer session can install any image. The controller's own maximum and its safety checks still bound what any firmware can do electrically.

### D4. Admission rules (before any byte is written)

- **The running image must be confirmed.** `otadata`'s selected slot must be the running slot (D9 (4) detection), and its state must be `Valid` or `Undefined`. Blank `otadata` with `ota_0` running also counts. Otherwise the answer is 409 `image_not_confirmed`.
  - Why: an update on top of an unconfirmed image would leave two unconfirmed entries. A failure of the new image would then roll back into an image never shown healthy, or into neither.
  - Cost: no update within about 30 s of a boot (about 90 s when the home network is down, D9). A unit whose storage is read-only never marks itself, so it cannot be updated over the air; it needs USB anyway (D7).
- **Target slot:** the `ota_N` partition that is not running, of exactly two (both tables). Any other table is refused 409 `image_not_confirmed`; it is not an OTA unit (`OtaLayoutError`).
- **One update at a time; factory reset latch** → 503 `busy`.
- **Long-lived connection budget.** An upload holds an HTTP connection for about 30–60 s. It counts against the per-interface budget of long-lived clients that WebSocket clients use (station: 3, so 4 of 7 stay for commands; AP: 1 of 2). A full budget answers 503 `too_many_clients`. The `http-server` requirement "Commands always find a connection" is therefore unchanged. The cost: an upload is refused while 3 WebSocket clients are connected on the station interface.
- **Heap.** One block of about 4.5 KB (a 4 KiB sector buffer, the parser with its SHA-256 state, the descriptor strings) is taken with `try_box`, above the 32 KB HTTP floor, and freed at the end. The `config` task only gets a reference to the block per operation, so its static future grows by a few words (D14 link margin).

### D5. Charging safety during an update (safety-relevant: `safety-reviewer`, task 0.2)

**What happens to the charger.**
- **During the upload**, control runs normally. Every flash operation holds core 1 as config stores do (D7, measured above). An update adds about 230 (Nova) to 500 (upstream 16 MB) erases, against the 28,000 of the L2 churn run. Only 600 have been measured at L3, so L3 tasks 6.2 and 6.5 record the RAPI gaps during a real update.
- **During the restart**, Nova is away about 0.4–0.65 s from reset to its first frame (L3, 4 MB, 9.6), then it resyncs.
  - The controller keeps its last current. That current is bounded by the controller's own maximum and by what Nova last applied (min-combined).
  - A resync never pulses the heartbeat (link D7). So an image that crash-loops cannot hold off the controller's 6 A fallback, which comes ≤ 30 s after the last pulse.
  - A rollback-capable bootloader reverts an image that resets before its 30 s mark (L3 with the spike, D7 below). A hang is reset by the watchdog: the boot budget is 60 s, then ≤ 15 s (D9).
  - Mode Off is stored and survives, but a user pause does not (charge-control failure modes, "Nova restart").
- **A Nova → Nova update is therefore the existing installer restart plus a new image.** The new-image risk is a code-quality risk that rollback bounds, not an electrical one.
- **After a Nova → upstream switch, Nova has no say.** Upstream boots on an `nvs` it cannot read as its own config, so it runs on its defaults. It may wake a controller Nova had paused, set its own current (within the controller's maximum), and reconfigure the heartbeat (upstream defaults: 5 s interval, 6 A, `app_config.cpp` l.458–459, source read; behaviour at its first boot is L3, task 6.4).

| Option | Cost | Risk | Blocks later |
|---|---|---|---|
| **A. Nova image: allowed in any charging state. Foreign image: refused while the controller is charging (state 0x03 in a snapshot younger than the 1000 ms state bound) or its state is unknown (link down, stale snapshot), checked when the descriptor is parsed and again just before the `otadata` write (chosen)** | Two checks on the snapshot | A charge that starts in the window between the last check and the reset (≤ a few hundred ms) is handed to upstream; upstream starting a charge on a connected vehicle (not charging) is accepted with the confirmation dialog | Nothing |
| B. Refuse every update while charging, with no override | One check | Gives up nothing electrically, but blocks updates during long sessions; inconsistent with the installer restart, which is allowed | Nothing |
| C. Defer the restart until the session ends | A "switched, restart pending" state across hours | A power cut or crash boots the new image at an unplanned moment, and the restart lands at an unrelated time: rejected | — |

The foreign rule needs no new RAPI command: Nova sends nothing to "hand over" the controller. Flagged for `safety-reviewer`: A versus B, the window after the last check, and the claim that a Nova → Nova update equals the restart already accepted in m1-api-v1.

### D6. Flash-owner integration (D7 of m1-firmware-integration, reused unchanged)

- **Pipeline.**
  1. The HTTP task reads the body into the 4 KiB sector buffer and feeds the parser.
  2. When the buffer is full, or at the end of the body, it sends one `OtaSector { slot_offset, len }` request (a one-slot channel, holding a reference to the block) to the `config` task and awaits its completion before reading more. TCP backpressure holds the sender meanwhile.
  3. The `config` task runs the sector as:
     - one erase call (4 KiB);
     - one write call of up to 4 KiB, split by `ParkedFlash` into 1 KiB chunks, each its own hold, as garbage-collection migrations are today ("spacing applies per call");
     - a read-back of the sector in ≤ 1 KiB parked reads, compared with the buffer.

     A mismatch or flash error answers 503 `storage_error`. There is no retry loop, so a failing flash is not hammered.
  4. The parser's final verdict (checksum, SHA-256, length) comes when the last bytes arrive, before the switch. The per-sector read-back plus the hash of the received bytes vouch for the stored image, so there is no second full read.
- **Priority.** Before each OTA operation the `config` task first serves any `Op` that `poll_write` has due. An Off therefore waits for at most the one OTA operation in flight (an erase: 53.9 ms worst at L3 so far; datasheet class up to a few hundred ms, unverified for these chips), then the D7 spacing and turn wait, then its own store. This is the "operation in flight, at most one" clause of m1-config D6, so no new bound is needed. L1 checks it with a virtual clock (task 2.3), and L2/L3 measure an Off during an update (tasks 3.3 and 6.2, target ≤ 800 ms, bound 1000 ms). The degraded 5000 ms case of D6 (an uncached collecting store already in flight) is unchanged.
- **Invariant.** The op plan only ever touches `[target.offset, target.offset + round_up(image_len, 4096))` and the inactive `otadata` sector. The running slot, `nvs` (through `RecordMap::outside`), the table and the bootloader are never written. This is property-tested at L1 and asserted again in the glue before each call.
- **Timing (estimate).** Per sector: 2 calls × (20 ms spacing + one turn) + an erase (≈ 45–54 ms) + a 4 KiB program (≈ 3–12 ms), so ≈ 110 ms. That gives ≈ 26 s for a 935 KB Nova image and ≈ 50–55 s for an upstream image. Upstream's own `/update` takes 16.6 s; the pacing is the price of control turns, and L3 records the real figures. During an erase, core-0 interrupts are off, so Wi-Fi is deaf (existing D7 risk). The 20 ms spacing gives the radio time between erases; L3 records whether the upload stalls.
- **Wear.** Each sector the image covers is erased once (229 for the Nova image, 452 for upstream 4 MB), never the whole slot. The `otadata` switch costs one erase; the D9 mark of the new image costs one more. Skipping sectors whose contents already match was rejected: a Rust rebuild changes almost every sector, so it would cost a read per sector for little saving.

### D7. `otadata` switch, rollback and power cuts

- **The switch** (`nvs_map::otadata::switch_entry`, L1 property tests against the existing `active_entry` rule):
  - the new sequence is the smallest `s > max(valid sequences)` with `(s − 1) mod 2 = target index`, and the state is `New` (0), as ESP-IDF writes it with rollback enabled;
  - it is written into the sector that does **not** hold the active entry (sector 0 when neither is valid), so the active entry is never touched;
  - one erase, one 32 B write and a read-back, through the flash owner, with `OTADATA_REWRITE` held as for the D9 mark, so a restart cannot cut it;
  - then `restart::request()`.
- **Boot after the switch.**

  | Bootloader | New image boots | It reaches the D9 mark (30 s healthy) | It resets or hangs before the mark |
  |---|---|---|---|
  | Upstream IDF 4.4.7 (4 MB) and IDF 5.5.5 (16 MB), rollback enabled (spike rollback observed, L3) | `New` → the bootloader sets `PendingVerify` | `PendingVerify` → `Valid` (D9, one erase) | The next boot sets `Aborted` and boots the previous slot, whose entry is still valid |
  | Bundled espflash bootloader (USB installs, L2) | Rollback support unknown (task 3.6) | If rollback is off, `New` is read as valid and D9 marks it from `New` | If rollback is off: the image keeps booting and the watchdog keeps resetting it. Recovery is USB (residual) |

- **Nova → upstream.** Upstream (Arduino-ESP32 / IDF) confirms its own image. Bench (c) showed upstream booting after a spike OTA. If upstream fails to boot, the bootloader returns to Nova, which comes back unchanged: Nova's records are never touched by the switch.
- **Power cuts.**

  | Cut during | State on the next boot |
  |---|---|
  | The slot erase or write | `otadata` untouched → the running Nova boots; the partial slot is harmless |
  | The `otadata` erase or write | The active entry is in the other sector → the running Nova boots (the torn entry fails its CRC and is ignored, D9 (3)) |
  | After the `otadata` read-back, before or during the restart | The new image boots (validated) |
  | The new image's first 30 s | Rollback-capable bootloader: the next boot sees `PendingVerify` → previous slot. Otherwise the new image boots again |
  | The D9 mark of the new image | Existing D9 analysis (availability only) |

### D8. Size and slots

- The device checks the image against the **target slot size read from the partition table**: 1,966,080 B on the 4 MB layout and 6,553,600 B on the 16 MB layout. This is checked at admission from `Content-Length` (413) and again from the image end.
- The build gate of D14 (1,074,560 B without TLS) stays a build-time budget for Nova images. The device does not enforce it, so a later TLS image (≤ 1,474,560 B) installs without a firmware change.
- Measured: Nova 935,312 B and upstream 4 MB 1,848,192 B fit both layouts; upstream 16 MB 2,026,720 B fits only the 16 MB layout.

### D9. QB: importing upstream's Wi-Fi settings (recommendation: not in this change)

- Upstream keeps its configuration through the Arduino `EEPROM` emulation, a 4096 B area (`app_config.cpp` l.58, 618; source read). In Arduino-ESP32 that area is an NVS blob.
- An import needs an ESP-IDF NVS page and blob parser (multi-page blob index), then upstream's JSON config, run on the boot path before the first-boot format, on untrusted flash data that must be fuzzed. That is about a week of work.
- The owner accepted the AP-only path (QA, QB "if feasible, not required"), and task 9.6 shows it works on silicon.
- It is a separate follow-up change if the owner still wants it after the test EVSE runs. Nothing in this change blocks it: the first-boot classifier already tells upstream NVS from Nova's map.

### D10. Code placement

| Where | What |
|---|---|
| `crates/nvs-map` | `app_image` (parser and verdict, `sha2` added as a dependency, already in the lockfile), `otadata::switch_entry`, `ota_plan` (sector ops and the range invariant). Host-buildable, `no_std`, no alloc |
| `crates/api` | `firmware_update`: admission and precedence on typed inputs (latch, image state, reset latch, budget, the charging rule over a `Snapshot`), the refusal codes, the 202 and progress DTOs; `api/openapi.yaml` |
| `firmware/esp32` | The route (`http.rs`: streaming body reader, latch guard, heap block), the OTA branch of `config_task.rs`, the switch with `OTADATA_REWRITE`, the restart request, the progress atomics read by the state renderer. Kept as thin as possible |

Rejected: a new `ota` crate. `nvs-map` already owns the flash formats (`otadata`, partition table scan), and a crate boundary would add nothing.

## Failure modes

| Failure | Behaviour |
|---|---|
| Client disconnects or stalls mid-upload | Read timeout or EOF → aborted, latch released, `otadata` untouched, the running image keeps running |
| Hostile or corrupt body (wrong chip, bad segments, bad hash, lying length) | The total parser refuses with 422 before the switch; at most the inactive slot was written |
| `Content-Length` larger than the slot | 413 before any read |
| Foreign image without confirmation | 409 before any erase |
| Foreign image while charging, or the controller state unknown (link down, stale snapshot) | 409 `charging` / `controller_state_unknown`, at the descriptor and again before the switch |
| Flash write or read-back failure | 503 `storage_error`, no switch, no retry loop |
| User Off during an update | Served before the next OTA operation (D6); stored within the m1-config D6 bound |
| Factory reset or installer restart during an upload | Its restart cuts the upload; nothing switched |
| Restart requested during the `otadata` write | Held by `OTADATA_REWRITE` until the read-back (existing D9 hold) |
| Power cut at any step | D7 table: the old or the new validated image boots |
| New image crashes or hangs before its mark | Rollback-capable bootloader → previous image; otherwise a boot loop (bundled bootloader, residual); the heartbeat fallback bounds the current at 6 A ≤ 30 s after the last pulse |
| Comms loss with the controller during an update | The update goes on; a Nova image switches; a foreign image is refused (`controller_state_unknown`) |
| Stale snapshot (core 1 stalled) | Treated as unknown for the foreign rule; a stalled core 1 is the watchdog's job (D9) |
| Low heap | 503 `busy` at admission; nothing else is degraded |
| Update right after boot | 409 `image_not_confirmed` until the D9 mark |

## Risks / Trade-offs

- [Upstream on a Nova-formatted `nvs`: never observed. The spike runs left `nvs` untouched] → L3 task 6.4. Arduino-ESP32's start-up is expected to erase and re-initialise an NVS it cannot read (unverified). If upstream boot-loops instead, the fallback is that the foreign switch also erases `nvs`. That has a cost: a later rollback to Nova would come back unclaimed (claim reopened). It needs an owner decision and a safety review.
- [The bundled bootloader may lack rollback] → L2 task 3.6 answers it. If it does, USB-installed units have no automatic rollback; the D4 rule and the validation still prevent switching to a broken file, but not to a broken build.
- [Wi-Fi deaf during erases, upload slower than upstream (estimate ≈ 26–55 s)] → L3 figures. The spacing can be tuned without a spec change.
- [Core-0 stack margin (112 B, `test`)] → the work block is on the heap and the `config` task holds only a reference. The link is the check (task 4.1).
- [The foreign-image window (D5 A)] → bounded to the time from the last check to the reset; flagged for safety review.
- [Downgrades that cannot read newer records] → never marked → rollback (D9, accepted).
- [Wrong upstream build for the board] → the slot size refuses the 16 MB build on 4 MB layouts. A 4 MB build on a 16 MB layout fits and is the installer's choice (L3 uses the matching build).

## Migration Plan

1. Land groups 1–4. L2 scenario 13 passes on esp32s3 (group 3 for the flows, group 5 for the full scenario).
2. L3 on the 4 MB board: Nova → Nova, Off during an update, Nova → upstream → Nova, power cuts.
3. Test EVSE: upstream → Nova through upstream's `/update` (Nova's first run on the upstream 16 MB layout), then Nova → Nova, then Nova → upstream.

Rollback of this change: a unit that has it can install an image that does not; nothing on flash changes format.

## Open Questions

- **Q1 (owner). Updates during a charge.** Recommended: D5 option A. A Nova image installs in any state, like the installer restart. A foreign image is refused while charging or when the state is unknown. Alternative: B, refuse every update while charging.
- **Q2 (owner). QB, import of upstream's Wi-Fi settings.** Recommended: not in this change; a follow-up change if still wanted after the test EVSE runs (D9). Alternative: add it here (+≈ 1 week, a fuzzed NVS parser on the boot path).
- **Q3 (owner). Confirmation shape for foreign images.** Recommended: one request with `?confirm=foreign-image`, after a UI dialog that shows the file's descriptor. Alternative: a two-step upload then `POST …/activate {confirm}`; it costs a held "validated, not switched" state with a timeout.
- **Q4 (owner). Signatures.** Recommended: none in M1, Ed25519 in M5 as the plan says (D3 table). Confirm that an installer session alone authorises any image until then.
