# Proposal

## Why

The web UI (plan M1 item 8) and the Nova HA integration (M3) need one small, documented local API over the canonical state and the commands of `m1-charge-control`. Installer settings (`m1-config`) need an authorization level before anything exposes them. Nova has no legacy API to keep (spec §21.2), so the contract can be designed cleanly: written as OpenAPI first, then implemented (plan M1 item 7).

## What Changes

- `api/openapi.yaml` (OpenAPI 3.1): the v1 contract, written and linted before any handler code.
- New crate `crates/api` (`no_std`, no allocator, host-tested), with no network stack:
  - request guard: Host allow-list, Origin check, JSON content type, body ≤ 1024 bytes;
  - routing to typed calls, JSON wire DTOs, error envelope;
  - WebSocket session logic: snapshot on connect, `seq`, resync after a gap.
- Resources:
  - `GET /api/v1/state` and `GET /api/v1/info`;
  - six user command endpoints, one per charge-control `Command`;
  - `GET /api/v1/events` (WebSocket);
  - login, logout and PIN endpoints;
  - installer endpoints: config read and replace, restart, factory reset.
- Installer authorization: PIN hashed with PBKDF2-HMAC-SHA256; RAM sessions with bearer tokens; a global lockout with exponential backoff.
- `rapi`: the `installer` cargo feature is replaced by an `InstallerCommand` type that encodes only with an `InstallerGrant` minted by the auth module. M1 has no sender for it (plan M1 item 10).

## Capabilities

### New Capabilities
- `local-api`: HTTP resources, command mapping, error codes, state and events contract, WebSocket behaviour, versioning, limits, cross-origin protection.
- `api-auth`: access levels, installer PIN, sessions, lockout, first PIN, and installer-only RAPI commands.

### Modified Capabilities
None. The `rapi-protocol` requirement "Forbidden commands are not encodable by normal code" still holds and becomes stronger.

## Out of scope

- Binding to an HTTP server, sockets and the Embassy tasks (firmware integration change).
- The UI (M1 item 8), TLS/HTTPS (M6), MQTT (M3), diagnostics, OTA upload, and the browser clock (owner Q2 of `m1-config`).
- Boost, vehicle data and solar endpoints, which arrive with their domain changes.
- The legacy OpenEVSE API.

## Safety impact

The API is the main remote path into charging current, mode and installer limits.

- User commands go only through `Charger::command`: handlers hold no charging logic, so every cap and gate stays in force.
- Installer maximum changes go through `m1-config` validation, persist-then-apply and a `Charger` rebuild. They can never exceed the controller's own maximum, because the resolver applies the minimum of all caps.
- No raw RAPI and no installer RAPI path exist in M1.
- Failure behaviour: an unreachable core returns 503 and applies nothing; a lost response leaves the client free to retry, because settings commands are idempotent.
- Threats: CSRF, DNS rebinding and cross-site WebSocket reads are blocked by Host and Origin checks; PIN guessing is throttled.
- Verified at L1; L2 lands with the firmware integration. `safety-reviewer` reviews design and diff.

## Impact

- New `api/openapi.yaml`, new `crates/api`. New dependencies:
  - `serde-json-core` (no_std, no alloc, rust-embedded);
  - `sha2` and `hmac` (RustCrypto, no_std).
- `crates/rapi`: the feature is removed. `InstallerCommand` and `InstallerGrant` are added.
- Depends on the `m1-charge-control` types and on `m1-config` (validation, `PinRecord`).
