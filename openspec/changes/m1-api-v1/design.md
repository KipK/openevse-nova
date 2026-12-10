# Design

## Context

- See proposal.md (Why). Consumed contracts:
  - `m1-charge-control` D8–D12:
    - `Command { SetMode, SetPermanentLimit, SetTemporaryLimit, ClearTemporaryLimit, Pause, Resume }`;
    - `Accepted { settings_rev }`;
    - `Rejected::{…, TooSoon { retry_after_s }}`;
    - the 60000 ms minimum off time (D11);
    - `set_installer_max` in place (D12);
    - `ChargerState` (`Copy`, `seq`);
    - `Event { seq, at_ms, kind }`, from a 32-entry drop-oldest queue.
  - `m1-config`: one record per resource, validation errors with field and bounds, `PinRecord`, PIN status unclaimed / claimed / recovery required, persist-then-apply, factory-reset erase order, clock status.
- Runtime is provisionally esp-hal + Embassy: the network on core 0, the `Charger` on core 1. The M0 spike serves HTTP and WS with `picoserve` 0.21 (`spikes/fw-nostd/Cargo.toml`); its JSON support is not relied on.
- Spec §10 lists the endpoint groups; §13.2 asks for authenticated writes, rate-limited auth, a hashed PIN and physical recovery. v1 has no TLS (M6). No legacy API (§21.2).
- Safety review 2026-12-08 (verdict FIX): items 6–8 and follow-ups are folded in below.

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
  - `ws`: per-client session;
  - `reset`: the factory-reset flow as a sans-IO state machine.
  - `installer`: the installer-maximum applier (D3), sans-IO.
- Input is `Request { method, path, host, origin, content_type, authorization, body: &[u8] }`. These are plain values, so the crate depends on no server crate.
- Firmware glue (later change):
  - read the published snapshot for GET: core 1 publishes `api::state::Snapshot { state, read_at_ms, installer_max_ma }` from one `now` and `Charger::config()` every `PUBLISH_PERIOD_MS` = 500 ms; the handler renders it at its own serve time (`state_doc(snapshot, now, ctx)`), so `age_ms` and `resume_in_ms` run from the serve time, and a snapshot older than `SNAPSHOT_MAX_AGE_MS` = 1000 ms (2 publish periods: core 1 stalled) is shown with every measurement `stale: true` and status `unknown`, like a down link (D5, D6);
  - send commands and `set_installer_max` to core 1 over a bounded channel with a one-shot reply;
  - run `config` writes.
- `no_std`, no allocator. `unsafe_code = "deny"` for all targets, with one production `allow` (D13). Rejected: depending on picoserve types. Rejected: a separate `security` crate (one consumer).

### D2. JSON with serde + `serde-json-core`, wire DTOs separate from domain types
- DTOs in `api::dto` derive serde, and `render` converts domain types to them. Domain types stay serde-free (charge-control D9). Contract tests (task 3.3) catch drift.
- Buffers: state ≤ 1536 B, event ≤ 320 B (worst case 265 B: a button event with six gates and a 20-digit age), request ≤ 1024 B; a test asserts the worst-case state fits.
- Rejected: hand-written JSON (escaping bugs, schema drift). Rejected: `serde_json` with alloc (heap churn). Rejected: CBOR/postcard (the browser and HA want JSON).
- Code size is unverified; integration measures it against the 4 MB budget (spec §21.6, 25 % headroom). Hand-written serialisation of the state is the fallback.

### D3. Resources
| Method, path | Level | Maps to | Success |
|---|---|---|---|
| GET `/api/v1/state` | user | `ChargerState` + config/clock/PIN status | 200 |
| GET `/api/v1/info` | user | firmware version, build, device id (factory MAC, 12 hex digits), hostname, `api_version` | 200 |
| POST `/api/v1/commands/mode` `{mode}` | user | `SetMode` | 200 `{settings_rev}` |
| POST `/api/v1/commands/permanent-limit` `{limit_ma}` | user | `SetPermanentLimit` | 200 |
| POST `/api/v1/commands/temporary-limit` `{limit_ma, duration_s}` | user | `SetTemporaryLimit` | 200 |
| POST `/api/v1/commands/clear-temporary-limit` `{}` | user | `ClearTemporaryLimit` | 200 |
| POST `/api/v1/commands/pause` `{}` | user | `Pause` | 200 |
| POST `/api/v1/commands/resume` `{}` | user | `Resume` | 200 |
| GET `/api/v1/events` (WebSocket) | user | D7 | 101 |
| POST `/api/v1/auth/login` `{pin}` | none | D11 | 200 `{token, idle_timeout_s, expires_in_s}` |
| POST `/api/v1/auth/logout` `{}` | installer | revoke the session | 200 `{}` |
| POST `/api/v1/auth/pin` `{new_pin, current_pin?}` | none if unclaimed, else installer | D12 | 200 `{}` |
| GET / PUT `/api/v1/installer/limits` `{max_current_ma}` | installer | `installer` record → `set_installer_max` in place | 200 `{max_current_ma, saved, apply_pending}` |
| GET / PUT `/api/v1/installer/system` `{nominal_voltage_mv, hostname, extra_host_names?, wifi_ssid, wifi_psk?, sntp_server}`; GET adds read-only `dhcp_domain` (D9) | installer | `system` record, applied at restart | 200 `{restart_required: true}` |
| POST `/api/v1/installer/restart` `{}` | installer | restart after the response | 202 `{}` |
| POST `/api/v1/installer/factory-reset` `{confirm: "factory-reset", current_pin}` | installer | pause flow, then `config` erase, restart | 202 `{}` |

- Commands map 1:1 to `Command`. A POST always carries a JSON object, even `{}`.
- Review item 7: **one resource = one record = one atomic write.**
  - `limits` is persisted, then applied in place (charge-control D12). A decrease is the next control frame; latches and the dwell are kept. A decrease (defined below) whose write fails is still accepted and applied (`m1-config` D6 exception): the response is 200 `{saved: false}`, and the warning shows in the state.
  - On a fresh unit the first PUT is commissioning (`m1-config` D4). The user record is written first, and the apply message runs `set_installer_max(max)` then `SetPermanentLimit(max)` on core 1 back to back, so the running limit is the new maximum and not 6000 mA. With a vehicle plugged in, charging starts after the 60 s resume dwell; the UI says so.
