# Tasks

Agent routing: `senior-dev` for 3.1 and 3.3 (safety defaults, apply ordering); `rust-dev` for everything else. Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Tests are named after the spec scenarios (`scenario_<snake_case_name>`). Groups 3 and 5 need the `m1-charge-control` boundary types (its task 2.1).

## 0. Gate before implementation

- [ ] 0.1 Send `design.md` (D3, D4, D6, D8, D9, failure modes) and both spec deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back and `openspec validate m1-config --strict` still passing
- [ ] 0.2 Record the owner answers to Q1 (fresh unit blocked until commissioning) and Q2 (SNTP only) in `design.md` and plan M1 item 6; verify the plan text matches the design, and update specs/tasks if an answer differs from the recommended default

## 1. Crate scaffold

- [ ] 1.1 Create `crates/config` (`#![no_std]`, no `alloc`) with dependencies `evse-core`, `rapi`, `serde` (derive, no default features), `postcard` (no default features), `heapless`; give a one-line justification per dependency in the task report; verify `cargo build -p config` and `cargo build -p config --target riscv32imc-unknown-none-elf` (install the target with rustup if missing)

## 2. Records and codec (spec `config`)

- [ ] 2.1 Implement the envelope (key, version, postcard payload, CRC-32) and the v1 DTOs of design D3 with conversions to and from `UserSettings` and `ChargerConfig`; commit golden v1 records in `crates/config/tests/golden/`; verify scenarios "Released version decodes", "Corrupted byte", "Record from a newer firmware" [L1]
- [ ] 2.2 Implement read and write validation with field name and bounds in the error (D3); verify scenarios "Installer maximum too high", "Heartbeat interval zero", plus boundary tests at 6000/80000 mA, 1/60 s, 100000/260000 mV, SSID 32 bytes, PSK 7/8/63/64 chars [L1]
- [ ] 2.3 Implement `Secret<N>` (redacting `Debug`, no `Display`, `expose()`) and the display view with `*_set` flags (D7); verify scenarios "Configuration read", "Debug output", and a test that greps formatted output of every config type for a known secret [L1]
- [ ] 2.4 Add a proptest feeding arbitrary bytes (≤ 512) as each record key; verify scenario "Arbitrary stored bytes" with ≥ 10 000 cases: no panic, and every loaded value is within D3 ranges or the D4 defaults [L1]

## 3. Configuration manager (sans-IO, design D1, D4, D6, D8)

- [ ] 3.1 Implement `load` with the D4 table (missing vs unreadable per record, warnings, user limit following the installer maximum while no user record exists); verify scenarios "Fresh unit does not charge" (with the resolver gate), "Unreadable user record", "Unreadable installer record while charging", and that no input yields mode Normal from an unreadable user record [L1]
- [ ] 3.2 Implement `observe_settings` with revision tracking, 1000 ms coalescing, `poll_write`/`write_done`, retries and the "settings not saved" warning; verify scenarios "Limit restored after restart", "Slider drag coalesced", "Change survives a dropped event", "Write recovers" [L1]
- [ ] 3.3 Implement `stage_installer`/`stage_network`/`stage_credentials` with persist-then-apply (the manager reports "applied" only after `write_done(ok)`), first commissioning setting the user limit, and the clamped user record written after an installer change; verify scenarios "Commissioning opens the gate", "Installer lowers the maximum", "Storage failure on installer change" [L1]
- [ ] 3.4 Implement `factory_reset` (one "erase all" operation, then fresh defaults on the next load); verify scenario "Reset during a charge" by reloading from an empty map and driving a `Charger` [L1]

## 4. Wall clock and SNTP (`config::clock`, spec `wall-clock`)

- [ ] 4.1 Implement `sntp_request(nonce)` and the total `parse_reply` with the checks of design D9; verify scenarios "Spoofed reply", "Kiss-o'-death", "Unsynchronised server", and a reply captured from a public NTP server stored as a golden datagram [L1]
- [ ] 4.2 Implement era handling and the plausibility window from `BUILD_UNIX_S`; verify scenarios "Time in 1970", "After the 2036 rollover" [L1]
- [ ] 4.3 Implement the sans-IO SNTP schedule (next query time, backoff 30→300 s, 3600 s refresh, kiss-o'-death wait, disabled when the server is empty) and the clock status (`unset` / `synced { last_sync_age_s }`); verify scenarios "Server unreachable", "First valid reply", "Temporary limit before the first sync" (with a `Charger`) [L1]
- [ ] 4.4 Add a proptest feeding arbitrary datagrams (≤ 1500 bytes) to `parse_reply`; verify scenario "Arbitrary datagram" with ≥ 10 000 cases [L1]

## 5. Integration with the charger

- [ ] 5.1 Add `crates/config/tests/restart.rs`: load → `Charger::new` → commands → `observe_settings` → writes into a map → new manager and `Charger` from that map; cover a temporary limit across restart without and with a clock, mode Off, and a clock step; verify scenarios "Clock steps forward during a temporary limit" and that no restart raises the user limit or turns Off into Normal [L1]
- [ ] 5.2 Check that `Charger::new` with an installer maximum of 0 clamps the user limit to 6000 mA without panic and reports the closed gate; add the test in `evse-core` if missing; verify the test passes [L1]
- [ ] 5.3 Send the `crates/config` diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## Workflow follow-up

- Firmware integration change: flash backend (`sequential-storage` map on `nvs`, read from the partition table at 0x8000); SNTP UDP client and RNG nonce; `BUILD_UNIX_S`; power-cut test during writes (L2 with esp-emu reset if possible, L3 otherwise); measure the flash-write stall on core 1 and the RAPI link behaviour during it (L2/L3); first-run commissioning in the UI.
- Later changes add the MQTT (M3), energy (M2) and RFID (M4) records under design D2–D7.
- Archive after `m1-charge-control` (boundary types) and after 5.3.
