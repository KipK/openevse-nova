# Tasks

## 1. Workspace and toolchain

- [x] 1.1 Create the Cargo workspace (`Cargo.toml` with `crates/*` members, `rust-toolchain.toml` pinned to a stable host toolchain) and verify `cargo build --workspace` succeeds on an empty `crates/rapi` lib
- [x] 1.2 Install `espup`, pin the Xtensa toolchain version (`spikes/rust-toolchain.toml` + `spikes/TOOLCHAIN.md` with espup version and install command); verify it builds an esp-hal hello-world for `xtensa-esp32` and `xtensa-esp32s3`
- [x] 1.3 Add CI workflow running `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test --workspace` on host, verify it passes on a push of the empty crate

## 2. RAPI codec (`crates/rapi`, spec `rapi-protocol`)

- [x] 2.1 Implement checksum + frame encoding with sequence ids 01–FF and the 31-byte / 10-token limits; verify with unit tests for scenarios "Encode a command with arguments", "Sequence id zero is never used", "Over-long LCD text is rejected" [L1]
- [x] 2.2 Define the `Command` enum without raw-string access and the `installer` cargo feature for persistent/hardware-max commands; verify with tests that forbidden commands cannot be constructed without the feature and that `cargo build` without the feature exposes no such variant [L1]
- [x] 2.3 Implement `LineReader` (CR-only, LF ignored, restart on `$`, bounded buffer); verify scenarios "Boot junk is ignored" and "Restart on a new dollar sign" [L1]
- [x] 2.4 Implement checksum validation and `decode` into `Inbound` (OK/NK with optional seq id, unchecked, corrupt); verify scenario "Corrupted response" [L1]
- [x] 2.5 Implement the pure correlation function (matching, stale, NK-without-seq); verify the three correlation scenarios [L1]
- [x] 2.6 Decode async events `$AT`, `$AB`, `$AN`, `$WF`; verify scenarios "State change arrives before the response" and "Controller reboot" [L1]
- [x] 2.7 Typed decoding of `GV GS GG GU GC GE GF GP SC SY` replies with correct hex/decimal bases and integer units; verify scenarios "Status reply", "Clamped current is reported", "Absent temperature sensor" [L1]
- [x] 2.8 Controller variant detection from `GV`; verify scenarios "EmonEVSE v8" and "Unknown version string" [L1]
- [x] 2.9 Add proptest over arbitrary byte streams (≤ 4096 bytes) for `LineReader` + `decode`; verify no panic and bounded memory [L1]
- [x] 2.10 Add golden-frame replay test harness reading `tests/golden/**/*.rapi`; verify it passes on a sample file [L1]
- [x] 2.11 Derive golden frames from controller source for v9.0 (HEAD) and v8.2 (tag `5a2cf42`), with a source-line citation per frame. Cover boot `$AB` + junk, `$AT`, `GV GS GG GU GC GE GF GP`, `SC V` clamp, `SY` miss and ack, `$NK` without seq. Verify the replay test passes [L1]
- [x] 2.12 Send the codec diff to `safety-reviewer`; verify verdict OK (or FIX items resolved)

## 3. Test relay (`tools/nova-rapi-relay`, spec `rapi-test-relay`)

- [x] 3.1 Implement dual-client bridging with reconnect and the frame log; verify with a pytest using two local fake TCP servers (scenarios "Normal forwarding", "Simulator restarts", "Log a round-trip") [L1]
- [x] 3.2 Implement the 127.0.0.1 control port and fault injection (drop, delay, corrupt, inject, garbage, cut); verify scenarios "Response timeout", "Link cut", "Injected controller reboot" with pytest [L1]
- [x] 3.3 Implement strict mode (seq-id strip/echo, checksum recompute, CR-only, 31-byte drop); verify scenarios "Sequence id echoed" and "Over-long command silently dropped" [L1]
- [x] 3.4 Document usage in `tools/nova-rapi-relay/README.md` and verify the documented commands run as written against a local OpenEVSE_Emulator container

## 4. Runtime spike (design D6)

- [x] 4.0 Copy upstream `min_spiffs.csv` and `openevse_16mb.csv` unchanged into `partitions/`; verify a checksum diff against `../openevse_esp32_firmware` is identical
- [x] 4.1 Build `spikes/fw-nostd` (esp-hal + esp-radio + Embassy, pinned versions) with the D6 feature list for `xtensa-esp32`; verify it compiles and report app image size
- [x] 4.2 Build `spikes/fw-std` (esp-idf-svc, pinned ESP-IDF 5.5) with the same feature list; verify it compiles and report app image size
- [x] 4.3 Run both spikes on esp-emu (ESP32-S3 build) with HTTP via `hostfwd` and MQTT via the host gateway; verify HTTP + WS + MQTT respond [L2]
- [x] 4.4 Prove the chain esp-emu UART1 ↔ relay ↔ OpenEVSE_Emulator: `$GV`/`$GS` round-trip from each spike; verify with an automated pytest smoke script [L2]
- [x] 4.5 Attempt the same on esp-emu classic ESP32 model; verify outcome (works / fails + reason) is recorded in the emulation addendum [L2]
- [x] 4.6 Add the L2 smoke (4.4) to CI with pinned esp-emu version; verify CI run green and artefacts (emu log, relay log) uploaded
- [x] 4.7 Dual-core layout in both spikes (D6): network on core 0, RAPI link on core 1; `/status` reports the core the RAPI task runs on and the worst RAPI round-trip / frame gap since boot; verify the L2 smoke passes for both spikes and record whether esp-emu runs the second core [L2]

