# Tasks

Agent routing: `senior-dev` for 3.1, 3.3, 3.4 and 5.1 (safety defaults, write/erase ordering, restart invariants); `esp-firmware-dev` for group 6; `rust-dev` for everything else. Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Tests are named after the spec scenarios (`scenario_<snake_case_name>`). Groups 3 and 5 need the `m1-charge-control` boundary types (its task 2.1) and `set_installer_max` (its task 4.6).

## 0. Gate before implementation

- [x] 0.1 Send the revised `design.md` (D3, D4, D6, D8, D9, failure modes) and both spec deltas to `safety-reviewer` (second pass after the FIX verdict of 2026-12-08); verify a recorded verdict OK, or FIX items folded back and `openspec validate m1-config --strict` still passing
- [x] 0.2 Record the owner answers to Q1 (fresh unit blocked until commissioning) and Q2 (SNTP only) in `design.md` and plan M1 item 6; verify the plan text matches, and update specs/tasks if an answer differs from the recommended default

- [x] 0.3 Host-name amendment (owner decision 2026-12-08: `extra_host_names` in the system record, design D1/D3/D4/D5): reviewed together with `m1-api-v1` task 0.3; verify that verdict covers this change and `openspec validate m1-config --strict` passes

## 1. Crate scaffold

- [x] 1.1 Create `crates/config` (`#![no_std]`, `#![forbid(unsafe_code)]`, no `alloc`) with dependencies `evse-core`, `rapi`, `serde` (derive, no default features), `postcard` (no default features), `heapless`; give a one-line justification per dependency in the task report; verify `cargo build -p config` and `cargo build -p config --target riscv32imc-unknown-none-elf` (install the target with rustup if missing)

## 2. Records and codec (spec `config`)

- [x] 2.1 Implement the envelope (key, version, postcard payload, CRC-32) and the v1 DTOs of design D3 (user, installer, system, credentials) with conversions to and from `UserSettings` and `ChargerConfig` (heartbeat left at the `LinkConfig` default); commit golden v1 records in `crates/config/tests/golden/`; verify scenarios "Released version decodes", "Corrupted byte", "Record from a newer firmware" [L1]
- [x] 2.2 Implement read and write validation with absolute ranges and field-named errors (D3); verify scenarios "Installer maximum too high", "Voltage too low", "Stored limit above the installer maximum", plus boundaries at 6000/80000 mA, 100000/260000 mV, temporary duration 59/60/86400/86401 s, SSID 32/33 bytes, PSK 7/8/63/64 chars, hostname with a trailing dot refused [L1]
- [x] 2.3 Implement `Secret<N>` (redacting `Debug`, no `Display`, `expose()`) and the display view with `*_set` flags (D7); verify scenarios "Configuration read", "Debug output", and a test that searches the formatted output of every config type for a known secret [L1]
- [x] 2.4 Add two proptests: arbitrary bytes (≤ 512) as each key, and structured envelopes with a valid CRC, any key/version and arbitrary postcard payloads; verify scenario "Arbitrary stored bytes" with ≥ 10 000 cases each: no panic, every value within D3 ranges or the D4 fail-safe [L1]

- [x] 2.5 Append `extra_host_names: heapless::Vec<heapless::String<64>, 4>` as the last field of `SystemV1` and of the system config/view types (version stays 1: no image has written configuration to flash yet, design D5; check this before starting and record the freeze when the first config-writing image is flashed); raise `MAX_RECORD_LEN` to 512 and the "does not fit" messages; add the public LDH name check of design D3 (`config::validate`, used by `api::guard` later) and the extra host name rule (including `local`): refused on write; on read, a list breaking it is dropped to empty with the warning `extra_host_names_dropped` while the rest of the record stays readable, and a record that does not decode stays unreadable; system fail-safe with an empty list; regenerate the unreleased golden `system_v1.bin` with two extra names; raise the task 2.4 proptests to arbitrary bytes ≤ 1024. Verify scenarios "Extra host names accepted", "Invalid extra host name", "Too many extra host names", "Stored extra host name outside the rule", "Stored system record that does not decode", "Arbitrary stored bytes", that a worst-case system record (every field at its maximum) encodes within 512 bytes, and that the formatted output of the system types still redacts the PSK [L1]

## 3. Configuration manager (sans-IO, design D1, D4, D6, D8)

- [x] 3.1 Implement `load` with the D4 table ("present" vs readable, fresh = installer absent, user absent on a commissioned unit → Off/6000 mA, credentials → unclaimed / claimed / recovery required); verify scenarios "Fresh unit does not charge" (with the resolver gate), "Unreadable user record", "Missing user record on a commissioned unit", "Unreadable installer record while charging", "Corrupted credentials on a commissioned unit", "Credentials missing on a commissioned unit" [L1]
- [x] 3.2 Implement `observe_settings` with the value reference (last stored or in flight), Off always within 1000 ms, Normal within 1000 ms but ≤ 1 per 10000 ms and the limit class (30000 ms), `poll_write`/`done`, retries and the "settings not saved" warning; verify scenarios "Limit restored after restart", "Mode stored promptly", "Automation tracking a limit", "Mode toggling flood" (also checking Off writes ≤ Normal writes + 1), "Change survives a dropped event", "Write recovers", and that resetting `settings_rev` to 0 with changed values still triggers a write [L1]
- [x] 3.3 Implement `stage_installer`/`stage_system`/`stage_credentials` with persist-then-apply ("applied" only after `done(ok)`), the decrease exception (decrease = below the accepted value; accepted unsaved, warning, retries every 1000 ms of the latest staged value, `stage_installer` replacing any queued installer write), commissioning that writes the user record before the installer record and whose apply is one core message running `set_installer_max(max)` then `command(SetPermanentLimit { limit_ma: max })`, and in-place application with the clamped user record stored afterwards; verify scenarios "Commissioning opens the gate" (running and stored permanent limit both = max after 30000 ms), "Power cut during commissioning", "Installer lowers the maximum", "Storage failure on an installer increase", "Storage failure on an installer decrease", "Retry superseded by a later change" [L1]
- [x] 3.4 Implement `factory_reset` as a write of the user record with mode Off, then erases in the order installer, user, system, credentials (each step retried, `reset_stalled` after 3 failures); verify scenarios "Reset interrupted after the installer record", "Reset completed", and a test that interrupts after each erase, reloads, and checks the unit is never commissioned and unclaimed [L1]

