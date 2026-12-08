# Design

## Context

- See proposal.md (Why). Consumed contracts:
  - `m1-charge-control` D8–D10:
    - `Command { SetMode, SetPermanentLimit, SetTemporaryLimit, ClearTemporaryLimit, Pause, Resume }`;
    - `Accepted { settings_rev }`;
    - `Rejected::{LimitOutOfRange, DurationOutOfRange, ClockNotSet, ModeOff, GateClosed, ControllerDisabled}`;
    - `ChargerState` (`Copy`, `seq`);
    - `Event { seq, at_ms, kind }`, from a 32-entry drop-oldest queue.
  - `m1-config`: validation errors with field and bounds; `PinRecord`; persist-then-apply for installer settings; clock status.
- Runtime is provisionally esp-hal + Embassy: the network on core 0, the `Charger` on core 1. The M0 spike serves HTTP and WS with `picoserve` 0.21 (`spikes/fw-nostd/Cargo.toml`). Whether picoserve's JSON support uses `serde-json-core` is unverified and not relied on.
- Spec §10 lists the endpoint groups. §13.2 asks for authenticated writes, rate-limited auth, a hashed PIN and physical recovery. v1 has no TLS (M6). No legacy API (§21.2).

## Goals / Non-Goals

**Goals:** a contract that the UI and HA can code against from the OpenAPI file alone; handlers with no charging logic; every request path L1-tested without a network stack; bounded memory per request and per client.

**Non-Goals:** the server binding, socket counts and the task layout (firmware integration); HTTPS; diagnostics, OTA, boost, vehicle data and solar endpoints; a user-level login (owner Q1).

## Decisions

### D1. `crates/api`: pure functions between the HTTP server and the domain
- Modules:
  - `guard`: Host, Origin, content type, size;
  - `route`: method + path + body → `Call`;
  - `dto`: wire types;
  - `render`: status + JSON body;
  - `auth`: PIN, sessions, lockout, grant;
  - `ws`: per-client session logic.
- Input is `Request { method, path, host, origin, content_type, authorization, body: &[u8] }`. These are plain values, so the crate depends on no server crate.
- Firmware glue (later change):
  - read the published `ChargerState` for GET;
  - send `Command` to core 1 over a bounded channel with a one-shot reply and render the result;
  - pass installer writes through `config` then rebuild the `Charger`.
- `no_std`, no allocator. Rejected: depending on picoserve types (ties the contract to a server crate and its churn). Rejected: a separate `security` crate (one consumer; spec §15 says split only when real).

### D2. JSON with serde + `serde-json-core`, wire DTOs separate from domain types
- DTOs in `api::dto` derive serde, and `render` converts domain types to them. Charge-control D9 keeps domain types serde-free. A domain refactor cannot change the wire contract unnoticed, because the contract tests (task 3.x) catch it.
- `serde-json-core`: rust-embedded, `no_std`, no allocator, serialises into a caller buffer.
- Buffers: state ≤ 1536 B, event ≤ 256 B, request ≤ 1024 B. A test serialises the worst-case state (every field present, longest strings) and asserts it fits.
- Rejected: hand-written JSON (smaller, but escaping bugs and silent schema drift). Rejected: `serde_json` with alloc (heap churn on a 4 MB target). Rejected: CBOR/postcard on the wire (the browser and HA want JSON).
- Code-size impact is unverified; the integration change measures it against the 4 MB budget (spec §21.6, 25 % headroom).

### D3. Resources
| Method, path | Level | Maps to | Success |
|---|---|---|---|
| GET `/api/v1/state` | user | `ChargerState` + config/clock status | 200 state |
| GET `/api/v1/info` | user | firmware version, build, device id, hostname, `api_version` | 200 |
| POST `/api/v1/commands/mode` `{mode}` | user | `SetMode` | 200 `{settings_rev}` |
| POST `/api/v1/commands/permanent-limit` `{limit_ma}` | user | `SetPermanentLimit` | 200 |
| POST `/api/v1/commands/temporary-limit` `{limit_ma, duration_s}` | user | `SetTemporaryLimit` | 200 |
| POST `/api/v1/commands/clear-temporary-limit` `{}` | user | `ClearTemporaryLimit` | 200 |
| POST `/api/v1/commands/pause` `{}` | user | `Pause` | 200 |
| POST `/api/v1/commands/resume` `{}` | user | `Resume` | 200 |
| GET `/api/v1/events` (WebSocket) | user | D7 | 101 |
| POST `/api/v1/auth/login` `{pin}` | none | D11 | 200 `{token, idle_timeout_s, expires_in_s}` |
| POST `/api/v1/auth/logout` `{}` | installer | revoke the session | 200 |
| POST `/api/v1/auth/pin` `{new_pin, current_pin?}` | none if unclaimed, else installer | D12 | 200 |
| GET `/api/v1/installer/config` | installer | `config` view (secrets as `*_set`) | 200 |
| PUT `/api/v1/installer/config` | installer | `config` stage → persist → apply | 200 `{restart_required}` |
| POST `/api/v1/installer/restart` `{}` | installer | restart after the response | 202 |
| POST `/api/v1/installer/factory-reset` `{confirm: "factory-reset"}` | installer | `config` erase, restart | 202 |