## 5. Hardware checks — owner (L3, agents cannot complete)

- [x] 5.3 Flash each spike on the 4 MB board (bench, never production), with raw RAPI logging on, and save the logs as `tests/golden/real/<controller-version>/*.rapi`: measure free heap (idle and during a TLS session), run 20 AP reboots, AP-fallback test, OTA + forced rollback; fill the D6 table [L3] **Closed (owner 2026-12-16):** free heap with TLS, the AP reboots (cut to 5 cycles by the owner), the AP fallback and OTA with forced rollback were run by the owner on 2026-12-09 (`m1-firmware-integration` design, "Owner answers" QC; outcome in D6); the raw RAPI capture is superseded by the Nova console capture of `m1-debug-console` 6.3 on the test charger (controller 8.2.3.EU), replayed by 6.1.
- [x] 5.3b Run the read-only spike (`$GV`/`$GS`/`$GG` polling only) on the spare charger (controller v8.2) with raw RAPI logging on; save the logs to `tests/golden/real/v8.2/` [L3] **Closed (owner 2026-12-16):** the read-only polling ran on the test charger on 2026-12-09 (`m1-firmware-integration` design, "Owner answers", RAPI latency run); the golden capture is superseded by the Nova console capture of `m1-debug-console` 6.3 (the spike is frozen).
- [x] 5.4 Verify on the bench controller: `$SY 30 6` fallback to 6 A after a missed pulse, ack + re-apply current, boot lock `$SB` behaviour, PP cable cap visible in `$GC` [L3] **Closed (owner 2026-12-16):** superseded by `m1-rapi-link-and-constraints` 7.1 (heartbeat), 7.2 (boot lock), 7.3 (PP cap) and `m1-charge-control` 7.3, which run them on Nova; their vehicle parts are `v1-real-charger-validation` tasks 1.1 (heartbeat) and 2.6 (PP cap).
- [x] 5.5 Firmware switching round-trip on the 4 MB and 16 MB boards (D8), per spike:
  - start from upstream; OTA to the spike via upstream's `/update`;
  - OTA back to upstream by uploading its image to the spike's `/update`;
  - check that upstream boots and can be reconfigured;
  - test rollback with a deliberately failing image under the existing bootloader.

  Record the results in the D6 table. [L3] **Closed (owner 2026-12-16):** done by the owner's third and fourth runs of 2026-12-09, (a) to (d) on the 4 MB and 16 MB boards for `fw-nostd`, and `fw-std` on 16 MB (`m1-firmware-integration` design, "Owner answers" QC); `fw-std` under the 4 MB upstream bootloader was not run (owner decision 2026-12-09); Nova itself in `m1-firmware-integration` 9.6.

## 6. Decision and integration

- [x] 6.1 Replay the real frames logged in 5.3/5.4 (v9 bench and v8.2 spare charger) in the codec tests; fix discrepancies with the source-derived frames; verify all golden tests pass [L1] **Triage 2026-12-16:** open, no vehicle needed: replay the 8.2.3.EU capture of `m1-debug-console` 6.3. No separate v9 capture (owner 2026-12-16: 8.2.3 and 9.0 behave the same for Nova). **Done 2026-12-17:** the 8.2.3.EU console capture (image 7a0cda4) is replayed from `tests/golden/captured/v8.2/` (`$FE` against a pause, `$FR` reboot with boot text, `$AT 00`/`$AB 00`, resync and resume, `$SC` restore); no codec discrepancy [L1].
- [x] 6.2 Record the runtime decision with the D6 measurements in spec §21 item 12; adapt `esp-firmware-dev` agent and `esp-idf-rust` skill (rename/rewrite for no_std if chosen); verify `openspec validate m0-foundations` passes **Decision final (owner 2026-12-16):** esp-hal + Embassy, `no_std` (M1 is built on esp-hal 1.3.0, `m1-firmware-integration` 1.9); recorded in spec §21 item 12. Left for `esp-firmware-dev`, outside this change: rewrite the `esp-idf-rust` skill and the `esp-firmware-dev` agent description for esp-hal `no_std`.
- [x] 6.3 Fill the "Commands" section of `AGENTS.md` (build, test, flash, emulator, size) and verify each command runs as written **Closed (owner 2026-12-16):** the "Commands" section of `AGENTS.md` is filled and kept current by every change since (firmware build and gates, L2 suite, `nova-nvs`, OTA, UI).

## Workflow follow-up

- Remove or archive `spikes/` once the runtime decision is recorded.
- Archive the change after safety review and owner review.