- **Installer applier** (re-reviews 2 and 3). The goal is that the charger, the stored record and the retry writer always converge on one value. Without the applier, a stale value could be re-applied: PUT 32000 is stored, core 1 stalls, 504; PUT 16000 is stored and applied; the pending 32000 then lands.
  - **Accepted value.** The `m1-config` manager owns the installer verdict (its D6): the accepted maximum (stored, or an unsaved decrease), `saved`, and the decrease comparison. `api::installer::Applier` (sans-IO) holds only:
    - `gen` and the `max_ma` of that generation, taken from the verdict;
    - `commission_pending`;
    - `applied_gen`.
    Every installer PUT runs under one lock, in this order: validate → `stage_installer` (returns a ticket) → wait for the completion carrying that ticket → adopt it, with `gen += 1` when accepted. There is one generation counter, bumped only under this lock. `saved` in responses and in the state is the manager's.
  - **Decrease** means `new < accepted`, the value currently accepted and running, never the stored value; the manager decides it when the write result is known. When the write fails:
    - a decrease is accepted with `saved = false` (`InstallerUnsaved`, 200 `{saved: false}`);
    - anything else is refused (`InstallerRefused`, 503 `storage_error`), and neither the accepted value nor `gen` changes.
    - Example: running 16000 unsaved, stored 32000, PUT 24000 is an increase against 16000, so a failed write refuses it and never raises the running current unstored (case C).
  - **Retry writer.** While `saved = false`, `m1-config` retries the installer write of its accepted value. `stage_installer` replaces a queued retry; one flash writer processes writes in order, so a later PUT supersedes a pending retry.
    - Case A (PUT 16000 fails, then PUT 20000 is stored) ends with 20000 stored and running: the retry of 16000 is either replaced, or written (or failed) before 20000, including when it is already in flight as the PUT is staged.
    - A retry's completion carries no ticket. The applier ignores every ticket-less completion: it never adopts `InstallerStored { ticket: None }` nor `InstallerUnsaved { ticket: None }` (the retried value already runs; its success sets `saved` in the manager).
  - **One verdict** (config safety review, 2026-12-08). The applier does not re-compare the write result against a copy of its own: it adopts the manager's `Completion` whose `InstallerTicket` matches the job its PUT staged. A completion without a ticket is a retry's and is never taken as a PUT's result (repro: a decrease fails, its retry is in flight, a later PUT is staged; the retry's completion arrives first). `InstallerStored` → accepted, saved; `InstallerUnsaved` → accepted, unsaved decrease; `InstallerRefused` → 503 `storage_error`. The wait for the completion has no timeout: every staged job ends with exactly one completion, through the flash writer's result or a report (a factory reset dropping a queued job refuses it). Staging while the previous installer job is pending is refused by the manager (`StageError::Busy`, 503 `busy`); the PUT lock makes that rare, but a handler that went away releases the lock before its verdict, so it is reachable. At boot the applier is seeded from the manager's accepted installer maximum.
  - **Single submit path, a doorbell** (safety and code reviews of 4.5). The message to core 1 carries no value. `poll_submit(now)` rings a doorbell when the accepted generation is not applied, at most once per 1000 ms. On any doorbell core 1 calls `run(apply)`, which under the applier's lock (like `queue::Slots::run`) applies the applier's current (max, `commission_pending`) if it is not applied yet, and does nothing otherwise. So a superseded value never lands, even transiently ("Two PUTs with a stalled core": never 32000), an unsaved decrease never waits behind an older value (case B), and a lost or duplicated doorbell is harmless: the next one, re-rung after 1000 ms, applies the latest value, so nothing can wedge the path. The submit task releases the applier's lock before its send (core 1 spins on that lock in `run`), and is woken when a verdict changes the accepted value and 1000 ms after each ring while an apply is pending. **Bound** (safety review 7.2): an accepted decrease reaches the charger within `RESUBMIT_MS` plus one core-1 loop turn of its verdict, not always on the next frame: a doorbell can be dropped, and under the reset latch a held increase leaves the last ring time set, so the decrease is rung only when `RESUBMIT_MS` has passed since that ring. The PUT answers 200 only once its value runs (else 504 `stored_apply_pending`), so the API never claims an apply that has not happened.
  - **Commissioning flag.** `commission_pending` is set when a PUT's verdict is `InstallerStored { commissioning: true }` (the manager decides commissioning when the write starts) and cleared only by the apply that carries it. Until then every apply carries it, and core 1 runs `set_installer_max(max)` then `SetPermanentLimit(max)` for that apply's max. A commissioning PUT that got 504 and was superseded before core 1 applied it still sets the user limit.
  - **Oracle** (task 4.5 proptest): once replies drain, `running = accepted.max_ma ≤ stored` (equal when saved); every staged ticket gets exactly one verdict and every PUT handler gets an answer, 200 only if its generation ran.
  - The PUT handler waits ≤ 1000 ms after its verdict for its generation to run: 200 if it ran (also when a later PUT was staged meanwhile; the PUT lock ends at the verdict), 504 `stored_apply_pending` on timeout or as soon as a later value supersedes it before it ran. The applier keeps the outcomes of the last 4 PUTs (one per HTTP connection); an older one answers 504. The applier keeps going; at boot the stored value is applied by `Charger::new`.
  - `system` applies at restart. `wifi_psk` absent means keep, `""` means clear, a string means set.
- **Factory reset** (review follow-up), run by `api::reset` as a state machine:
  1. Check `current_pin`; it counts toward the lockout. Refusals: 409, 401, 429, the body (400), then 503 `busy` while another reset holds the latch (nothing counted, no hash).
  2. Take the latch and submit `SetMode(Off)` in one critical section (`Slots::submit_exclusive`; coordinator decision 2026-12-08), a no-op when already Off.
  3. Wait ≤ 10000 ms for the proof of the pause, from a snapshot read after Off was applied: mode Off and either the link down, or the controller asleep (0xFE) in a state reading received after the controller accepted Nova's latest run command, a `$FS`, and at or after Off was applied (`ChargerState::pause_confirmed_at_ms`, safety review of 4.6, S1). A reading from before that answer proves nothing: a `$FE` in flight may be closing the relay, and a "disconnected" or fault reading may predate the `$FS`. While the link is down nothing can be sent, and Nova restarts with a closed gate anyway. A disabled or faulted controller gets no `$FS` from Nova (link "untouchable" states), so its reset ends in 503 `pause_not_confirmed` until the fault clears.
  4. On timeout: 503 `pause_not_confirmed`, nothing erased; mode Off stays set (and is stored like any user change). A 504 on the Off ends the reset the same way.
  5. Otherwise: 202 while the `EraseOrder` is held; dropping it (after the write, or by cancellation) orders the erase. The config owner then calls `factory_reset()`: the manager stores mode Off, then erases in the `m1-config` D8 order; restart once `reset_complete()`.
  - **Latch** (safety review of 4.6, S2), in `api::queue::Slots`, so it does not depend on the task layout: from the latch to the restart (or to the end of a reset that erased nothing) `Slots::submit` refuses with 503 `busy`, and `Slots::run` drops unapplied, with 503 `busy`, any command but the reset's own, even one queued before the latch. Sources that do not queue through `Slots` (MQTT, HA, the front-button resume, any scheduler, the installer PUTs and the installer applier's apply on core 1, which then applies only a decrease of the running maximum and leaves an increase or a commissioning pending) consult `Slots::is_latched()` (or `is_resetting()`) and refuse the same way, so nothing can resume a charge or change settings before the restart. Any error, and a dropped flow, releases the latch; once the erase is accepted it is held until the restart. A stalled reset shows the warning `reset_stalled` (`m1-config` D8).
  - **Restart** answers 503 `busy` only while a reset pauses the charger (bounded by the PIN check plus 11 s). Once the erase is accepted a restart is allowed: every prefix of the erase is safe (`m1-config` D8), and it is the way out of a stalled erase.

