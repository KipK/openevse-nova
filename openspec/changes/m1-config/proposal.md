# Proposal

## Why

`m1-charge-control` builds a `Charger` from a `ChargerConfig` and `UserSettings`, but nothing stores them: every Nova restart would lose the mode, the limits and the installer maximum. Temporary limits are refused without a wall clock (owner decision Q2), and nothing provides one. Plan M1 item 6 and the API change (`m1-api-v1`) need a versioned, validated, power-loss-safe configuration and a trusted time source first.

## What Changes

- New crate `crates/config` (`no_std`, no allocator, host-tested): four versioned records (user settings, installer, network, credentials) with an integrity check, defaults, validation and migration.
- A sans-IO configuration manager: the firmware hands it the stored bytes at boot and performs the writes it asks for. User settings are persisted from `ChargerState` when `settings_rev` changes, coalesced to one write per second.
- Safe behaviour when a record is missing, corrupt, from a newer firmware, or invalid. A corrupt installer or user record never raises the current or re-enables charging.
- Secrets (Wi-Fi PSK, later the MQTT password) are never printable or serialisable to clients. The PIN is stored only as an opaque hash record from `m1-api-v1`.
- Factory reset: erase every record, then restart.
- SNTP: a total codec for the 48-byte SNTP packet, reply checks (nonce, mode, stratum, leap alarm) and clock plausibility. When a sample is accepted, the firmware calls `Charger::set_wall_clock`.

## Capabilities

### New Capabilities
- `config`: persisted settings, record versioning and migration, validation (installer bounds user), defaults and corruption handling, write semantics, secrets at rest, factory reset.
- `wall-clock`: when the wall clock counts as set, SNTP reply acceptance, plausibility, and the clock status exposed to clients.

### Modified Capabilities
None. `charge-control` (in flight) already defines `set_wall_clock`, restored-limit clamping and `settings_rev`. This change only feeds them.

## Out of scope

- The flash backend (recommended: `sequential-storage` on the `nvs` partition), the SNTP UDP client, the RNG and the Embassy tasks. These belong to the firmware integration change.
- HTTP/WS, sessions, PIN hashing and verification (`m1-api-v1`).
- MQTT, energy, RFID and schedule records: each later change adds its own record under the same rules.
- Timezones (no schedules in M1; clients render UTC in local time), import of upstream settings, flash encryption, and the GPIO0 reset gesture (M4).

## Safety impact

This change decides the installer maximum and the user settings the `Charger` starts with.

- An installer record that is missing or unreadable yields an installer maximum of 0 mA. That closes the existing gate "installer configuration invalid", so nothing charges until commissioning (owner Q1).
- An unreadable user record yields mode Off with 6000 mA, never the installer maximum.
- Installer values are range-checked on read and on write. User limits are bounded by the installer maximum and clamped by the charger.
- A user write that fails or is lost to power loss can bring back an older user setting. That setting is still bounded by every cap.
- Verified at L1. Power-cut behaviour of the backend is L2/L3 in the integration change. `safety-reviewer` reviews the design and the diff.

## Impact

- New `crates/config`, which depends on `evse-core` (boundary types), `rapi` (`LinkConfig`), `serde` (derive, no_std), `postcard` (no_std, no alloc, stable wire format) and `heapless`.
- Implementation needs the `m1-charge-control` boundary types (its task 2.1) to exist first.
