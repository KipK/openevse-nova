# Tasks

Agent routing:
- `rust-dev`: groups 1 and 2, except 2.3;
- `senior-dev`: 2.3 (owner scheduling and the Off bound) and 4.1 (the `config` task branch and the switch);
- `esp-firmware-dev`: the rest of group 4 and group 3's harness;
- `safety-reviewer`: 0.2, 2.5 and 4.6.

Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` (host). Firmware tasks also need `firmware/esp32/build.sh release esp32` and `test esp32` to link under the size gate. Scenario tests are named after their spec scenario.

## 0. Gate before implementation

- [ ] 0.1 Design review by a fresh `architect` (functional and technical: D1–D8 against m1-firmware-integration D7/D9/D12/D14, m1-api-v1 D4/D9/D11, m1-config D6; RAM, stack margin, latency); verify a recorded verdict, with FIX items folded back and `openspec validate m1-ota --strict` passing [review]
- [ ] 0.2 `safety-reviewer` on design D5 (charging rule, the window after the last check, Nova → Nova = installer restart), D6 (Off priority, operation count per update), D7 (switch, rollback, power cuts) and the spec delta; verify a recorded verdict OK, or FIX items resolved [review]
- [x] 0.3 Record the owner answers to Open Questions Q1–Q4 in `design.md` and in the plan (M1 decisions); verify specs and tasks match every answer that differs from the recommendation [review]

## 1. Image parser (`crates/nvs-map`, design D3)

- [ ] 1.1 Confirm the header offsets, the `max_chip_rev_full` "unset" values (0 and 0xFFFF, `IS_MAX_REV_SET`) and the checksum and hash coverage in the ESP-IDF docs and source (bootloader_support), and record the references in D3; verify the three images of the Context table parse to the recorded fields with a test that skips when `.local/upstream/v6.0.0/` is absent. Upstream binaries are never committed [L1]
- [ ] 1.2 Implement `app_image::Parser`, a total sans-IO feed of arbitrary slices: header, segments, checksum, SHA-256 (`sha2`, one-line justification: already in the lockfile through `api`, no_std), exact end, app descriptor (`project`, `version`, `is_nova`). Verify the scenarios "Image for another chip", "Chip revision too low", "Trailing data after the image" and "One corrupted byte" on a committed Nova test image fixture and on synthetic images [L1]
- [ ] 1.3 Proptests on the parser: arbitrary bytes never panic; any split of a valid image gives the same verdict as one feed; every single-byte flip of a valid image is refused; every truncation is refused; the reason for an early refusal (`magic`, `chip`, `chip_revision`, `no_app_descriptor`) is known before byte 4096. Verify ≥ 10,000 cases each [L1]

## 2. Switch, plan and admission (`crates/nvs-map`, `crates/api`, design D2, D4, D6, D7)

- [ ] 2.1 `otadata::switch_entry(sectors, target)`: next sequence, state New, CRC, the sector not holding the active entry (sector 0 when none is valid). Proptest: after the write, `active_entry` selects the target; a torn write of the new sector (any prefix, random bits) leaves the previous selection; the active sector's bytes are never in the write set. Verify scenarios "Power cut during the otadata write" and "Power cut during the slot write" at L1 [L1]
- [ ] 2.2 `ota_plan`: sector ops for an image of length n into a target slot. Proptest: every op lies in `[target, target + round_up(n, 4096))` or the inactive `otadata` sector, one erase per covered sector, never the running slot, `nvs`, the table or the bootloader. Verify scenario "Flash outside the image range" at L1 (229 sectors for 935,312 B) [L1]
- [ ] 2.3 Owner scheduling rule (sans-IO, virtual clock): a due config `Op` always runs before the next OTA op. Simulate an update (erase 54 ms, 400 ms worst-case variant) with an Off staged at every op boundary and in mid-op; verify the Off store starts after at most one OTA op plus spacing and turn wait, and that scenario "Off during an update" holds under the measured D7 costs [L1]
- [ ] 2.4 `api::firmware_update`: precedence and admission (403, 404/405, 400/411, 413 against the slot size, 415, PIN 409/401/429, 503 reset latch, 409 `update_in_progress`, 409 `image_not_confirmed`, 503 `too_many_clients`, 503 heap), the query rule (`confirm=foreign-image` only), the foreign charging rule over a `Snapshot` (charging, link down, stale), the 202 and `firmware_update` DTOs, and `api/openapi.yaml` (additive: route, codes, state field). Verify the admission and refusal scenarios of the spec by name, and that the OpenAPI contract test passes [L1]
- [ ] 2.5 Send groups 1–2 to `safety-reviewer` (charging rule, plan invariant, switch entry, scheduling bound); verify the verdict OK, or FIX items resolved [review]

## 3. Firmware glue, L2 first (`firmware/esp32`, design D2, D6, D7)

- [ ] 3.1 Route in `http.rs`: picoserve streaming body reader (confirm `RequestBody::reader()` in 0.21.0 against a 1 MB body), the admission from 2.4, the update latch and long-lived budget guard (dropped on every exit path), the 4.5 KB heap block via `try_box`, the progress atomics read by the state renderer. Verify at L2 (esp32s3 `test`) the scenarios "Upload without a session", "Multipart upload", "Chunked upload" and "Second upload during an update" [L2]
- [ ] 3.2 OTA branch of the `config` task: `OtaSector` requests through a one-slot channel, erase, write (1 KiB chunks per D7) and read-back through `ParkedFlash`/`RecordMap::outside`, the range assertion before each call, config `Op`s first (2.3), then the switch with `OTADATA_REWRITE` and `restart::request()`. Verify at L2 a Nova → Nova update: 202, restart, the new version in `/api/v1/info`, the mark line at about 31 s, records unchanged, and the flash outside the image range and the `otadata` sector byte-identical (saved-state compare) [L2]
- [ ] 3.3 L2 timing under a polling link and client commands (esp32s3, the 7.2 harness): RAPI gap and round-trip during an update, and an Off sent at random moments of the upload (≥ 20 runs); verify scenarios "Upload with a polling link" and "Off during an update" (L2 indicative), and record the upload time [L2]
- [ ] 3.4 L2 refusals and aborts: a corrupted image, a truncated upload (client closes), an image for another chip, a foreign image (the `spikes/fw-nostd` esp32s3 build, whose `project_name` differs) without and with confirmation, the latter while the simulator charges (409 `charging`) and with the relay cut (409 `controller_state_unknown`), and an upload within 30 s of an OTA boot (409 `image_not_confirmed`); verify `otadata` is byte-identical after each refusal [L2]
- [ ] 3.5 Add a `test-hooks` hook that resets the chip after N OTA operations (and one between the `otadata` erase and write, reusing the `config-delay` hold); verify at L2 that a reset at every op class boots the previous image, and that a restart request during the switch waits for the read-back (scenario "Restart request during the switch") [L2]
- [ ] 3.6 L2 scenario 13, "OTA plus rollback": install a `--fail-boot` test image (panic at 10 s) and record whether the bundled bootloader in esp-emu rolls back. If it does, verify scenario "Failing image under a rollback bootloader" at L2; if not, record the residual in D7 and the risk list. Either way verify config is preserved and a new upload is accepted after the confirmation [L2]

## 4. Firmware hardening and docs

- [ ] 4.1 Record the size and RAM impact: image delta for `release` and `test` esp32, core-0 stack link margin (D14 table), free heap during an update on the esp32 `test` image at L2; verify both images link with the 32 KB stack floor and stay under 1,074,560 B [L2]
- [ ] 4.2 Run `/simplify` on the diff of groups 1–4 and a code review by a read-only `senior-dev`; verify findings resolved [review]
- [ ] 4.3 Update `AGENTS.md` (an "Update a unit by OTA" command row: the `curl` of design D2, with the token from `/api/v1/auth/login`), `firmware/esp32/README.md` and `tests/l2/README.md` (scenario 13); verify each documented command runs as written against an L2 unit [L1]
- [ ] 4.4 Plan and addendum: tick M1 "Nova OTA" in `plans/2026-12-08-plan-openevse-nova.md` (M1 decisions, French) and map addendum §4 scenario 13 to `tests/l2`; verify `openspec validate m1-ota --strict` passes [L1]
- [ ] 4.5 Tick in `m1-firmware-integration` the follow-up line "OTA change (owner Q2)" as covered (QB per the owner's answer to Q2 here); verify `openspec validate m1-firmware-integration --strict` passes [L1]
- [ ] 4.6 Send the firmware diff (route, `config` task branch, switch, restart) to `safety-reviewer`; verify the verdict OK, or FIX items resolved [review]

## 5. Integration

- [ ] 5.1 L2 suite end to end on esp32s3: `ci-run.sh nova all` with scenario 13 enabled, twice in a row on a clean tree; verify all pass and the flash dumps after each refusal match [L2]

## 6. Hardware (L3, owner at the bench; agents prepare images and checklists, never tick)

- [ ] 6.1 4 MB board (ESP32 v1.0, single layout): Nova → Nova with the `test` image (a version bump only). Verify the 202, one reset, the new version, the image mark (read `otadata` at 0xe000 back with `espflash read-flash` at the next bootloader entry: the running slot's entry `Valid`), the upload time, and Wi-Fi staying up [L3]
- [ ] 6.2 4 MB board, simulated controller over the real UART: an Off sent at 10 moments of an update, timed by the `test` image's store log line or `/debug/stats`; RAPI worst gap and round trip during the update; verify the Off is stored within 1000 ms (target ≤ 800 ms) and no gap reaches 2000 ms [L3]
- [ ] 6.3 4 MB board: a power cut during the slot write (at about 50 %) and a power cut within 30 s of the new image's first boot; verify the previous image boots in the first case, and in the second the previous image (upstream IDF 4.4.7 bootloader, rollback) or the new one again (bundled bootloader), with `otadata` read back each time [L3]
- [ ] 6.4 4 MB board: Nova → upstream (`openevse_wifi_v1.bin`, `?confirm=foreign-image`, controller not charging), then upstream → Nova through upstream's `/update`. Verify:
  - upstream boots on the Nova-formatted `nvs` and comes up on its own AP; if it boot-loops instead, record it and stop: D7 risk, owner decision;
  - upstream sets its own heartbeat (`$GY`);
  - Nova formats upstream's `nvs` again and marks its image (re-runs m1-firmware-integration 9.6) [L3]
- [ ] 6.5 Test EVSE (16 MB layout, ESP32 v3.0, controller 8.2.3.EU): upstream v6.0.0 → Nova through upstream's `/update` (Nova's first run on the upstream 16 MB layout: the slot at 0x650000, booted-slot detection, the mark), then a Nova → Nova update with no vehicle; verify both boots, the marks and the controller resync, and record the RAPI worst gap during the update [L3]
- [ ] 6.6 Test EVSE: Nova → upstream with `openevse_wifi_v1_16mb.bin` and confirmation; verify upstream boots, its AP or its old network comes up, and the controller runs under upstream (`$GS`, heartbeat reconfigured). This is the owner's way back [L3]
- [ ] 6.7 4 MB board: the upstream 16 MB image posted to Nova (with confirmation); verify 413 `image_too_large` with `max_bytes` 1966080 and no flash write [L3]

## Workflow follow-up

- Archive after 0.1–0.3, 2.5, 4.6 and the L3 reports of group 6 (6.4 and 6.6 are the owner's prerequisite for Nova on the test EVSE beyond the bench).
- QB (upstream Wi-Fi import): a separate change if the owner's answer to Q2 asks for it.
- Image signatures: not planned (owner Q4); M3: HA shows `firmware_update`.
- If 6.4 shows upstream boot-looping on a Nova-formatted `nvs`: a design amendment (erase `nvs` on the foreign switch, claim implications) with a safety review before the way back is used on the test EVSE.