### D4. Errors
Body: `{"error": {"code": "<snake_case>", ...params}}`. There is no human message, so the UI localises FR/EN from the code.

| Cause | Status | Code, params |
|---|---|---|
| `LimitOutOfRange`, `DurationOutOfRange`, config validation | 422 | `limit_out_of_range {min_ma, max_ma}`, `duration_out_of_range {min_s, max_s}`, `invalid_field {field, min?, max?}` (value bounds for integers, length bounds for strings, absent when none) |
| `ClockNotSet`, `ModeOff`, `GateClosed`, `ControllerDisabled`, `TooSoon` | 409 | `clock_not_set`, `mode_off`, `gate_closed {gates}`, `controller_disabled`, `too_soon {retry_after_s}` |
| malformed JSON, unknown field, wrong type, unconfirmed reset | 400 | `invalid_body` |
| unknown path / wrong method | 404 / 405 | `not_found` / `method_not_allowed` |
| `/api/v1/events` without a WebSocket upgrade | 426 | `upgrade_required` |
| body > 1024 B / media type not `application/json` | 413 / 415 | `body_too_large` / `unsupported_media_type` |
| Host or Origin rejected | 403 | `origin_rejected` |
| missing, invalid or expired token | 401 + `WWW-Authenticate: Bearer` | `unauthorized` |
| wrong PIN | 401 | `wrong_pin` |
| PIN state conflicts | 409 | `pin_not_set`, `pin_already_set`, `recovery_required` |
| lockout, a verification in progress, or a PIN write pending | 429 + `Retry-After` | `locked_out {retry_after_s}` (1 while a check or write runs) |
| core channel full, a factory reset running, or the previous installer or system write not ended (not applied) | 503 | `busy` |
| command queued, no reply in 1000 ms | 504 | `outcome_unknown` |
| installer maximum stored, core not yet confirmed | 504 | `stored_apply_pending` (the applier keeps submitting the value stored now; superseded values are dropped) |
| storage write failed (nothing applied) | 503 | `storage_error` |
| reset pause not confirmed | 503 | `pause_not_confirmed` |
| too many WebSocket clients | 503 | `too_many_clients` |

