# Design

## Context

- See proposal.md (Why). The consumer contract comes from `m1-charge-control` design D7/D9:
  - `Charger::new(ChargerConfig { installer_max_ma, link: LinkConfig, resume_dwell_ms }, UserSettings { mode, permanent_ma, temporary: Option<TemporarySetting { limit_ma, set_at_unix_s, until_unix_s }> })`;
  - `state().settings` and `state().settings_rev` drive persistence, not events;
  - restored settings are clamped by the charger with a warning;
  - `set_wall_clock(now_ms, unix_s)`;
  - installer changes rebuild the `Charger`.
- Resolver (`m1-rapi-link-and-constraints`): an installer maximum below 6000 mA closes the gate "installer configuration invalid".
- Runtime is provisionally esp-hal + Embassy, dual core: network on core 0, control on core 1 (plan M1 note). The `nvs` partition (0x9000, 0x5000 = 5 × 4 KiB sectors in both upstream tables, spec §21.7) belongs to Nova.
- ESP32 flash erase/write disables the flash cache, which stalls code running from flash on **both** cores. Evidence: ESP-IDF docs, "SPI Flash API concurrency constraints" (https://docs.espressif.com/projects/esp-idf/en/stable/esp32/api-reference/peripherals/spi_flash/spi_flash_concurrency.html). Whether esp-hal/esp-storage behaves the same way is unverified. A 4 KiB sector erase on typical NOR parts takes tens of ms, up to a few hundred ms worst case (datasheet class figure, not measured on the board's chip).

## Goals / Non-Goals

**Goals:** every byte sequence read from storage yields a valid, safe configuration; no setting silently rises after a restart or a corruption; flash wear is bounded under hostile API use; the whole crate is L1-tested.

**Non-Goals:** the flash backend and SNTP socket (firmware integration); auth and transport (`m1-api-v1`); per-domain records for MQTT, energy and RFID (added later under the same rules); timezones.

## Decisions

### D1. New crate `crates/config`, sans-IO, no storage trait
- The `ConfigManager` takes the stored records at boot (`load(&[(RecordKey, &[u8])])`) and returns the decoded configuration with a status per record. At run time:
  - `observe_settings(now_ms, &UserSettings, rev)` stages a user write when `rev` differs from the last revision stored;
  - `stage_installer`/`stage_network`/`stage_credentials` validate and stage;
  - `poll_write(now_ms) -> Option<Write { key, bytes }>` hands out one write; the firmware reports `write_done(key, ok)`;
  - `next_deadline_ms()`.
- Tests drive it with a `BTreeMap` in test code; that is the "in-memory store". The firmware backend is a loop of about 20 lines around the flash map.
- `no_std`, no allocator: records are at most 256 bytes (`heapless::Vec`).
- Rejected: a `Store` trait. The likely backend (`sequential-storage`) is async while host tests are sync, so a trait would force async into the domain crate or a blocking shim into firmware. A trait would also hide the write ordering that D6 must control.
- Rejected: putting the code in `evse-core`. Persistence is not charging logic, and `evse-core` stays free of serde.

### D2. Four records, postcard payload, versioned envelope with CRC
- Keys: `user` (1), `installer` (2), `network` (3), `credentials` (4). Each is written independently, so a limit change never rewrites the Wi-Fi secret and one corrupt record does not take the others with it.
- Envelope: `key u8 | version u8 | postcard payload | CRC-32 LE` over everything before the CRC. The CRC is checked even when the backend has its own, because the record must be self-validating whatever the backend.
- Payloads are **persisted DTOs** (`UserV1`, `InstallerV1`, …) in `config`, converted to and from the domain types. A refactor of `evse-core` therefore cannot silently change the flash format.
- postcard: `no_std`, no allocator, documented stable 1.x wire format, small code. serde derive is shared with the API crate. Rejected: hand-written byte layouts (more code to fuzz for 4 records). Rejected: serde on domain types (couples the flash format to domain refactors).

### D3. Schema v1 and validation
| Record | Fields | Valid range |
|---|---|---|
| user | mode, `permanent_ma`, temporary {`limit_ma`, `set_at_unix_s`, `until_unix_s`} | as charge-control (6000..=installer max, clamped by the charger) |
| installer | `max_current_ma`, `heartbeat_interval_s`, `nominal_voltage_mv` | 6000..=80000 mA; 1..=60 s; 100000..=260000 mV |
| network | `hostname`, `wifi_ssid`, `wifi_psk` (secret), `sntp_server` | RFC 1123 label ≤ 32; SSID 1..=32 bytes or empty (no STA); PSK empty or 8..=63 printable ASCII; host name or IPv4 ≤ 64 chars, empty = SNTP off |
| credentials | `installer_pin: Option<PinRecord { alg u8, iterations u32, salt [u8;16], hash [u8;32] }>` | opaque here; produced and checked by `m1-api-v1` |

- `ChargerConfig` is built from `installer` plus `LinkConfig::default()` with the persisted heartbeat interval and voltage. `resume_dwell_ms` stays the charge-control default (YAGNI).
- Validation runs on read and on write. A write that fails validation is refused with the field and the bound, so the API can report them.
- The installer maximum bounds user limits: the charger validates commands against it and clamps restored settings (charge-control). Lowering it rebuilds the `Charger`, which clamps and bumps `settings_rev`, so the clamped value is persisted.

### D4. Defaults and unreadable records (safety)
| Record state | user | installer | network | credentials |
|---|---|---|---|---|
| missing (fresh) | Normal, `permanent_ma` follows the installer max (6000 mA while it is 0), no temporary | `max_current_ma` = 0 → gate closed until commissioned (owner Q1) | no STA, hostname `nova-<id>`, SNTP `pool.ntp.org` | unclaimed |
| corrupt, newer version, or invalid | **Off**, 6000 mA, no temporary, warning | 0 → gate closed, warning | as missing, warning | unclaimed, warning |

- "Missing" and "unreadable" differ for the user record on purpose. A fresh unit has no user intent to lose. An unreadable record may have hidden an Off, and Nova must not turn it into Normal.
- A newer-version record (downgrade) is treated as unreadable and overwritten at the next save of that domain. A downgrade loses that domain; this is documented.
- While no user record has ever been stored, storing an installer maximum also sets the user limit to it. Without this, commissioning a fresh unit would leave the user at 6000 mA.
- `Charger::new` must accept an installer maximum of 0: the user limit becomes 6000 mA, nothing panics, and the gate is closed. That is a charge-control edge case; task 1.2 checks it.
- `<id>` is passed in by the firmware (last 3 MAC bytes, hex).
- Rejected: falling back to 6000 mA for an unreadable installer record. It would charge on an installation whose rating Nova no longer knows. The closed gate is visible and needs no new mechanism.

### D5. Migration
- One decode function per stored version, each migrating to the current DTO. v1 is the only version now.
- Golden records for every released version live in `crates/config/tests/golden/` and never change. A test decodes each one.
- Adding a field means a new version; there are no "optional trailing bytes" tricks.

### D6. Write semantics
- **Backend contract** (firmware integration): replacing one record is atomic. After a power loss the record reads as the complete old bytes or the complete new bytes. The CRC turns any violation into "unreadable", which D4 handles safely. Recommended backend: `sequential-storage` map on `nvs`; its power-fail behaviour is per its docs and unverified until the integration change's power-cut test (L2/L3).
- **User settings: apply, then persist.** Commands take effect in the charger at once. The manager writes the latest settings at most once per 1000 ms, and the latest value wins. Wear bound: at about 40 bytes per write over 20 KiB, a page erase every ~100 writes; a hostile client limited to 1 write/s needs years to wear 100k-cycle sectors.
- **Installer, network and credentials: persist, then apply.** The write must succeed before the `Charger` is rebuilt or the network restarted. On failure the API reports a storage error and nothing changes.
- A failed write is retried at the next deadline (≥ 1000 ms) and raises a `ConfigWriteFailed` warning until it succeeds.
- Flash stall: a write can stall both cores for up to a few hundred ms (Context). The RAPI link tolerates it: bytes lost from the UART FIFO become checksum or timeout failures that are retried, and the 10 s target TTL and 30 s heartbeat are far longer. The firmware integration change must measure it (L2/L3).

### D7. Secrets
- `Secret<N>`: its `Debug` prints `<redacted>`, it has no `Display` and no `Serialize` outside the persisted DTO, and it offers `expose()` for the Wi-Fi/MQTT client only.
- Views for the API carry `wifi_psk_set: bool`, never the value. The PIN exists only as `PinRecord`.
- Wi-Fi PSK and the MQTT password are stored readable because Nova must present them. Only flash encryption protects them, and it is out of v1 (spec §13.2; needs USB provisioning). A physical flash read reveals them, as with upstream.

### D8. Factory reset and recovery
- `factory_reset()` yields "erase all records". The firmware erases, then restarts. After restart the D4 "missing" column applies: charging is blocked until commissioning, and the device is unclaimed with no STA (provisioning AP).
- Physical recovery in M1 is erasing `nvs` over USB (`espflash erase-region 0x9000 0x5000`; physical access by definition). The GPIO0 gesture comes in M4.

**Charging on these paths (D4, D8):**
- Corrupt installer record → gate closed → pause. A controller found sleeping stays asleep (charge-control Q1).
- Corrupt user record → Off → pause.
- Factory reset → restart → as fresh (blocked).
- None of these paths sends `$FE` or `$SB`, and none can raise the permitted current above the controller's own maximum (the resolver min-combines the controller capacity).

### D9. Wall clock and SNTP (`config::clock`)
- **Codec.** `sntp_request(nonce: [u8;8]) -> [u8;48]` builds a request with version 4, mode 3, and the transmit timestamp set to a random nonce (RFC 4330 §6: the nonce cannot be guessed by an off-path spoofer and does not reveal Nova's clock). `parse_reply(&[u8], nonce, sent_ms, recv_ms)` is total and accepts only when:
  - length ≥ 48 and mode = 4;
  - leap indicator ≠ 3 and stratum is 1..=15 (0 = kiss-o'-death → back off);
  - the originate timestamp equals the nonce;
  - the transmit timestamp is non-zero;
  - the round trip is ≤ 5000 ms.
- Time = server transmit time + round trip / 2. NTP era: a seconds value below the build epoch's NTP value is read as era 1, so the code is correct past 2036-02-07.
- **Plausibility.** A sample is accepted when `BUILD_UNIX_S ≤ t ≤ BUILD_UNIX_S + 20 years`. `BUILD_UNIX_S` is a firmware constant and is never below 1767225600 (2026-01-01, the charge-control floor). Rejected samples are counted for diagnostics.
- **Set.** The clock is "set" after the first accepted sample of this boot; it is never carried across a restart (the boards have no RTC battery). Every accepted sample calls `set_wall_clock`. The charger keeps monotonic images for active temporary limits, so later steps neither shorten nor extend them (charge-control D7). Clock status for clients: `unset` or `synced { last_sync_age_s }`.
- **Schedule** (firmware, stated here so it can be tested in L2): query at network up, retry after 30 s doubling to 300 s until the first success, then every 3600 s; a kiss-o'-death waits 3600 s.
- Rejected: the `sntpc` crate. Its docs describe only a zero-timestamp check (unverified beyond docs.rs), and the codec is about 100 lines that we need to fuzz anyway.

## Failure modes

| Failure | Behaviour |
|---|---|
| Power loss during a write | backend atomic; else CRC fails → D4 unreadable (safe side) |
| Bit rot in a record | CRC → D4 unreadable, warning |
| Record from a newer Nova (downgrade) | unreadable, overwritten at the next save of that domain |
| Write fails (flash full or error) | user: retried each second, warning, RAM value in force; installer/network: refused, nothing applied |
| Power loss within 1 s of a user change | the previous user setting returns, still bounded by every cap |
| Hostile write flood | user writes coalesced to ≤ 1/s; installer writes need a session (`m1-api-v1`) |
| No SNTP (offline, DNS down, KoD) | clock unset: temporary limits refused, restored ones apply as the lower limit (charge-control D7) |
| Spoofed or implausible SNTP reply | nonce, mode and stratum checks; plausibility window; counted and ignored |
| SNTP step after the clock was set | `set_wall_clock` again; active temporary limits follow their monotonic image |
| Flash stall during erase | both cores may stall up to a few hundred ms; the RAPI link retries; measured in integration |
| Nova restart | config reloaded; clock unset until SNTP; user pause not persisted (charge-control) |

## Risks / Trade-offs

- [The first-commissioning block (Q1) means a unit migrated from upstream does not charge until the installer maximum is set] → one step of the first-run flow; the closed gate is shown in the state.
- [Downgrade loses newer records] → documented; no upstream import either (spec §21.7).
- [`sequential-storage` power-fail claims are unverified] → the CRC envelope makes any violation fail safe; integration adds a power-cut test.
- [Wi-Fi PSK is readable from flash] → same as upstream; flash encryption is a post-v1 evaluation (spec §13.2).
- [SNTP-only time: offline installs have no temporary limits] → owner Q2.

## Migration Plan

New crate, no previous Nova data. Upstream data in `nvs` is ignored: unknown keys are not read, and the backend may reformat the partition (spec §21.7). Rollback = previous Nova image; its records decode or fall back per D4.

## Owner questions

- **Q1. Fresh unit without installer configuration.** Recommended: **no charging until the installer sets the maximum current** (gate closed, shown in the UI and first-run flow). Alternative: charge at 6000 mA until commissioned.
- **Q2. Clock source when SNTP is unavailable.** Recommended: **SNTP only in M1**, so offline installs cannot use temporary limits. Alternative: an additive `POST /api/v1/commands/clock` that takes the browser time while SNTP has never synced this boot.
