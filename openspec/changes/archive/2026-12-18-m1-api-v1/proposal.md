# Proposal

## Why

The web UI (plan M1 item 8) and the Nova HA integration (M3) need one small, documented local API over the canonical state and the commands of `m1-charge-control`. Installer settings (`m1-config`) need an authorization level before anything exposes them. Nova has no legacy API to keep (spec §21.2), so the contract is designed cleanly: written as OpenAPI first, then implemented (plan M1 item 7).

## What Changes

- `api/openapi.yaml` (OpenAPI 3.1): the v1 contract, written and linted before any handler code.
- New crate `crates/api` (`no_std`, no allocator, host-tested, no network stack):
  - request guard: Host allow-list (device IPv4, hostname, `.local` and installer extra host names; no name from the DHCP lease, owner decision 2026-12-10), Origin check, exact JSON media type, body ≤ 1024 bytes;
  - routing, JSON wire DTOs and error codes;
  - WebSocket session logic: snapshot on connect, `seq`, resync;
  - the factory-reset flow (pause first).
- Resources:
  - `GET /api/v1/state` and `GET /api/v1/info`;
  - six user command endpoints, one per charge-control `Command`;
  - `GET /api/v1/events` (WebSocket);
  - login, logout and PIN endpoints;
  - installer `limits` (applied in place), installer `system` (applied at restart), restart, and factory reset.
- Installer authorization: PIN hashed with PBKDF2-HMAC-SHA256 on the network core only; RAM bearer sessions; a global lockout; a serialised first claim; the `recovery_required` state.
- `rapi`: the `installer` cargo feature is replaced by `InstallerCommand` (including `$SY 165`), which encodes only by consuming an `InstallerGrant`. The grant's constructor is `unsafe`, and the compiler confines it to `api::auth` (plan M1 item 10).
- `m1-charge-control` amendments: a minimum off time (30 s since 2026-12-17, first 60 s) before any resume (D11), `set_installer_max` (D12).

## Capabilities

### New Capabilities
- `local-api`: HTTP resources, command mapping, error codes, state and events, WebSocket behaviour, versioning, limits, cross-origin protection, installer resources.
- `api-auth`: access levels, installer PIN, hashing placement, sessions, lockout, first claim, recovery, installer-only RAPI commands.

### Modified Capabilities
None here. `charge-control` (in flight) is amended inside `m1-charge-control`. `rapi-protocol` "Forbidden commands are not encodable by normal code" still holds and becomes stronger.

## Out of scope

- The HTTP server binding, sockets, Embassy tasks and the provisioning AP (firmware integration). The L2/L3 checks are listed in group 8.
- The UI, TLS/HTTPS (M6), MQTT (M3), diagnostics, OTA upload, the browser clock (`m1-config` Q2), boost, vehicle and solar endpoints, and the legacy OpenEVSE API.

## Safety impact

The API is the main remote path into charging current, mode and installer limits.

- User commands go only through `Charger::command`, so every cap, gate, dwell and minimum off time stays in force. Relay cycling from the open LAN level is bounded in the core to 1 per 30 s.
- The installer maximum is persisted, then applied in place: a decrease is the next control frame once applied, within `RESUBMIT_MS` (1000 ms) plus one loop turn of its verdict (design D3). It never exceeds the controller's own maximum (min-combined).
- No raw RAPI and no installer RAPI sender exist in M1. The grant is compiler-confined.
- A factory reset pauses and waits for confirmation before erasing.
- Unreachable core → 503, nothing applied; 504 means unknown outcome, so read state first and do not auto-retry.
- Verified at L1; L2/L3 in group 8. `safety-reviewer` reviews design and diff.

## Impact

- New `api/openapi.yaml` and `crates/api`. New dependencies: `serde-json-core` (no_std, no alloc), `sha2` and `hmac` (RustCrypto, no_std).
- `crates/rapi`: feature removed; `InstallerCommand` and `InstallerGrant` added. Root `Cargo.toml`: `[workspace.lints.rust] unsafe_code = "forbid"` for all targets; `rapi` and `api` use `deny` with the D13 allow sites.
- Depends on `m1-charge-control` (types, tasks 4.6 and 5.3) and `m1-config`.