- Commands map 1:1 to `Command`. A POST always carries a JSON object, even `{}`, so every write needs `Content-Type: application/json` (see D9).
- Installer config PUT replaces the whole document. `wifi_psk` absent means keep, `""` means clear, a string means set. Installer values apply at once (`Charger` rebuild); network values apply at restart (`restart_required: true`).

### D4. Errors
Body: `{"error": {"code": "<snake_case>", ...params}}`. There is no human message, so the UI localises FR/EN from the code.

| Cause | Status | Code, params |
|---|---|---|
| `LimitOutOfRange`, `DurationOutOfRange`, config validation | 422 | `limit_out_of_range {min_ma, max_ma}`, `duration_out_of_range {min_s, max_s}`, `invalid_field {field, min, max}` |
| `ClockNotSet`, `ModeOff`, `GateClosed`, `ControllerDisabled` | 409 | `clock_not_set`, `mode_off`, `gate_closed {gates}`, `controller_disabled` |
| malformed JSON, unknown field, wrong type | 400 | `invalid_body` |
| unknown path / wrong method | 404 / 405 | `not_found` / `method_not_allowed` |
| body > 1024 B / not JSON | 413 / 415 | `body_too_large` / `unsupported_media_type` |
| Host or Origin rejected | 403 | `origin_rejected` |
| missing, invalid or expired token | 401 | `unauthorized` |
| wrong PIN / PIN not set / unclaimed-only call | 401 / 409 / 409 | `wrong_pin` / `pin_not_set` / `pin_already_set` |
| lockout or a verification in progress | 429 + `Retry-After` | `locked_out {retry_after_s}` |
| core channel full (not applied) | 503 | `busy` |
| core reply timeout 1000 ms (outcome unknown) | 504 | `outcome_unknown` (re-read state; settings commands are idempotent) |
| storage write failed (nothing applied) | 503 | `storage_error` |
| too many WebSocket clients | 503 | `too_many_clients` |

### D5. JSON conventions and versioning
- snake_case names. Integers in base units with a suffix in the name (`_ma`, `_mv`, `_w`, `_wh`, `_s`, `_ms`, `_ddegc`); no floats. Enums are lowercase strings. Unknown values are `null`.
- Monotonic `at_ms`/`observed_at_ms` are converted to `age_ms` (relative to the response). Wall times are `_unix_s`.
- Requests are strict: unknown fields are refused (`invalid_body`), so a typo like `limit_a` cannot be silently ignored.
- Responses within v1 only grow: new optional fields, new endpoints, new enum values. Clients must ignore unknown fields and treat unknown enum values as "unknown". The OpenAPI file states this.
- `info.api_version` is `1.<minor>`, and the minor grows with each additive change. A breaking change means `/api/v2`. No dual serving is planned until a v2 exists.

### D6. State document
Top-level fields:
- `seq`, `link`, `status { kind, paused_by, fault_state }`, `mode`;
- `limits { permanent_ma, temporary { limit_ma, until_unix_s } | null, installer_max_ma, permitted_ma, binding }`;
- `settings_rev`, `closed_gates [..]`, `requested { kind, current_ma }`;
- `measurements { current_ma, voltage_mv, session_energy_wh, temperature_ddegc, controller_capacity_ma }`, each `{ value, age_ms, stale } | null`;
- `resume_in_ms`, `button_owned`, `events_dropped`;
- `clock { state, last_sync_age_s }`, `installer { pin_set, commissioned }`, `warnings [codes]`.

The field list is finalised in `api/openapi.yaml` (task 1.1). Charger warnings exist only as events today (charge-control D10), so `warnings` carries config and clock warnings until the charger exposes warning levels (follow-up).

### D7. WebSocket `/api/v1/events`
- Messages go from server to client, as JSON text frames:
  - `{"type":"state","seq":N,"resync":bool,"state":{…}}`;
  - `{"type":"event","seq":N,"age_ms":…,"event":{"kind":…}}`.