## 4. Wall clock and SNTP (`config::clock`, spec `wall-clock`)

- [x] 4.1 Implement `sntp_request(nonce)` and the total `parse_reply` with the checks of design D9; verify scenarios "Spoofed reply", "Kiss-o'-death", "Unsynchronised server", and a reply captured from a public NTP server stored as a golden datagram [L1]
- [x] 4.2 Implement era handling and the plausibility window from `BUILD_UNIX_S`; verify scenarios "Time in 1970", "After the 2036 rollover" [L1]
- [x] 4.3 Implement the sans-IO SNTP schedule (backoff 30→300 s, 3600 s refresh, kiss-o'-death wait, disabled when the server is empty), the clock status, and the `clock_jump` warning above 60 s; verify scenarios "Server unreachable", "First valid reply", "Temporary limit before the first sync" (with a `Charger`), "Clock steps forward during a temporary limit" [L1]
- [x] 4.4 Add a proptest feeding arbitrary datagrams (≤ 1500 bytes) to `parse_reply`; verify scenario "Arbitrary datagram" with ≥ 10 000 cases [L1]

## 5. Integration with the charger

- [x] 5.1 Add `crates/config/tests/restart.rs` with a restart-invariant proptest: random commands, installer changes, clock samples, write failures and power cuts at any write or erase (dropping pending writes, optionally the one in flight), then a new manager and `Charger` from the map. Check: the settings the charger applies equal the last completed write per record as clamped by the charger, or the fail-safe; never Normal from an unreadable record; never above the stored installer maximum; never commissioned and unclaimed. Verify scenario "Random power cuts" with ≥ 5000 cases [L1]
- [x] 5.2 Send the `crates/config` diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 6. Firmware-level verification (needs the firmware integration change; L2/L3)

- [ ] 6.1 Run record writes and sector erases on core 0 while core 1 runs the RAPI link from flash: record whether core 1 stalls or faults on a cache access, and the longest stall; verify the result and any IRAM placement it requires are recorded in design D6 [L2 indicative on esp32s3, L3 on ESP32]
- [x] 6.2 During forced sector erases at 1 per 2 s for 10 min with the controller polled, count RAPI checksum/timeout failures, `Down` transitions and heartbeat misses; verify no `Down`, no missed heartbeat, and every failure recovered by a retry [L3; L2 relay run as a smoke check] **L2 smoke done (m1-firmware-integration 8.5, 2026-12-12: 303 erases in 604 guest s, no `Link(`, heartbeat never expired, 0 frames lost; esp-emu does not model the flash cache); L3 stays open (m1-firmware-integration 9.4)**
- [ ] 6.3 Cut power during user, installer and credentials writes and during a factory reset (≥ 20 cuts each, relay or bench supply), then boot; verify every boot matches the D4/D8 tables and that no cut produced a commissioned unclaimed unit [L3]
- [x] 6.4 (L2 on esp32s3 with change `m1-firmware-integration` task 4.4: `tests/l2/test_sntp.py` and `sntp_server.py`: a good reply, wrong nonce, stratum 0 (with LI 3), LI 3 and a 2020 time are served by a host responder through esp-emu's gateway; every bad one is ignored with the clock Unset, the retry or the hour-long kiss-o'-death wait in the log; silent server: queries at 0, 30, 90 s in CI, the full 0, 30, 90, 210, 450 s and the next in 300 s opt-in (`NOVA_L2_SNTP_FULL=1`); real server: `pool.ntp.org` through esp-emu's DNS and NAT, accepted, by hand. The clock status is the `SntpClient`'s own, logged per query. Emulated chain only; a real LAN server and the hardware clock are L3) Run the SNTP client against a real server and against a local server sending a wrong nonce, stratum 0 and leap indicator 3; verify the clock status, the backoff schedule and that bad replies are ignored [L2]

## Workflow follow-up

- Firmware integration change: flash backend (`sequential-storage` map on `nvs`, partition read at 0x8000), SNTP UDP client, RNG nonce, `BUILD_UNIX_S`; it unblocks group 6.
- Web UI change: first-run commissioning, warning that a plugged-in vehicle starts charging after the 60 s resume dwell once the maximum is set.
- Later changes add the MQTT (M3), energy (M2) and RFID (M4) records under design D2–D7.
- Archive after `m1-charge-control`, 5.2 and the group 6 reports.
