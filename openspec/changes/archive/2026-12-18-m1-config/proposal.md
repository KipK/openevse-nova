# Proposal

## Why

`m1-charge-control` builds a `Charger` from a `ChargerConfig` and `UserSettings`, but nothing stores them: every Nova restart would lose the mode, the limits and the installer maximum. Temporary limits are refused without a wall clock (owner decision Q2), and nothing provides one. Plan M1 item 6 and `m1-api-v1` need a versioned, validated, power-loss-safe configuration and a trusted time source first.

## What Changes

- New crate `crates/config` (`no_std`, no allocator, host-tested). It holds four versioned records with an integrity check, defaults, validation and migration: user settings, installer (maximum current), system (voltage, hostname, extra host names, Wi-Fi, SNTP server) and credentials.
- A sans-IO configuration manager: the firmware hands it the stored bytes at boot and performs the writes and erases it asks for.
  - User settings are persisted when they differ in value from the last stored ones: a mode change within 1 s, a limit change coalesced over 30 s.
  - The installer maximum is applied in place through `Charger::set_installer_max` (amended in `m1-charge-control`).
- Fail-safe handling of missing, corrupt, newer or invalid records. Lost credentials on a commissioned unit mean "recovery required" (physical erase), never a reopened claim.
- Secrets are never printable or serialisable to clients. The PIN is stored only as an opaque hash record from `m1-api-v1`.
- Factory reset erases in a crash-safe order.
- SNTP: a total codec for the 48-byte packet, reply checks (nonce, mode, stratum, leap alarm), plausibility, and a retry schedule. Accepted samples feed `Charger::set_wall_clock`.

## Capabilities

### New Capabilities
- `config`: persisted settings, versioning and migration, validation, defaults and corruption handling, write semantics and wear, secrets at rest, factory reset.
- `wall-clock`: when the clock counts as set, SNTP reply acceptance, plausibility, and clock status.

### Modified Capabilities
None. `charge-control` (in flight) receives `set_installer_max` and the 0 mA case through amendments to that change.

## Out of scope

- The flash backend (recommended: `sequential-storage` on `nvs`), the SNTP UDP client, the RNG and the Embassy tasks (firmware integration). Their L2/L3 checks are listed in group 6.
- HTTP/WS, sessions, PIN hashing (`m1-api-v1`).
- MQTT, energy, RFID and schedule records; timezones; import of upstream settings; flash encryption; the GPIO0 reset gesture (M4).
- A configurable heartbeat interval (fixed at 30 s in M1).

## Safety impact

This change decides the installer maximum and the user settings the `Charger` starts with.

- A missing or unreadable installer record means 0 mA, which closes the gate "installer configuration invalid" (owner Q1).
- On a commissioned unit, a missing or unreadable user record means mode Off at 6000 mA.
- Record validity uses absolute ranges; the charger bounds user limits to the installer maximum.
- Commissioning and factory reset write and erase in orders whose every prefix is safe.
- Power loss can bring back an older user setting: a limit up to 30 s old, an Off up to 1 s old. That setting is still bounded by every cap. An installer decrease applies even if its write fails.
- Commissioning sets the running and stored user limit to the new maximum.
- L1 now. Backend power cuts, flash stalls and UART loss are L2/L3 (group 6). `safety-reviewer` reviews design and diff.

## Impact

- New `crates/config`, which depends on `evse-core`, `rapi` (`LinkConfig`), `serde` (derive, no_std), `postcard` (no_std, no alloc) and `heapless`.
- `m1-charge-control` amended: D12 `set_installer_max` (task 4.6).