- **Precedence** (code review of group 2): 403 (Host, Origin) → 404 → 405 → 413 → 415 → for a user route, body 400/422; for every other route, access control and only then the body 400/422. Access control runs in this order (task 4.4 review): the PIN-state 409 (`recovery_required`; `pin_not_set` on an unclaimed unit, where a pending first claim counts as claimed; `pin_already_set` for a first PIN while a claim is pending), then 401, then 429 (lockout, a verification running, or a PIN write pending). `api::route` enforces it by type: a non-user route returns its body unparsed in a `Pending<T, W>`, readable only with a witness (`Authorized`, `PinGate`, `LoginGate`) that only `api::auth` can mint. `maxLength` counts UTF-8 bytes of the decoded string; raw control characters, lone surrogates and `-0` are 400. `HEAD` and `OPTIONS` are 405.
- **A 504 command is never applied, and never will be** (safety reviews of group 3). Each queued command carries a deadline (submit time + 1000 ms) and a ticket for one of 4 reply slots (a generation counter per slot, so a late reply to one request is never read as another's). The charger loop applies a command only through `Slots::run(queued, now, apply)`, one synchronous critical section from the check to the stored reply: it refuses a command whose deadline has passed or whose handler is gone, so a handler never observes a half-applied command and nothing awaits inside it. The handler holds a `Pending` that frees its slot when dropped, whatever the state, so a cancelled handler (client gone, caller timed out) cannot leak a slot and wedge the path; `Pending::finish` at the timeout returns the real reply if it is there, else withdraws the command and answers 504. After a 504 the state no longer changes because of that command, so re-sending an idempotent or safety command (Off, Pause) is safe; what stays unknown is only whether the command ran before the timeout fired on another path, which is why the code keeps the name `outcome_unknown` and clients still re-read the state. A full channel or no free slot is 503 `busy` (the glue queues with a non-blocking `try_send`). The host-testable part is `api::queue`; the channel, the timeout and the tasks are firmware glue, and its critical-section implementation must be a plain blocking one.
- **After a 504** (review follow-up): retries are not always neutral. A retried `Resume` may hit `too_soon`, a retried `Pause` may undo a resume made meanwhile from elsewhere, and a retried temporary limit restarts its duration. Clients must re-read `/state` before retrying, and the HA integration must not retry automatically. The OpenAPI file states this.

### D5. JSON conventions and versioning
- snake_case names. Integers in base units with a suffix in the name (`_ma`, `_mv`, `_w`, `_wh`, `_s`, `_ms`, `_ddegc`); no floats. Enums are lowercase strings. Unknown values are `null`.
- Monotonic times become `age_ms`; wall times are `_unix_s`. `age_ms` and `resume_in_ms` are relative to the moment the document is served; they come from a snapshot that core 1 read at most 1000 ms earlier, or the document says `unknown` and stale (D1).
- Requests are strict: unknown fields are refused. 400 vs 422: a missing field, a wrong JSON type, an integer outside u32 and a string over its `maxLength` (the fixed DTO buffer) are 400 `invalid_body`; a well-typed value outside its range or format is 422 with the bounds. Responses within v1 only grow: new optional fields, endpoints and enum values. Clients ignore unknown fields and treat unknown enum values as "unknown".
- `info.api_version` is `1.<minor>`. A breaking change means `/api/v2`.

### D6. State document
Top-level fields:
- `seq`, `link`, `status { kind, paused_by, fault_state }`, `mode`; `paused_by` is `external`, `mode_off`, `user_pause`, `gate` (closed gate, or the dwell after it reopened), `min_off_time` (the 60000 ms minimum off time, D11) or `resuming` (resume decided, controller not answered yet);
- `limits { permanent_ma, temporary { limit_ma, until_unix_s } | null, user_limit_ma, installer_max_ma, permitted_ma, binding }` (`user_limit_ma`: the user limit entering the resolver now);
- `settings_rev`, `closed_gates [..]`, `requested { kind, current_ma }` (`current_ma` null for a pause);
- `measurements { current_ma, voltage_mv, session_energy_wh, temperature_ddegc, controller_capacity_ma }`, each `{ value, age_ms, stale } | null`;
- `resume_in_ms` (time left of the dwell or of the minimum off time; null for `mode_off`, `user_pause`, `external`, `resuming` and while a gate is closed), `button_owned`, `events_dropped`;
- `clock { state, last_sync_age_s }`;
- `installer { pin_status: unclaimed|claimed|recovery_required, commissioned }`;
- `warnings [codes]`.

The field list is finalised in `api/openapi.yaml` (task 1.1), including the `warnings` codes: `installer_config_unreadable`, `installer_config_not_saved`, `user_settings_lost`, `settings_not_saved`, `system_config_unreadable`, `extra_host_names_dropped` (`m1-config` D3), `clock_jump` (a step > 60 s since Nova started), `reset_stalled` (`m1-config` D8). The API's sticky `clock_jump` must come from the manager's `jump_count() > 0`, not `jump_warning()`, which clears on the next sample. `warnings` carries config and clock warnings until the charger exposes warning levels (follow-up).

### D7. WebSocket `/api/v1/events`
- Messages go from server to client, as JSON text frames:
  - `{"type":"state","seq":N,"resync":bool,"state":{…}}`;
  - `{"type":"event","seq":N,"age_ms":…,"event":{"kind":…}}`.
- **On connect**, a `state` is sent first. After that, a `state` is sent when it changed (at most once per 1000 ms, at least every 30 s), and events as the charger emits them.
- A state's `seq` is the last event seq it includes; clients drop events with `seq ≤` that value.
- **Gap:** an event with `seq ≠ last + 1` means events were lost. The client relies on the next state, which comes within 1000 ms.
- States are **display snapshots**. Because state and events take different paths, a state with seq N may arrive after event N+1 (review follow-up). Clients replace their view with each state; a stale view lasts at most until the next state.
- **Polling:** the glue polls every session on its own timer (≤ 500 ms, `ws::POLL_PERIOD_MS`) and after each event, independent of core-1 publishes. A stalled core publishes nothing and emits no events, so only that poll turns the stream to `unknown` and stale: at most `read_at + 1000 + 1000 + 500` ms.
- **Rate limit:** the first state of a connection and a `resync` state are not rate-limited; every other state follows the previous one by at least 1000 ms.
- **Slots:** a `Client` guard frees its slot when dropped, on every exit path including a cancelled task, so a leaked slot cannot end in a permanent 503 `too_many_clients`.
- **Server-side overflow:** each client has a queue of 8 messages. On overflow or fan-out lag, the queue is cleared and a `state` with `resync: true` is sent next.
- Client frames: ping/close handled by the server; text frames ignored; a frame > 125 B closes the socket (1009). Origin is checked on the upgrade (D9). At most 3 clients; a 4th gets 503 before the upgrade.
- Rejected: state deltas. Rejected: commands over WS.

### D8. Limits
- Body ≤ 1024 B.
- Path ≤ 64 B, Origin ≤ 128 B. Host: the raw header ≤ 70 B (a 64 B name, `:` and a port of up to 5 digits), and the name after stripping the port ≤ 64 B, so a 64 B allowed name works with any port (design review 2026-12-08). A Host or Origin over its bound is 403.
- The largest valid system PUT (4 extra names of 64 B, worst-case JSON escaping of SSID and PSK) is about 820 B, inside the body bound.
- Authorization ≤ 80 B, checked only on installer and auth routes (over the bound: 401). User routes drop the header unread, whatever its length, so a pause is never refused because of it.
- ≤ 4 concurrent HTTP connections, ≤ 3 WS clients, 5 s request read timeout (firmware).
- Relay cycling is bounded in the core (charge-control D11: no `$FE` within 60000 ms of a `$FS`, any path), not by an API rate limit, because the button and future MQTT would bypass an API rate limit. Flash wear is bounded by `m1-config` D6.

### D9. Cross-origin protection (plain HTTP on a LAN)
- **Host allow-list:** compared case-insensitively, without the port. A trailing dot and anything not in the list get 403 (DNS rebinding). The allowed names are:
  1. a current IPv4 of the device;
  2. `<hostname>` and `<hostname>.local`;
  3. `<hostname>.<dhcp-domain>`, while the current DHCPv4 lease supplies an acceptable domain (below);
  4. the installer's extra host names (below).
  - The same set applies on both interfaces (provisioning AP and station). The DHCP domain comes from the station lease only; in AP-only mode there is none.
  - IPv6 literals (`[…]`) get 403 until Nova supports IPv6; adding the device's IPv6 addresses later is additive.
- **Origin:** if present, it must be `http://` or `https://` + an allowed host (any port). `null` and other origins get 403. This applies to every method and to the WS upgrade (CSRF, cross-site WebSocket hijacking), with the same name set as Host. An absent Origin (curl, HA) is allowed.
  - `https://` is accepted for a TLS-terminating reverse proxy (an extra host name) and for M6 HTTPS. It does not widen the set: a page with that origin must be served under an allowed name, which only the name's owner (or a LAN/DNS attacker, who already has user-level access) can do.
  - **An internet-facing reverse proxy must enforce its own authentication** (safety review 2026-12-08). Without it, anyone on the internet gets user level (pause, mode Off, limits within the caps) and can hold the installer lockout (D11). The contract and the UI say so.
- **Why names are safe to add (threat model).** A rebinding page needs a name that the attacker can make resolve first to their server, then to the device. A name is safe when only the owner's LAN DNS or the owner's own zone answers for it. Every allowed name serves the UI under its own origin, so a page under an unsafe name is same-origin with the UI as opened under that name.
  - **Token storage:** the UI keeps the bearer token in memory only, never in `sessionStorage`, `localStorage`, IndexedDB or a cookie (design and safety reviews 2026-12-08; also D11). `sessionStorage` is shared with same-origin frames and can be copied into windows opened with an opener, so it is not used either. This protects only against a page that **never receives the PIN**.
  - **Residual: a poisoned UI can capture the PIN** (safety review 2026-12-08). Anyone who can ever serve content under an allowed name (a lapsed public extra name, a laptop off the LAN resolving a public name, a hostile network for IPv4 and `.local` over plain HTTP) can plant long-lived HTTP cache entries for `/` and the UI scripts, or open the UI in a window and script it. If the user then types the PIN there, installer access follows. The amendment adds a remote poisoner for publicly controllable names; the plain-HTTP gap for IPv4 and `.local` existed before it. Mitigations: UI responses carry `Content-Security-Policy: frame-ancestors 'none'` (no framing); the login form shows the host when it is a DHCP or extra name; HTTPS (M6) closes the plain-HTTP part. Without those, the worst case is installer access, still under the controller's own maximum (min-combined).
  - **Cache headers, decided:** the UI shell (`/`, `index.html`) is served with `Cache-Control: no-cache` and an `ETag`, hashed assets with a long `max-age`. This keeps updates correct but does **not** bound poisoning: a planted entry carries the attacker's own cache headers, and `Clear-Site-Data` needs a secure context (unverified for plain HTTP). Recovery is clearing the browser's data for that name; the UI help says so.
  - Considered, not adopted: refusing auth and installer routes under DHCP and extra names (only IPv4, `<hostname>`, `<hostname>.local`). It would stop a remote poisoner from using a captured PIN through the poisoned name, but it breaks installer work through a reverse proxy, which the owner wants. Owner question for M6 (TLS), recorded here.
- **DHCP domain** (owner decision 2026-12-08). The firmware reads DHCPv4 option 15 (domain name) from each station ACK and passes the raw DHCP options area of that ACK to the total function `guard::accept_dhcp_domain(hostname, options: &[u8]) -> Option<String<62>>`; it stores the result and lends it to the per-request `HostPolicy`. No shared mutable policy lives in `api`.
  - **Feasibility** (design review 2026-12-08, from crate source): embassy-net 0.9.1 depends on smoltcp 0.13, builds the DHCP socket itself, sets no parameter request list (smoltcp's default asks for options 1, 3, 6 only) and keeps no raw packet (embassy-net `lib.rs` 700–736, 911–918). smoltcp 0.13.1 has `set_parameter_request_list` and `set_receive_packet_buffer`, and with the buffer every ACK raises a configured event. Path: a small embassy-net patch (request list including 15, plus a domain accessor) through `[patch.crates-io]`, offered upstream. ESP-IDF fallback: an lwIP DHCP option hook on the C side, unverified.
  - **Degradation:** if option 15 cannot be read (stack, or a server that does not send it), `dhcp_domain` is null and the router's name gets 403; IPv4, `<hostname>.local` and extra host names still work, and an extra name covers the gap.
  - **Nova must send its hostname in DHCP option 12** (embassy-net feature `dhcpv4-hostname`, or the lwIP equivalent). Otherwise the router registers a default name (`espressif`, a MAC-based one) and `<hostname>.<domain>` never resolves to Nova.
  - **Ambiguous encodings are ignored** (safety review 2026-12-08): if option 15 appears more than once (RFC 3396 split) or option 52 (overload) is present, the domain is ignored, so a parser reading one instance can never see `a.example` out of `a.example.com`. `accept_dhcp_domain` therefore takes the whole options area, not a single option value.
  - Normalisation: trailing NUL bytes are stripped (RFC 2132 asks servers not to send them; some do, unverified), then ASCII is lowercased. No IDNA mapping: A-labels (`xn--…`) pass as LDH, any non-ASCII byte makes the domain invalid. Option 119 (search list) is ignored.
  - Acceptable when: lowercase LDH labels per RFC 1123 (1–63 bytes, alphanumeric at both ends), no empty label (so no leading or trailing dot), last label not all digits, `len(hostname) + 1 + len(domain) ≤ 64` (the D8 Host bound; a longer name could never match), and not `localhost`, `*.localhost`, `local` or `*.local`, nor the loopback aliases `localhost.localdomain`, `localhost4`, `localhost6`, `ip6-localhost`, `ip6-loopback` (the loopback aliases of a stock `/etc/hosts`) or names under them (mDNS: Nova does not announce those names, so only another host could answer for them).
  - **A single-label domain is accepted only if it is one of `lan`, `home`, `internal`, `localdomain`, `corp`.** None is a delegated TLD (IANA root list version 2026120800, checked 2026-12-08); `home` and `corp` are withheld by ICANN for name collision and `internal` is reserved for private use (unverified beyond press). Any other single label (`com`, `box`, `io`, …) is ignored: with it, `<hostname>.<label>` could be a name registered by anyone. Multi-label domains (`fritz.box`, `home.arpa`, `attlocal.net`) are accepted.
  - An invalid or refused domain is ignored as if absent; nothing is logged per request. The domain in force is shown as `dhcp_domain` (or `null`) in `GET /installer/system`, so an installer facing a 403 can add the name by hand.
  - It follows the lease: each DHCPACK (bind, renew, rebind) replaces it; an ACK without a valid option 15, a lease expiry, a new lease without it or a station disconnect clears it. It is never persisted. Open WebSockets are not closed when it changes (rebinding needs a new connection, and the upgrade was checked).
- **Extra host names** (owner decision 2026-12-08): `extra_host_names` in the system record (`m1-config` D3), at most 4, each ≤ 64 bytes, exact match only (no wildcard, no suffix match). Edited by `PUT /installer/system`, shown by `GET`, applied at the next restart like every system field. Validation (422 `invalid_field`, field `extra_host_names`, length bounds 1–64): lowercase LDH labels as above, single-label names allowed (dotless names cannot be registered publicly), last label not all digits (no IPv4 literals), not `localhost`/`*.localhost` nor the loopback aliases of a stock `/etc/hosts` (`localhost.localdomain`, `localhost4`, `localhost6`, `ip6-localhost`, `ip6-loopback`) or names under them (a dev server on the user's PC would otherwise pass the Origin check), not `local` or `*.local` (`<hostname>.local` is already allowed; any other `.local` name would be answered by another host). An extra name is a deliberate installer act: a name the owner does not control is a rebinding vector they chose, which the UI says.
- **Rejected for the DHCP domain:**
  - accept any syntactically valid domain: a misconfigured server handing out `com` makes `<hostname>.com` a public name (a rogue server already means a LAN attacker, but a misconfigured legitimate one does not);
  - embed the IANA TLD list or the Public Suffix List: 10 KiB to 200 KiB of flash, stale after each ICANN round, and still no better for `co.uk`-style suffixes than the rule above;
  - an installer switch to disable it: adds a field and UI that nobody flips without first diagnosing the risk; it can be added later as an additive field.
- `HostPolicy<'a>` (in `guard`) stays a borrowed per-request view: the IPv4 set, the hostname, `dhcp_domain: Option<&str>` and the extra names, all owned by the firmware's network task (about 400 bytes of RAM, core 0 only). The LDH name check is one function in `config` (it validates stored extra names), reused by `guard` for the DHCP domain.
- **Writes need the exact media type `application/json`:** case-insensitive, with an optional `charset=utf-8` parameter and nothing else. This forces a CORS preflight, and Nova sends no CORS headers.
- **Installer auth uses `Authorization: Bearer`**, never a cookie. The UI holds the token in memory only (see the threat model above).
- **UI responses carry `Content-Security-Policy: frame-ancestors 'none'`** (firmware, which serves the UI); API responses need nothing more, since they carry no CORS headers.

### D10. Access levels
- User level (state, info, events, the six commands) is **open on the LAN** (owner Q1). The reviewer finds this safe only with the minimum off time (charge-control D11), which is now part of this design. Installer level needs a session.
- An optional user PIN can be added later as an additive scope on the same bearer mechanism. The M3 HA integration must support sending a token.
- Electrical bound whatever the level: installer limits are min-combined with the controller's own maximum.

### D11. Installer PIN and sessions
- **PIN:** 6 to 32 printable ASCII characters.
- **Hash:** `PinRecord { alg: 1 = PBKDF2-HMAC-SHA256, iterations, salt: 16 random bytes, hash: 32 bytes }`, with a constant-time compare.
- **Cost:** estimate, then L2-indicative measurement (task 4.2); the L3 figure (task 8.1) is still open.
  - Estimate: software SHA-256 on Xtensa LX6 at 50–100 cycles/byte, so a 64-byte block takes 13–27 µs at 240 MHz. One iteration is 2 blocks with pre-keyed HMAC states: 10 000 iterations ≈ 0.27–0.53 s.
  - Measured under esp-emu 1.5.0 with `spikes/fw-nostd` built with `--features pin-bench` (`src/pin_bench.rs`, off by default). The bench runs `api::pin::PinVerifier` at boot, before Wi-Fi and the services start, and times one `step(n)` call with the esp-hal system timer (`Instant`), 3 runs after a warm-up, prints `PINBENCH` lines over the console UART.

    | Target (esp-emu) | Iterations in one `step` | Measured | Level | Date |
    |---|---|---|---|---|
    | esp32s3 | 10 000 | 503.995 ms (4 runs: 503 995–503 996 µs) | L2-indicative | 2026-12-09 |
    | esp32s3 | 1000 (a step of a 10 000 record) | 50.405 ms | L2-indicative | 2026-12-09 |
    | esp32 (classic) | 10 000 | 502.620 ms (4 runs: 502 619–502 621 µs) | L2-indicative | 2026-12-09 |
    | esp32 (classic) | 1000 (a step of a 10 000 record) | 50.267 ms | L2-indicative | 2026-12-09 |

  - That is about 50.3–50.4 µs per iteration, about 12 100 cycles at 240 MHz (the clock is the one esp-hal sets, not read back from the emulator), so about 94 cycles/byte: inside the 50–100 estimate, near its top.
  - What the figures are good for: esp-emu is not cycle-accurate. Its timer is deterministic (runs agree to ±2 µs) and looks driven by executed instructions, so it counts the work of the compiled code, but it models no flash-cache misses, bus contention, Wi-Fi interrupts or the second core. Use them for the order of magnitude and for comparing builds, not as a hardware figure. A real chip is expected to be at or above them, not below. The classic ESP32 run is the same image logic with a different UART map (the bench image logs on UART0, because esp-emu maps only UART0 to its console), and it is not hardware either.
  - **Proposed default: 5000 iterations**, ≈ 252 ms at the measured cost. A hardware cost up to 2× the emulated one still lands at ≈ 500 ms, so 5000 covers the 250–500 ms target if the chip is 1.0–2.0× the emulator. 10 000 would already be 504 ms in the emulator, over the target before any hardware overhead. Task 8.1 confirms or moves the number on a real board; iterations are stored per record, so the cost can change later without a migration.
  - One 1000-iteration step is ≈ 50 ms in the emulator. A step is a blocking call of the core 0 task, so no other core 0 task runs for that time; core 1 (control loop) is unaffected. Whether 50 ms is acceptable for the network tasks (Wi-Fi, TCP keepalive) is for 8.1 to check; if not, lower `STEP_ITERATIONS` (the verifier takes any step size).
  - The hardware SHA engine is not used: the classic ESP32 one cannot resume an intermediate state (TRM, unverified).
- **Where it runs:** `step(max_iterations) -> Option<bool>` runs only on core 0, 1000 iterations per step with a yield in between. No lock shared with core 1 is held during a step, so the control loop never waits on a hash.
- Rejected:
  - argon2: needs ≥ 64 KiB per verification plus alloc, and a 6-digit keyspace falls to an offline attack whatever the KDF;
  - plain salted SHA-256: no work factor.
- The hash stops trivial reuse of a dumped PIN. Throttling and physical access to the flash are the real protection.
- **Sessions:**
  - token = 16 bytes from the hardware RNG (passed in by the firmware), hex, compared in constant time;
  - RAM only, at most 2 (a new login evicts the oldest);
  - idle 600 s, absolute 3600 s;
  - a PIN change or factory reset revokes all sessions; a restart loses them;
  - the UI keeps the token in memory only, never in `sessionStorage`, `localStorage`, IndexedDB or a cookie: every allowed host name is an origin of the UI, so origin-scoped storage would be readable by a page under a residual name (D9).
- **Lockout (global, RAM):**
  - failures 1–4 are free;
  - the 5th failure locks for 30 s, and each further failure doubles the lock up to 900 s;
  - a success resets the counter;
  - while locked, while a verification runs, or while a PIN write (first claim or change) is pending, requests get 429 without hashing. Refusing PIN checks during a write is what keeps a login from opening a session with a PIN being replaced.
  - **Lease:** a verification holds the slot for at most 10 s from `begin`. A later request that finds the slot older than that takes it over and counts it as one failure, so a client that disconnects mid-hash neither escapes the count nor blocks PIN operations; the taken-over verification can no longer reset the count or open a session. A taken-over verification stops hashing at its next step, so takeovers never stack hashes. The PIN iteration count is capped at 100 000 (`m1-config`): at 27–53 µs per iteration on a classic ESP32 a count above about 190 000 cannot finish inside the lease. Task 4.2 (L2-indicative, about 50.4 µs per iteration): the proposed default of 5000 takes about 0.25 s, 1/40 of the lease. The 100 000 cap takes about 5.0 s, half the lease, so a hardware cost 2× the emulated one would put a record at the cap right at the lease; the cap is therefore bounded, not comfortably under it. Task 8.1 re-checks this on hardware, and the cap should drop to 50 000 if the board is slower than 1.5× the emulator figure.
  - Every verdict is counted by construction: the verification owns the attempt, and only its final step records the failure or the success (which alone yields the `PinMatched` witness that `login` requires).
  - Documented limits:
    - a LAN attacker sending one wrong PIN every 900 s keeps the installer locked out indefinitely, and physical recovery is then the only way in;
    - the lockout can also be held from the web: a page under a residual name (D9), or anyone behind an unauthenticated internet-facing reverse proxy, can send wrong PINs;
    - a poisoned UI under any allowed name over plain HTTP can capture the PIN typed into it (D9 residual); installer access then follows, still bounded by the controller's own maximum. HTTPS (M6) and the host shown on the login form are the mitigations;
    - a Nova restart, including a power cycle, clears the counter. A remote attacker cannot restart Nova without a session; a power cycle needs physical access, which already allows recovery.
- **PIN change and factory reset** need a session plus `current_pin`, which counts toward the lockout. A PIN that cannot be valid (wrong length or characters, ≤ 32 bytes) is a wrong PIN and counts; one over 32 bytes is 400 and does not. On a PIN change the body is checked before `current_pin`: a missing `current_pin` is 400, then an invalid `new_pin` is 422; both release the lockout attempt without checking `current_pin`, so nothing is counted and nothing is learnt about the current PIN.
- **PIN status `recovery_required`** (`m1-config` D4): login and `/auth/pin` answer 409 `recovery_required`, and the UI explains the USB erase.

### D12. First PIN
- While unclaimed:
  - `POST /auth/pin {new_pin}` sets the first PIN without a session (trust on first use, owner Q2); `current_pin` is ignored. Once claimed, the session check comes first: without a session the answer is 401 whatever the body; only an authenticated change without `current_pin` is 400;
  - installer routes answer 409 `pin_not_set`.
- **The claim is serialised:** from the moment a first-PIN request is accepted for writing, the unit counts as claimed. A concurrent or later claim gets 409 `pin_already_set`. If the write fails, the claim is released and the request gets 503.
- Once claimed, `/auth/pin` without a session gets 401.
- Conditions from the safety review for Q2:
  - lost credentials never reopen the claim (`m1-config` D4, recovery required);
  - the provisioning AP is not open (WPA2 with a per-unit password, defined in the firmware integration change). The password is random (stored, or printed on the unit) and never derived from the MAC, `device_id` or hostname, which are public;
    - **Superseded by owner answer Q1 of `m1-firmware-integration` (2026-12-09):** the AP is WPA2 with the default password `openevse`, changeable by the installer. A bystander in radio range during first setup can therefore claim first; the third condition (UI warning on a refused first claim) and a USB erase remain the answer, and the LCD claim code (M4) closes it. While the default is in force, anything sent over the AP (claim PIN, login token, home Wi-Fi passphrase, a new AP password) is also readable and alterable (evil twin) by anyone in range, as upstream, and a captured PIN or home passphrase gives installer access later. Residuals and rule in `m1-firmware-integration` design D10; safety re-review there (task 0.4);
  - the first-run UI treats any refused first claim (409 `pin_already_set`, or 401 with `pin_status` "claimed") on a unit the user believes fresh as a possible compromise and tells the user to erase the unit over USB.

### D13. Installer RAPI commands (plan M1 item 10; review item 8)
- `rapi` drops the `installer` feature. `InstallerCommand { SetCurrentPersistent(u8), SetHardwareMax(u8), HeartbeatAck }` holds every command that must not run unauthenticated.
  - `$SY 165` moves here: it restores the EEPROM maximum until the next `$SC`. The `rapi-protocol` requirement still holds (it stays encodable), and the link never needs it (link D7).
  - `Command` keeps no installer variant in any build.
- `InstallerGrant`:
  - a private field `expires_ms`;
  - no `Clone`, `Copy`, `Default` or serde, and no public field, so it cannot be copied or built from a struct literal;
  - its only constructor is `pub unsafe fn new(expires_ms)`, whose safety contract is "the caller has verified a live installer session";
  - `encode(self, seq, grant: InstallerGrant, now_ms)` consumes the grant by value and refuses it when expired. It is `pub(crate)`: only `rapi` encodes installer commands (safety review of 5.1, S2).
  - An encoded `Frame` is `Clone` and would outlive its grant. So the future `Link::submit_installer` takes `(InstallerCommand, InstallerGrant)` and encodes at send time; it never accepts a pre-encoded `Frame`.
- **Compiler enforcement**, for **all targets** (lib, tests, examples, benches; re-review item 9: a crate-root attribute does not cover `tests/` and `examples/`, which are separate crates):
  - the root `Cargo.toml` sets `[workspace.lints.rust] unsafe_code = "forbid"`, and every member crate inherits it with `[lints] workspace = true`;
  - except `rapi` and `api`: Cargo cannot override an inherited lint, so they declare `[lints.rust] unsafe_code = "deny"` themselves. That still applies to all their targets;
  - exactly 3 `#[allow(unsafe_code)]` sites exist in the workspace:
    1. `InstallerGrant::new` in `rapi/src`;
    2. `Sessions::grant` in `api/src/auth`;
    3. a `#[cfg(test)]` grant helper in `rapi/src` for rapi's own unit tests of installer encoding. It is invisible to integration tests and examples.
  - Any other construction needs `unsafe` and fails to compile in every target. `unsafe { InstallerGrant::new(..) }` in `crates/rapi/examples/link_host.rs` is a deny error.
  - Cargo `[lints]` do not reach doctests, so each member's `lib.rs` also carries `#![doc(test(attr(<level>(unsafe_code))))]` at its own level.
  - A workspace test (`crates/rapi/tests/unsafe_policy.rs`) checks the `[lints]` tables. Every line of every member `.rs` file that names `unsafe_code` (code, comments, attributes, macros) must be one of an exact allowlist of (file, previous line, line, next line): the 3 sites above and the per-member doctest line, counted with multiplicity; any other mention fails, prose included. It checks that no `.cargo/config*`, CI workflow, build script or shell script in the repository names `unsafe_code` or `--cap-lints`. Crates outside the host workspace that depend on `rapi` or `api` (found by parsing every `Cargo.toml`: the spikes today, `firmware/` later) and every file of `firmware/` are scanned and must not name `InstallerGrant`; a crate found but not scanned fails. Those crates may use `unsafe` (HAL, FFI), so beyond that name check they are protected by review only (safety review of 5.1, S1). Probe builds of a copy of the workspace prove that `unsafe { InstallerGrant::new(0) }` fails in a rapi example, a rapi integration test and an `api` module outside `auth`.
  - `rapi` and `api` do not inherit any other `[workspace.lints]` entry, because Cargo inherits all or nothing. Any future workspace lint policy (clippy or rustc) must be copied into both, and the same test compares their `[lints]` tables with the workspace table minus `unsafe_code`.
- `Sessions::grant(token, now_ms)` mints a grant only for a live session, with an expiry ≤ now + 10000 ms. A revocation therefore takes effect within 10 s at worst.
- No sender in M1: the link has no installer entry point and there is no HTTP route. The first installer-tool change adds `Link::submit_installer`, which re-checks expiry at send time. That change must be re-reviewed against every residual that grants installer access (D9 poisoned UI; `m1-firmware-integration` D10 (a) and (c)), since their "bounded by the controller's own maximum" no longer holds once installer RAPI writes exist (e.g. require the LCD claim code or an explicit confirmation before `SetHardwareMax`): a hostile installer could write controller EEPROM (persistent `$SC n`, write-once `$SC n M`) that a Nova USB erase does not undo.
- Rejected: keeping the feature (one wrong flag enables unauthenticated persistent writes). Rejected: a grep-only check (bypassable with `use … as`). Rejected: deleting `$SY 165` (the `rapi-protocol` spec requires the encoding).

## Failure modes

| Failure | Behaviour |
|---|---|
| Core 1 busy or channel full | 503 `busy`, not applied |
| Charger loop stalled or reply lost after enqueue | 504 `outcome_unknown`; the queued command is dropped unapplied once its 1000 ms deadline passes or the handler gave up; re-read state before any retry; no automatic retry in HA |
| Installer maximum stored, apply not confirmed | 504 `stored_apply_pending`; the applier submits only the value stored now, one at a time, so a newer PUT is never overtaken; a restart applies it from storage |
| Two installer PUTs race (two sessions, stalled core) | PUTs serialised by the lock; the applier converges on the latest accepted value |
| Installer decrease (below the accepted value), flash write fails | accepted unsaved and applied through the applier, 200 `{saved: false}`; the retry writes the latest accepted value and is superseded by any later PUT |
| RAPI link down | commands accepted and applied at resync (charge-control); `link: down` shown |
| Pause/resume or Off/Normal flood from the LAN | core minimum off time: ≤ 1 relay cycle per 60 s; `too_soon` |
| Charger event queue overflow | `seq` gap; next state within 1000 ms |
| Slow WS client | queue cleared, `resync: true` state; others unaffected |
| Nova restart | sessions and lockout lost; WS clients get a snapshot |
| Storage failure on an installer or system PUT | 503 `storage_error`; running and stored config unchanged |
| Factory reset while charging | pause confirmed (or link down) before erasing; else 503 `pause_not_confirmed` |
| PIN brute force | lockout up to 900 s, no hashing while locked |
| Concurrent first-PIN claims | serialised; the second gets 409 `pin_already_set` |
| Lost credentials on a commissioned unit | `recovery_required`; no claim, no login |
| CSRF, DNS rebinding, cross-site WS | 403; no CORS |
| DHCP lease lost, renewed with another domain, or domain invalid | allowed names follow the lease; the old `<hostname>.<domain>` gets 403; IPv4, `<hostname>.local` and extra names still work |
| DHCP server hands out a public single-label domain (`com`) | ignored; `<hostname>.com` gets 403 |
| DHCP server hands out a multi-label public suffix (`co.uk`) | accepted (residual risk, D9): user-level access from a web page if the hostname is guessed and the browser resolves it publicly |
| Hostile bytes | bounded buffers, total parsing, 400/413; fuzzed |
| Token sniffed on the LAN (no TLS) | valid ≤ 3600 s; cannot change the PIN or factory-reset without `current_pin` |
| Clock unset | temporary limit → 409 `clock_not_set` |

## Risks / Trade-offs

- [PIN and token travel in clear on the LAN] → short sessions; `current_pin` for the PIN and factory reset; HTTPS is M6; the UI says so.
- [The global lockout can be held indefinitely by a LAN attacker] → documented; physical recovery; visible in the state.
- [The Host allow-list blocks custom DNS names and reverse proxies] → router names via the DHCP domain, anything else via up to 4 extra host names (D9).
- [A multi-label public suffix from DHCP, or an extra name the owner does not control, is a rebinding vector] → user level (D10) from a page that never gets the PIN; installer access if the user types the PIN into a poisoned UI (D9 residual); `frame-ancestors 'none'`, host shown at login, HTTPS in M6.
- [A rogue DHCP server can set option 15 to its own zone with a long lease] → accepted: the name stays allowed until a rebind to another server (at the rogue lease's T2) or the lease's expiry; the effect is user level and needs a browser on the LAN.
- [Reading option 15 needs an embassy-net patch (D9 feasibility)] → if it slips, `dhcp_domain` stays null and extra host names cover the router's name.
- [A router domain change makes a saved name answer 403] → HA (M3) should use `<hostname>.local`, the IP or an extra host name, not `<hostname>.<dhcp-domain>`.
- [Charger warnings are events only] → charge-control follow-up: warning levels in `ChargerState`.
- [serde code size] → measured in integration; fallback is hand-written state serialisation.
- [Token and salt entropy depend on a true RNG (on ESP32, radio enabled)] → task 8.2 (L3).
- [A 60 s wait after a mistaken pause] → visible countdown (`resume_in_ms`); the safety review requires it.

## Migration Plan

New API, no prior Nova clients. The removal of the `installer` feature changes the AGENTS.md command table (task 5.3). Rollback = the previous image.

## Owner questions

**Owner answers (2026-12-08):** Q1 = recommended (user level open on the LAN); an optional user PIN may come later. Q2 = recommended (trust on first use under the D12 conditions); the LCD-displayed claim code is kept as a later option (M4, LCD).

**Owner decision (2026-12-08), Host names:** the router's name for the charger was refused with 403. Approved: accept `<hostname>.<dhcp-domain>` from the DHCPv4 lease (option 15), and up to 4 installer-configured extra host names in the system record. Details, the single-label rule and the rejected alternatives are in D9.

- **Q1. User-level access on the LAN.** Recommended: **open** (no login for state and charging commands; Host/Origin protections; installer actions need the PIN). Safety review: safe given the minimum off time (charge-control D11). Alternative: an optional user PIN.
- **Q2. First installer PIN.** Recommended: **trust on first use while unclaimed**, forced by the first-run UI, under the three conditions of D12 (no reopened claim, a WPA2 provisioning AP, the UI warning on `pin_already_set`). Alternative: a code on the LCD (needs M4).