- **On connect**, a `state` is sent first. After that, a `state` is sent when it changed, at most once per 1000 ms and at least every 30 s (keepalive, and a measurement refresh without telemetry events). Events are sent as the charger emits them.
- A state's `seq` is the last event seq it includes, and clients drop events with `seq ≤` that value. **Gap:** an event whose `seq ≠ last + 1` means events were lost (charger queue overflow). The client relies on the state, and the server sends a fresh state within 1000 ms anyway.
- **Server-side overflow:** each client has a bounded queue of 8 messages. If it fills, or the fan-out reports that the client lagged, the queue is cleared and a `state` with `resync: true` is sent next.
- Client frames: ping/close handled by the server. Text frames are ignored, and a frame > 125 B closes the socket (1009). Origin is checked on the upgrade (D9). There are at most 3 clients; a 4th gets 503 before the upgrade.
- Rejected: state deltas (client merge logic, harder resync). A full state is about 1 KB; at 1 Hz × 3 clients that is negligible. Rejected: commands over WS (two command paths).

### D8. Limits
- Body ≤ 1024 B.
- Path ≤ 64 B, Host ≤ 64 B, Origin ≤ 128 B, Authorization ≤ 80 B. Longer values get 400, or 403 for Host/Origin.
- ≤ 4 concurrent HTTP connections, ≤ 3 WS clients, 5 s request read timeout (firmware).
- No per-client command rate limit. Flash wear is bounded by `m1-config` coalescing, and commands cost microseconds on core 1.

### D9. Cross-origin protection (plain HTTP on a LAN)
- **Host allow-list:** the Host header without its port must be a current IPv4 of the device, `<hostname>` or `<hostname>.local`. Anything else gets 403, which defeats DNS rebinding.
- **Origin:** if present, it must be `http://` + an allowed host (any port). `null` and other origins get 403. This applies to every method and to the WS upgrade, against CSRF and cross-site WebSocket hijacking. An absent Origin (curl, HA) is allowed.
- **Writes require `Content-Type: application/json`**, so a cross-site form or a "simple" fetch cannot send one without a CORS preflight. Nova never sends CORS headers, so preflights fail.
- **Installer auth uses `Authorization: Bearer`**, never a cookie, so browsers never attach it automatically.

### D10. Access levels
- User level (state, info, events, the six commands) is **open on the LAN** (owner Q1, recommended). Installer level needs a session.
- An optional user PIN can be added later as an additive scope on the same bearer mechanism. The HA integration (M3) must already support sending a token.
- Electrical bound whatever the level: installer limits are min-combined with the controller's own maximum, so no API path can exceed what the controller allows.

### D11. Installer PIN and sessions
- **PIN:** 6 to 32 printable ASCII characters (the UI offers digits).
- **Hash:** `PinRecord { alg: 1 = PBKDF2-HMAC-SHA256, iterations, salt: 16 random bytes, hash: 32 bytes }`, with a constant-time compare.
- **Cost (estimate, unverified):** software SHA-256 on Xtensa LX6 runs at about 50–100 cycles/byte, so a 64-byte block takes 13–27 µs at 240 MHz. One iteration is 2 blocks with pre-keyed HMAC states. Starting point 10 000 iterations ≈ 0.27–0.53 s. Task 4.2 measures it (S3 emulator indicative, ESP32 L3) and sets the default so a verification takes 250–500 ms. Iterations are stored per record, so the cost can rise later. The hardware SHA engine is not used: the classic ESP32 one cannot resume an intermediate state (TRM, unverified).
- **Resumable verifier:** `step(max_iterations) -> Option<bool>`. The firmware runs 1000 iterations (≈ 30–50 ms) between yields, so the network core is never blocked for the whole hash.
- Rejected:
  - argon2: memory-hard needs ≥ 64 KiB per verification plus alloc to matter on this RAM budget, and a 6-digit keyspace falls to an offline attack whatever the KDF;
  - plain salted SHA-256: no work factor, and §13.2 asks for a password hash.
- Honest scope: the hash stops trivial reuse of a dumped PIN. Online throttling and physical access to the flash are the real protection.
- **Sessions:**
  - token = 16 bytes from the hardware RNG (passed in by the firmware), hex encoded, compared in constant time;
  - RAM only, at most 2 sessions (a new login evicts the oldest);
  - idle timeout 600 s, absolute 3600 s;
  - a PIN change or factory reset revokes all sessions; a restart loses them.
- **Lockout (global, RAM):**
  - failures 1–4 are free;
  - the 5th failure locks for 30 s, and each further failure doubles the lock up to 900 s;
  - a success resets the counter;
  - while locked, or while a verification runs, requests get 429 without hashing.
  - It is global because IP addresses are a weak identity on a LAN. The cost is that a LAN attacker can lock the installer out for up to 15 min; physical recovery is still available.
