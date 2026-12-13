# Tasks

Agent routing:
- `rust-dev`: groups 1 and 2, except 2.3 and 2.7;
- `senior-dev`: 2.3 (the scheduling stepper and the Off bound), 2.7 (the record-format rule) and 3.2 (the `config` task branch and the switch);
- `esp-firmware-dev`: 3.0, 3.1, 3.5 and the test images;
- `safety-reviewer`: 0.4, 2.8 and 4.6.

Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` (host). Firmware tasks also need `firmware/esp32/build.sh release esp32` and `test esp32` to link under the size gate and the 32 KB stack floor. Scenario tests are named after their spec scenario.

## 0. Gate before implementation

- [x] 0.1 Design review by a fresh `architect` (functional and technical: D1–D8 against m1-firmware-integration D7/D9/D12/D14, m1-api-v1 D4/D9/D11, m1-config D6; RAM, stack margin, latency); verify a recorded verdict, with FIX items folded back and `openspec validate m1-ota --strict` passing [review] **Done 2026-12-13:** verdict FIX before implementation, items 1–13 folded into design D2, D3, D4, D6, D10 and these tasks ("Review record" in `design.md`)
- [x] 0.2 `safety-reviewer` on design D5 (charging rule, the window after the last check, Nova → Nova = installer restart), D6 (Off priority, operation count per update), D7 (switch, rollback, power cuts) and the spec delta; verify a recorded verdict OK, or FIX items resolved [review] **Done 2026-12-13:** verdict PASS WITH FIXES, items 3–8 and 10 plus the overflow proptest folded in (design D2, D4, D5, D6, D7; tasks 2.1, 2.3, 2.7, 3.3, 3.4, 3.6)
- [x] 0.3 Record the owner answers to Open Questions Q1–Q4 in `design.md` and in the plan (M1 decisions); verify specs and tasks match every answer that differs from the recommendation [review]
- [x] 0.4 Re-pass by the same `safety-reviewer` and `architect` on the folded revision: the step-up PIN (answer A), the no-vehicle rule (answer B, D5), the residuals under Q4 (answer C), and the D2/D4/D6/D7 fixes; verify both verdicts OK, or FIX items resolved [review] **Done 2026-12-13:** safety PASS WITH FIXES (S1–S5 plus the 6.6 EV-flag check) and architecture OK with small fixes (A1–A6). All were folded into design D2, D4, D5, D6, D7, D10, the spec and tasks 2.3, 2.4, 2.5, 2.7, 3.1, 3.2, 4.1, 3.3, 3.4, 3.5 and 6.6 ("Review record", re-pass part). The variant of A1 that reads past the buffer was rejected (D2)

## 1. Image parser (`crates/nvs-map`, design D3)

- [x] 1.1 Confirm the following in the ESP-IDF docs and source (bootloader_support), and record the references in D3:
  - the header offsets;
  - the `max_chip_rev_full` "unset" values (0 and 0xFFFF, `IS_MAX_REV_SET`);
  - the segment-length multiple of 4;
  - the checksum and hash coverage.

  Verify that the three images of the Context table parse to the recorded fields, with a test that skips when `.local/upstream/v6.0.0/` is absent. Upstream binaries are never committed [L1] **Done 2026-12-13:** references in design D3; the real-image test passed on all three images (offsets, 0/0xFFFF rule, mod-4, coverage match)
- [x] 1.2 Implement `app_image::Parser`, a total sans-IO feed of arbitrary slices:
  - header, segments (each length a multiple of 4), checksum;
  - SHA-256 through `sha2`. One-line justification: already in the lockfile through `api`, `no_std`;
  - exact end, app descriptor (`project`, `version`, `is_nova`).

  Verify the scenarios "Image for another chip", "Chip revision too low", "Trailing data after the image" and "One corrupted byte" on a committed Nova test image fixture and on synthetic images [L1] **Done 2026-12-13:** `nvs_map::ImageParser`; synthetic generated fixture in `tests/app_image.rs` instead of a committed binary (no credentials risk, ~1 KB), 14 scenario/unit tests
- [x] 1.3 Proptests on the parser, ≥ 10,000 cases each:
  - arbitrary bytes never panic;
  - any split of a valid image gives the same verdict as one feed;
  - every single-byte flip of a valid image is refused;
  - every truncation is refused;
  - the reason for an early refusal (`magic`, `chip`, `chip_revision`, `no_app_descriptor`) is known before byte 4096 [L1] **Done 2026-12-13:** six proptests at 10,000 cases, plus exhaustive flip and truncation of the fixture

## 2. Switch, plan, admission and records (`crates/nvs-map`, `crates/api`, `crates/evse-core`, `crates/config`; design D2, D4, D5, D6, D7)

- [x] 2.1 `otadata::switch_entry(sectors, target)`: the next sequence, state New, the CRC, written to the sector not holding the active entry (sector 0 when none is valid). Proptests: **Amended 2026-12-13 (self-mark, D7):** the switch writes state `Undefined`, not `New`.
  - after the write, `active_entry` selects the target;
  - a torn write of the new sector (any prefix, random bits) leaves the previous selection;
  - the active sector's bytes are never in the write set;
  - sequences near `u32::MAX`: refused with no write when no valid `s < 0xFFFF_FFFF` exists, never wrapping.

  Verify the scenarios "Power cut during the otadata write" and "Power cut during the slot write" at L1 [L1] **Done 2026-12-13:** `switch_entry` (`tests/ota_switch.rs`: 10,000-case proptests for selection, active sector untouched, torn write and erase, overflow near `u32::MAX`; exhaustive cut test) and the slot-write cut in `tests/ota_plan.rs`
- [x] 2.2 `OtaLayout` keeps slot sizes and tells blank `otadata` from "not an OTA unit". `ota_plan` lists the sector ops (erase, 1 KiB writes, 1 KiB read-backs) for an image of length n into a target slot. Proptest: every op lies in `[target, target + round_up(n, 4096))` or the inactive `otadata` sector, with one erase per covered sector, and never touches the running slot, `nvs`, the table or the bootloader. Verify scenario "Flash outside the image range" at L1 (229 sectors for 935,312 B) [L1] **Done 2026-12-13:** `OtaLayout::slot`/`slot_count`, `boot_state` (Blank/Active/Unusable), `OtaPlan` op list (erase, 4 writes, 4 read-backs per sector; `switch_ops` separate), `tests/ota_plan.rs` with a flash simulation and a 2,000-case range proptest
- [x] 2.3 `ota_plan::Stepper` (sans-IO, virtual clock): a due config `Op` always runs before the next OTA call. Simulate whole sectors (erase 54 ms and a 400 ms worst-case variant, 4 writes, 4 read-backs) with an Off staged at every call boundary and in mid-call. Verify:
  - the Off's store starts after at most one OTA call plus spacing and turn wait;
  - scenario "Off during an update" holds under the measured D7 costs;
  - scenario "Off just before the switch": the Off's store precedes the switch and the restart's wait sees no user write due;
  - after the switch, the stepper keeps serving config `Op`s and emits `RequestRestart` at switch + 3000 ms unconditionally, even when the token already requested it. Scenario "Off in the restart window": an Off staged at switch + 1000 ms and at + 2900 ms is stored before the restart [L1] **Done 2026-12-13:** `OtaStepper` (`feed`, `begin_switch`, `next(now, config_due)` → `Config` / `Slot` / `Switch` / `RequestRestart` / `Idle`, `done` → `Continue` / `SectorDone` / `Switched` / `Failed`; `RequestRestart` before a due store at the deadline, once), `tests/ota_stepper.rs`: the real `ConfigManager` on a virtual clock, spacing 20 ms and the 100 ms turn wait on every write or erase, 3 whole sectors, an Off staged at 88 points (each call's start, +1 ms, middle, last ms, end, and the gaps). Off staged → its store's first program: worst 273 ms with 54 ms erases (bound 294 = one call + spacing + turn wait), 619 ms with 400 ms erases (bound 640). Off stored: 522 ms (plain store) and 931 ms (the L2 collecting Off store, 658 ms, added after its own waits) with 54 ms erases; 868 ms (plain) with 400 ms erases; a collecting Off store behind a 400 ms erase reaches 1,277 ms, the m1-config D6 "operation in flight" clause. Restart: at switch + 3000 ms, or at the end of the one store in flight then (the loop is sequential; the restart waits for that store anyway); Off at +1000 and +2900 stored before the reset, no user write due at the reset. 1,000-case proptest: config first, flash calls = plan then switch, one request
- [x] 2.4 `api::firmware_update` and the route plumbing:
  - body-less `admit` with the full D2 precedence, including 409 `ota_unavailable`, the hub `Upload` slot (in `api::ws`, under `MAX_CLIENTS` and `MAX_AP_CLIENTS`), and the heap rule as a pure check on given figures;
  - `route::Request::query` (only `confirm=foreign-image` here);
  - the `Nova-Installer-Pin` decode (base64, ≤ 44 B);
  - the 202 and `firmware_update` DTOs;
  - `limits.controller_max_ma` (with `ChargerState::controller_max_ma` in `evse-core`);
  - `api/openapi.yaml`, all additive;
  - the `Switched` latch state;
  - the only constructor of `api::reset::Restart` for a switch, in `api::firmware_update` (architecture re-pass A5).

  Verify, by name:
  - the admission and refusal scenarios of the spec, including "Upload before the OTA layout is known" (no published state → 409 `ota_unavailable` at the 413 step), "Read-only storage" at admission and at the switch, and "Factory reset after the switch" (503 `busy` while `Switched`; the switch refused while a reset holds its latch);
  - "Second client watches an update" and "No update" on the rendered state;
  - "Controller maximum read";
  - the worst-case state document still fits `STATE_BUF` (1600 B, design "Progress");
  - the OpenAPI contract test passes [L1] **Done 2026-12-13:** `crates/api/src/firmware_update.rs` (`admit`, `UpdateLatch`, `Upload::switch`, `decode_pin`, `render_accepted`) with its tests in `firmware_update/tests.rs`, one per scenario named above (plus the precedence table and a hub-totals test); `Hub::admit_upload` (the `Upload` occupant), `Slots::enter_switched` (the `Switched` state lives in the `Slots` critical section, so `ResetFlow::begin` and `submit_exclusive` see it and the switch sees the reset latch in one step); `Restart::for_switch` is `pub(crate)` and called only from `Upload::switch`; `route::Request::query`; `ChargerState::controller_max_ma`; `StateContext::firmware_update`. `api/openapi.yaml` additive; `api/check.sh --require-samples` passes (lint, 219 examples, 191 samples); the worst-case state document (with `firmware_update` and `controller_max_ma` at their widest) still fits `STATE_BUF`. **Open for 3.1/3.2:** `reset_path::Held::restart(Restart)` is in `firmware/esp32` (not host-built here): it must be `Held(Some(Token::Restart(restart)))`; `Request::query` is `&[]` in `http.rs` until 3.1 passes the real query
- [x] 2.5 The foreign-image rule over a `Snapshot`, as a pure function. Verify, by name:
  - allowed: state 0x01 and 0xFE, each with `ECVF_EV_CONNECTED` clear;
  - `vehicle_connected`: 0x02 and 0x03, the flag set in 0x01 or 0xFE;
  - `controller_state_unknown`: 0x00, 0xFF, faults, link down, a reading past the staleness bound;
  - final check: a reading received before the request is refused; a reading received after it within 1000 ms is used; no reading within 1000 ms gives `controller_state_unknown` (scenarios "Final check with only an old reading" and "Final check with a fresh reading").

  Cover the spec scenarios "Foreign image during a charge", "Vehicle connected but not charging", "Sleeping controller with a vehicle", "Disabled controller" and "Link down during a foreign upload". Also add `link::request_status_now(now)` in `crates/rapi`, with an L1 test: the next frame sent is `$GS`, after a command already in flight, and the reading carries its receive time [L1] **Done 2026-12-13:** `firmware_update::{vehicle_check, final_vehicle_check}` over a `rapi::link::Snapshot` and `Health` (the Snapshot with the raw `$GS` state, vflags and receive times; `ChargerState` has neither), tests named after each scenario plus two proptests (allowed only with no vehicle on a fresh reading; the final check never uses a reading received before the request); `Link::request_status_now(now)` with `request_status_now_sends_gs_after_the_command_in_flight` in `crates/rapi/tests/link.rs`
- [x] 2.6 Step-up PIN scenarios against `InstallerAuth` with a virtual clock. Verify "Valid session without the PIN", "Wrong PIN" (one counted failure) and "Lockout shared with login" [L1] **Done 2026-12-13:** `InstallerAuth::begin_firmware_update` (409/401/429, then the admission closure, then `pin_required`, then the hash) and `installer_auth/tests.rs` (`scenario_valid_session_without_the_pin`, `scenario_wrong_pin`, `scenario_lockout_shared_with_login` on the virtual clock, plus malformed headers, shared lockout and an admission refusal that counts nothing)
- [x] 2.7 Record-format rule in `config` (`ConfigManager` takes "image confirmed" and the `ROLLBACK_SAFE` set of kinds and versions, today every kind at version 1). Until confirmed: an existing record is written in the version it was read in, an absent record only if its kind and version are in the set, other writes wait for the mark, and no migration runs. Verify:
  - scenario "Change during the first 30 s";
  - scenario "Absent record of a new kind before the mark", with a fake new kind and a fake version 2 outside the set: deferred, then written after confirmation;
  - a fake older-version record is not converted before confirmation [L1] **Done 2026-12-13:** `config::formats` (`FormatGate`, `ROLLBACK_SAFE` with a compile-time check that the user record's version is listed) and `ConfigManager::{image_confirmed, writes_wait_for_mark, with_rollback_safe}`; the user record (Off) is never deferred. `crates/config/tests/record_formats.rs`: both scenarios, the older-version case, an unreadable record counted as absent, the Off written first under every subset of the set (and the reset's Off), a commissioning that waits whole, a deferred job refused by a factory reset; mutation-checked. The firmware call to `image_confirmed` is task 3.2
- [x] 2.9 Self-mark decision functions (`nvs_map::otadata`: `OtaLayout::standing`, `Standing::{invalidate, invalidate_by_rewrite, validate, needs_rewrite, confirmed, last_update_failed}`, `StateWrite`, `EntryRewrite`, `OtaLayout::boot_slot`, `OtaScan` sees a `factory` partition). Verify at L1 (`tests/ota_selfmark.rs`, 19 tests): the scenarios "Crash during the first 30 s", "Power cut during the first 30 s", "Healthy image", "Old image reports the failed update", "Entry left new by a bootloader without rollback", "Nothing to fall back to", "Normal boot writes nothing to otadata" and "Blank otadata: nothing written"; properties: every write only clears bits, every cut of a word write or of the rewrite boots the new image or the previous one and never nothing, a normal state never writes, the whole switch, invalidate, validate cycle for any previous entry, the functions are total on arbitrary bytes [L1] **Done 2026-12-13.**
- [x] 2.8 Send groups 1–2 to `safety-reviewer`: the foreign rule, the plan invariant, the switch entry, the stepper bound, the record-format rule. Verify the verdict OK, or FIX items resolved [review] **Done 2026-12-13:** safety PASS WITH FIXES, findings 1–5 fixed in 40355d3 (4: a torn invalidation is handled as `Undefined`; 5: the switch sequence goes above every CRC-good entry), db2c91b (1: a failed switch call restores `otadata` or counts as switched with an immediate restart, `Switching` on the latch; 3: the 400 ms erase row is a would-breach that L3 6.2 must exclude, D6 residual) and be109ad (2: the final check counts only the reply to a `$GS` sent after its request). L1; the glue is task 3.2

## 3. Firmware glue, L2 first (`firmware/esp32`, design D2, D4, D6, D7)

- [x] 3.0 Bootloader probe before any glue. Write a Nova `test` image into `ota_1` with a `New` entry in `otadata`, using the `nova-nvs`-style host tooling and the saved-state image, and boot it in esp-emu (esp32s3). Record:
  - whether the bundled bootloader boots it;
  - whether it moves the entry to `PendingVerify`;
  - after a panic before the mark, whether it rolls back.

  Also add to `build.sh` a version suffix and a `fail-boot` cargo feature for `test` images only (panic at a set number of seconds, refused in release by `check-guard.sh`), giving two differing Nova images. Verify the answers are recorded in design D7 [L2]
  - Done (L2, esp-emu esp32s3, bundled espflash bootloader): boots `New` yes; moves it to `PendingVerify` no; rollback after a pre-mark panic no (boot loop on `ota_1`). Recorded in design D7; `tests/l2/ota_probe.py`, `build.sh --version-suffix/--fail-boot` (ec21cc3). 3.6 takes its "otherwise record the residual" branch at L2. The upstream bootloaders' rollback is open for L3 (6.2, 6.4, 6.5).
- [x] 3.1 Route in `http.rs`:
  - the pre-`read_body` branch;
  - the boxed upload future (`try_box_with`);
  - `reader().with_different_timeout(300 s)` plus a 10 s `with_timeout` per read;
  - `close_after_response` on every refusal;
  - the update latch and the hub `Upload` slot, both dropped on every exit path;
  - the PIN step through `InstallerAuth`;
  - the 5.5 KB work block under the heap rule;
  - the progress atomics read by the state renderer.

  Verify at L2 (esp32s3 `test`):
  - the scenarios "Upload without a session", "Multipart upload", "Chunked upload", "Valid session without the PIN", "Refusal of a large body" (answer written about 5 s after the start), "Refusal during the body" (answer at once), "Stalled client", "Slow but steady client" (a 2 MB-class body sent with `curl --limit-rate` over about 120 s, not cut) and "Second upload during an update";
  - for each refusal of a large upload, record what `curl` actually reports: the status, or a reset (architecture re-pass A6) [L2]
  - Done (L2, esp-emu esp32s3 `test`, `tests/l2/test_ota.py`, 10/10 passed): no session 401, multipart 415, chunked 400, no PIN 401 `pin_required` ×5 then a login still 200 (not counted); each closed after its answer (raw socket: FIN or RST), no erase, `otadata` unchanged. curl (8.x) reported the status every time, never a reset: 401 for 1 MB without a session at 1.1 s (esp-emu takes the whole body, the drain ends with it); 401 for 1,848,192 B at 200 KiB/s at 5.12 s (request deadline); 422 `length` for an image cut at 300,000 B at 32 KiB/s at 10.0 s (at once; 73 sectors written, none after). Stalled client: 400 `invalid_body` 12.9 s after the last send (10 s idle bound), then a new upload admitted. 1,900,000 B at 16 KiB/s: not cut, 422 `sha256` at 116 s; during it 409 `update_in_progress` and a growing `firmware_update` in the state. Glue: `http/upload.rs` (boxed future), `ota::Mailbox` (block moved by value, tagged by upload number). Sizes and margins: task 4.1.
- [x] 3.2 OTA branch of the `config` task:
  - the `Marker` publishes the OTA state at its first sample (layout with sizes, running slot, target, blank or not, confirmed, capacity check), and calls `ConfigManager::image_confirmed` (then a config turn) as soon as the image is confirmed (`Standing::confirmed`, D7 "Gates": `Valid`, `Undefined` with no previous image, no live entry) or after the D9 mark (task 2.7 left this wiring here; until it lands the manager stays unconfirmed, which defers nothing while every kind is v1). `Undefined` with a previous image, `New`, `PendingVerify` and this image's own `Invalid` are unconfirmed (they were "confirmed or cannot roll back" before the self-mark); publishes the warning `last_update_failed` from `Standing::last_update_failed` (new code in `warnings`, API contract and UI string included);
  - the self-mark glue **is in place** since this amendment: `validity::self_mark_at_boot` (early in `storage::boot`, before core 1 and the radio: word write `3`, or the erase and rewrite of a `New` entry, after checking the previous slot's header magic) and the in-place mark in `validity.rs` (`Invalid` or `Undefined` with a fallback → `Valid`, no erase; `New` and `PendingVerify` keep the D9 sector rewrite);
  - `OtaSector` requests carry the block and return it tagged with the upload number;
  - the `Stepper` runs separate calls through `ParkedFlash`/`RecordMap::outside`, with a range assertion before each;
  - the switch: `STATUS_REQ` and `CORE1_WAKE` (core 1 calls `request_status_now`), the D7 spacing and turn, the foreign rule on the reply to a `$GS` sent at or after the request (`final_vehicle_check` with the snapshot's `status_sent_at_ms`, ≤ 1000 ms; the request time and the link share one monotonic clock), the live `storage::read_only()` and reset-latch checks, the move to `Switched` (`Upload::switch` → `Switching`), then the `otadata` erase, write and read-back under `OTADATA_REWRITE`; on a failed call the restore (`Action::Restore`: the erase again, then the entry read back and compared with all 0xFF) under the same hold, and the outcome on `Switching` (`Restored` → `restored()`, 503 `storage_error`; `Switched` or `Unrestored` → `switched()`, the latter with 503 `storage_error` and the stepper's immediate `RequestRestart`). Once the switch has begun the `config` task runs the stepper to one of those outcomes whatever the HTTP side does (safety review 2.8, item 1);
  - the restart token in the result (`reset_path::Held::restart`), and the unconditional 3000 ms restart deadline inside the `config` task's select loop.

  Safety re-pass of 2.8 (2026-12-13), binding on this glue:
  - `OTADATA_REWRITE` is held **continuously** from the switch's first `otadata` erase through the end of the restore, when there is one; never released between a failed call and the restore;
  - if any config `Op` ran after the final reading and before the first `otadata` erase, run `final_vehicle_check` again with a new `request_status_now` (foreign images), so the D5 window never includes interleaved stores;
  - the switch outcome (`Switched`, `Restored`, `Unrestored`) reaches `Switching` from the `config` side even when the HTTP future is gone, so `restored()` always releases the latch.
  Verify at L2 a Nova → Nova update between the two differing test images (3.0): the 202, the restart, the new version in `/api/v1/info`, the mark line at about 31 s, records unchanged, and the flash outside the image range and the `otadata` sector byte-identical (saved-state compare). Also verify scenario "Client gone after the last byte" [L2]
  - Done (L2, esp-emu esp32s3 `test`, `test_ota.py`): B over A: 202 `{nova-esp32, …b, foreign: false}` at 26 s, restart, `build` `….b` in `/api/v1/info`, B's mark at 31,086 ms; flash read back through esp-emu `read-region` before the upload and after the mark: the image range holds B, one `otadata` sector holds sequence 2 (`ota_1`, `Valid`), no other byte changed (running slot, rest of the target slot, other `otadata` sector, `nvs`: records unchanged). Client gone after the last byte (A over B): switch, restart requested 44 ms after it (the 202 write failed, `Held` dropped), A boots. The 3000 ms `config`-side deadline (`RequestRestart`) is L1 (task 2.3); not observed alone at L2 here. Glue: `ota.rs` (`Updater`), `config_task.rs` (one flash call per pass, every due `Op` first), `validity.rs` (published OTA state, `image_confirmed`), `control.rs`/`shared.rs` (`STATUS_REQ`, `STATUS_READING`).
- [ ] 3.3 L2 timing under a polling link and client commands (esp32s3, the 7.2 harness). Verify the scenario "WebSocket client during an update" (state messages with a growing `received_bytes`, at most one per 1000 ms), and the scenarios "Upload with a polling link", "Off during an update" (an Off at random moments, ≥ 20 runs), "Off just before the switch" (the Off timed into the last sector; the new image boots with mode Off) and "Nova update during a charge" (simulator charging: frame period kept, current never above the last one after the restart). Record the upload time and RAPI gaps (L2 indicative) [L2]
- [ ] 3.4 L2 refusals and foreign switches. Verify `otadata` is byte-identical after each refusal:
  - a corrupted image, a truncated upload, an image for another chip, an upload within 30 s of an OTA boot (409 `image_not_confirmed`);
  - a foreign image (the `spikes/fw-nostd` esp32s3 build, whose `project_name` differs) without confirmation;
  - with confirmation while the simulator is in state B or C (409 `vehicle_connected`), with a vehicle plugged in mid-upload (scenario "Vehicle plugged in during a foreign upload"), and with the relay cut (409 `controller_state_unknown`);
  - with confirmation and no vehicle (state A): a successful switch, and `fw-nostd` boots;
  - for each refusal during the body, record what `curl` reports (architecture re-pass A6) [L2]
- [ ] 3.5 `test-hooks` hooks: one resets the chip after N OTA calls, one sits between the `otadata` erase and write (reusing the `config-delay` hold), and one flips a byte of the sector buffer after its write and before its read-back. Verify at L2:
  - a reset at every call class boots the previous image;
  - a restart request during the switch waits for the read-back (scenario "Restart request during the switch");
  - scenario "Read-back mismatch": 503 `storage_error`, `otadata` byte-identical [L2]
- [ ] 3.6 L2 scenario 13, "OTA plus rollback":
  - install a `fail-boot` image (panic at 10 s) over a Nova image through the real route, and verify scenarios "Crash during the first 30 s" and "Old image reports the failed update" end to end (the bundled bootloader has no rollback, task 3.0; the self-mark gives it; `test_image_validity.py` already runs the same `otadata` states from seeded flash, L2, task 3.0 amendment). Also scenario "Power cut during the first 30 s" (a `--save-state` copy taken at 15 s, booted again);
  - install a `fail-boot` image that panics before its first target (at 0.5 s) with the simulator charging, and verify scenario "New image that resets before its first target during a charge": no `$SY` pulse frame from any of its boots, and the simulator reaches its fallback current;
  - either way, verify config is preserved and a new upload is accepted after the confirmation [L2]

## 4. Firmware hardening and docs

- [ ] 4.1 Record the size and RAM impact: the image delta for `release` and `test` esp32; the core-0 stack link margin against the D14 row (1,888 B `test` and 2,208 B `release` before this change); the HTTP connection task future size (3,960 B before); the heap cost of an update (the work block plus the boxed upload future), which becomes the figure the D4 heap rule uses; and the free heap and the heap-rule slack during an update on the esp32 `test` image at L2. Verify both images link with the 32 KB stack floor and stay under 1,074,560 B [L2]
- [ ] 4.2 Run `/simplify` on the diff of groups 1–4 and a code review by a read-only `senior-dev`; verify findings resolved [review]
- [ ] 4.3 Documentation: update `AGENTS.md` (an "Update a unit by OTA" command row: the `curl` of design D2, with the token from `/api/v1/auth/login` and the base64 PIN header), `firmware/esp32/README.md` and `tests/l2/README.md` (scenario 13); verify each documented command runs as written against an L2 unit [L1]
- [ ] 4.4 Plan and addendum: in `plans/2026-12-08-plan-openevse-nova.md` (local, French) mark M1 "Nova OTA" done, and map addendum §4 scenario 13 to `tests/l2`; verify `openspec validate m1-ota --strict` passes [L1]
- [ ] 4.5 Tick in `m1-firmware-integration` the follow-up line "OTA change (owner Q2)" as covered (QB not in this change, owner Q2 here); verify `openspec validate m1-firmware-integration --strict` passes [L1]
- [ ] 4.6 Send the firmware diff (route, `config` task branch, switch, restart fallback, record-format gate) to `safety-reviewer`; verify the verdict OK, or FIX items resolved [review]

## 5. Integration

- [ ] 5.1 L2 suite end to end on esp32s3: run `ci-run.sh nova all` with scenario 13 enabled, twice in a row on a clean tree; verify all pass and the flash dumps after each refusal match [L2]

## 6. Hardware (L3, owner at the bench; agents prepare images and checklists, never tick)

- [ ] 6.1 4 MB board (ESP32 v1.0, single layout): Nova → Nova between the two test images. Verify:
  - the 202, one reset, the new version;
  - the image mark: read `otadata` at 0xe000 back with `espflash read-flash` at the next bootloader entry; the running slot's entry is `Valid`;
  - the upload time, and Wi-Fi staying up [L3]
- [ ] 6.2 4 MB board, simulated controller over the real UART: an Off sent at 10 moments of an update, timed by the `test` image's store log line or `/debug/stats`; the RAPI worst gap and round trip during the update; the worst sector erase time observed during the update (slot and `otadata` erases, from the flash owner's timing). Verify the Off is stored within 1000 ms (target ≤ 800 ms) and no gap reaches 2000 ms, and that the worst erase observed keeps the D6 model (erase + spacing and turn waits + the collecting store) within 1000 ms: this excludes the 400 ms would-breach row of task 2.3 (design D6 "Residual"); if it does not, stop and record it [L3]
- [ ] 6.3 4 MB board: a power cut during the slot write (at about 50 %), and a power cut within 30 s of the new image's first boot (after the early invalidating write, about 1 s). Verify the previous image boots in both cases, under the unit's own bootloader (upstream IDF 4.4.7 or the bundled one), and in the second case that it reports the warning `last_update_failed`. Read `otadata` back each time: the new entry reads `Invalid` (word `03000000`) after the cut, `Valid` after a healthy run, and no erase happened (the other sector and the rest of the sector are untouched). Also a normal reboot of a confirmed image: `otadata` byte-identical [L3]
- [ ] 6.4 **Gate for 6.6.** 4 MB board (USB at hand): Nova → upstream (`openevse_wifi_v1.bin`, `?confirm=foreign-image`, no vehicle), then upstream → Nova through upstream's `/update`. Verify:
  - upstream boots on the Nova-formatted `nvs` and comes up on its own AP; if it boot-loops instead, record it and stop: D7 risk, owner decision, 6.6 blocked;
  - `otadata` read after upstream's first boot shows when upstream marks itself;
  - upstream sets its own heartbeat (`$GY`);
  - Nova formats upstream's `nvs` again and marks its image (re-runs m1-firmware-integration 9.6) [L3]
  - the entry upstream's `/update` wrote (`New` or `Undefined`, read back from `otadata`), Nova's early invalidation (the entry `Invalid`, `03000000`, within about 1 s of boot), the in-place mark at 30 s, and, with a `fail-boot` Nova image installed through upstream's `/update`, the fallback to upstream on the Nova-formatted `nvs` (D7 residual 3: upstream's settings are lost; whether it boots cleanly is the gate) [L3]
- [ ] 6.5 Test EVSE (16 MB layout, ESP32 v3.0, controller 8.2.3.EU): upstream v6.0.0 → Nova through upstream's `/update`. This is Nova's first run on the upstream 16 MB layout: check the slot at 0x650000, booted-slot detection, the self-mark (`Invalid` then `Valid`, word writes), and record the flash capacity Nova reads. Then a Nova → Nova update with no vehicle. Verify both boots, the marks and the controller resync, and record the RAPI worst gap during the update [L3]
- [ ] 6.6 Test EVSE, only after 6.4 passed: Nova → upstream with `openevse_wifi_v1_16mb.bin`, confirmation and no vehicle. Before the switch, if a vehicle (or a J1772 vehicle simulator) can be connected: put the controller to sleep with it connected, and read `$GS` vflags to confirm that `ECVF_EV_CONNECTED` (0x0100) is set while sleeping on controller 8.2.3.EU. Record the result in design D5; if the bit is not set, 0xFE must be refused as unknown before the switch is used. Then verify upstream boots, its AP or its old network comes up, and the controller runs under upstream (`$GS`, heartbeat reconfigured). This is the owner's way back [L3]
- [ ] 6.7 4 MB board: post the upstream 16 MB image to Nova (with the PIN and confirmation); verify 413 `image_too_large` with `max_bytes` 1966080 and no flash write [L3]

## Workflow follow-up

- Archive after 0.4, 2.8, 4.6 and the L3 reports of group 6. 6.4 is a hard gate before 6.6, and both are the owner's prerequisites for Nova on the test EVSE beyond the bench.
- QB (upstream Wi-Fi import): not in this change (owner Q2); a separate change if still wanted.
- Image signatures: not planned (owner Q4; residuals accepted, design Q4). M3: HA shows `firmware_update`.
- If 6.4 shows upstream boot-looping on a Nova-formatted `nvs`: a design amendment (erase `nvs` on the foreign switch, with its claim implications) and a safety review, before the way back is used on the test EVSE.