- **PIN change:** needs a session plus `current_pin` (which counts toward the lockout), so a sniffed token alone cannot change the PIN.

### D12. First PIN
- While no PIN is set ("unclaimed"):
  - `POST /auth/pin {new_pin}` sets it without a session (trust on first use, owner Q2);
  - every installer route answers 409 `pin_not_set`;
  - the state shows `installer.pin_set: false`, so the UI forces it in first-run.
- Once claimed, `/auth/pin` without a session gets 401.
- Recovery is a physical NVS erase (`m1-config` D8).

### D13. Installer RAPI commands (plan M1 item 10, first bullet)
- `rapi` drops the `installer` feature. `SetCurrentPersistent` and `SetHardwareMax` move to `pub enum InstallerCommand`, whose `encode(seq, &InstallerGrant, now_ms)` refuses an expired grant. `Command` keeps no installer variant.
- `InstallerGrant { expires_ms }` is minted only by `api::auth::Sessions::grant(token, now_ms)` from a live installer session. Rust cannot restrict a constructor to another crate, so a workspace test fails if `InstallerGrant::new` appears anywhere else (rapi's own tests excepted).
- No sender in M1: the link has no installer entry point and there is no HTTP route. The first installer tool change adds `Link::submit_installer`, which re-checks the grant at send time.
- Rejected: keeping the feature until a tool exists (one wrong build flag enables unauthenticated persistent writes). Rejected: deleting the variants (the plan wants the type, and the EmonEVSE v9 migration needs `$SC n M` later).

## Failure modes

| Failure | Behaviour |
|---|---|
| Core 1 busy or channel full | 503 `busy`, command not applied |
| Command reply lost after enqueue | 504 `outcome_unknown`; the client re-reads state; retries are safe (idempotent settings, no-op pause/resume) |
| RAPI link down | commands accepted and applied at resync (charge-control); state shows `link: down` |
| Charger event queue overflow | `seq` gap; clients rely on the next state (≤ 1000 ms) |
| Slow WS client | its queue is cleared, then `state` with `resync: true`; other clients unaffected |
| Nova restart | sessions lost (re-login); WS clients reconnect and get a snapshot |
| Installer PUT and storage failure | 503 `storage_error`; running and stored config unchanged |
| PIN brute force | lockout up to 900 s; no hashing while locked |
| CSRF, DNS rebinding, cross-site WS | 403 by Origin/Host rules; no CORS |
| Hostile bytes (headers, JSON, WS frames) | bounded buffers; total parsing; 400/413; fuzzed |
| Token sniffed on the LAN (no TLS) | valid ≤ 3600 s; cannot change the PIN without `current_pin`; accepted for v1 |
| Clock unset | temporary limit → 409 `clock_not_set` |
| Fresh or unreadable installer config | state shows `commissioned: false` and the closed gate; commands still validated |

## Risks / Trade-offs

- [PIN and token travel in clear on the LAN] → short sessions, `current_pin` for PIN changes; HTTPS is M6. The UI states it.
- [Global lockout lets a LAN attacker lock out the installer] → ≤ 15 min per lock; physical recovery available.
- [Lockout state resets on a Nova restart] → a remote attacker cannot restart Nova without a session; a crash bug could, so the HTTP layer is fuzzed.
- [The Host allow-list blocks custom DNS names and reverse proxies] → IP and mDNS work; an installer "extra host names" setting can be added in a later version.
- [Charger warnings are events only, so a dropped event hides a warning] → follow-up: charge-control exposes active warnings as levels in `ChargerState`.
- [serde code size on the 4 MB image] → measured in integration; hand-written serialisation of the state is the fallback.
- [Token entropy depends on the RNG being a true RNG (on ESP32, radio enabled)] → the firmware seeds after Wi-Fi start; unverified for esp-hal, checked in integration.

## Migration Plan

New API, no prior Nova clients. The `installer` feature removal changes the AGENTS.md command table (task 5.3). Rollback = previous image; clients see 404 on new endpoints.

## Owner questions

- **Q1. User-level access on the LAN.** Recommended: **open** (no login for state and charging commands; Host/Origin protections; installer actions need the PIN). Alternative: an optional user PIN (bearer token for commands and WS).
- **Q2. First installer PIN.** Recommended: **trust on first use while unclaimed**, forced by the first-run UI. Alternative: require physical presence, with a code shown on the LCD; this needs the M4 LCD work and would delay commissioning.
