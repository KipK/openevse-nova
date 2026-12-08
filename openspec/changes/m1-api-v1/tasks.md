# Tasks

Agent routing: `architect` for 1.1 (contract artefact, no code); `senior-dev` for 4.1, 4.3, 4.4, 4.6 and 5.1 (auth, reset flow, installer RAPI path); `esp-firmware-dev` for 4.2 and group 8; `rust-dev` for everything else. Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Tests are named after the spec scenarios (`scenario_<snake_case_name>`). Needs `m1-charge-control` (types; tasks 4.6 `set_installer_max` and 5.3 minimum off time) and `m1-config` groups 2–3.

## 0. Gate before implementation

- [x] 0.1 Send the revised `design.md` (D3, D4, D9–D13, failure modes), both spec deltas, and the `m1-charge-control` D11/D12 amendments to `safety-reviewer` (second pass after the FIX verdict of 2026-12-08); verify a recorded verdict OK, or FIX items folded back and `openspec validate m1-api-v1 --strict` and `openspec validate m1-charge-control --strict` still passing
- [x] 0.2 Record the owner answers to Q1 (user level open on the LAN) and Q2 (trust on first use under the D12 conditions) in `design.md` and plan M1 item 7; verify the plan text matches, and update specs/tasks if an answer differs from the recommended default

- [ ] 0.3 Host-name amendment (owner decision 2026-12-08: DHCP domain and extra host names, design D9, `m1-config` D3): a fresh `architect` design review, then `safety-reviewer` on D9, the failure-mode rows, the `local-api` "Cross-origin requests are refused" and "Installer system resource" deltas, and `m1-config` D3/D5; verify verdict OK (or FIX items folded back) and `openspec validate m1-api-v1 --strict`, `openspec validate m1-config --strict` and `api/check.sh` still pass

## 1. Contract first (no handler code before 1.2 passes)

- [x] 1.1 Write `api/openapi.yaml` (OpenAPI 3.1): every D3 route with request and response schemas, the D4 error envelope and codes per route, the 504 rule "re-read state before retrying, no automatic retry", the D6 state schema, the D7 WebSocket messages with the snapshot-may-lag-an-event rule (documented on `/api/v1/events`), the D5 conventions and versioning rule, the D9 header rules, bearer security on installer routes, and an example per response; verify every spec scenario's request/response pair appears as an example
- [x] 1.2 Add `api/check.sh`, which lints the document (`npx @redocly/cli lint` or `openapi-spec-validator`, pinned) and validates every JSON file in a directory against the schema named in its file name; verify it passes on the 1.1 examples and fails on a deliberately broken one

## 2. Crate scaffold, guard and routing

- [x] 2.1 Create `crates/api` (`#![no_std]`, no `alloc`, `[lints.rust] unsafe_code = "deny"` in its Cargo.toml) with dependencies `evse-core`, `config`, `rapi`, `serde`, `serde-json-core`, `heapless`, `sha2`, `hmac` (no default features); give a one-line justification per dependency (`sha2` and `hmac` are added by 4.1, when first used); verify `cargo build -p api --target riscv32imc-unknown-none-elf`
- [x] 2.2 Implement `guard` (Host allow-list compared case-insensitively without the port, trailing dot refused; Origin rule; exact `application/json` media type with optional `charset=utf-8`; D8 size limits); verify scenarios "CSRF from another site", "DNS rebinding", "Host with a trailing dot", "Non-browser client", "Look-alike media type", "Oversized body", plus Origin `null` and a WS upgrade with a foreign Origin [L1]
- [x] 2.3 Implement `route` with strict request DTOs for every D3 route; verify scenario "Misspelled field", 404/405 cases, and a proptest of arbitrary method/path/header/body bytes for scenario "Arbitrary request" with ≥ 10 000 cases [L1]
- [ ] 2.4 Extend `guard` with the D9 host-name amendment (Origin also with `https://`). `HostPolicy` holds the device IPv4s, the hostname, the extra host names (from the system record at boot) and the DHCP domain; `set_dhcp_domain(Option<&[u8]>)` is total over arbitrary bytes and applies the D9 normalisation and acceptance rules, reusing the `config` LDH name check (`m1-config` task 2.5). Verify scenarios "Name from the router's DHCP domain", "Event stream through the router's name", "DHCP domain changes", "DHCP lease lost", "Public top-level domain from DHCP", "Invalid DHCP domain", "Installer extra host name", "Rebinding through a configured name is still refused for other names", "Origin from an allowed name with a foreign scheme", plus each single label of the D9 list accepted and `box`/`io` refused, and a proptest of arbitrary option-15 bytes (≥ 10 000 cases: no panic, and an accepted domain always yields a name ≤ 64 bytes of lowercase LDH labels) [L1]

## 3. State, commands and contract tests

- [ ] 3.1 Implement command mapping and the D4 render of `Accepted`/`Rejected` (including `too_soon`, 503 `busy`, 504 `outcome_unknown`); verify scenarios "User lowers the limit during a charge", "Mode Off", "Limit above the installer maximum", "Temporary limit without a clock", "Resume with a closed gate", "Resume too soon after a pause", "Charger loop stalled" against a real `Charger` driven by the fake controller [L1]
- [ ] 3.2 Implement the state and info DTOs (D5, D6: `age_ms`, `null`, `resume_in_ms`, `pin_status`); verify scenarios "Requested, effective and measured current", "Never-observed measurement", "Version reported", and that the worst-case state serialises within 1536 bytes [L1]
- [ ] 3.3 Make the test suite write every response body it produces to `target/api-samples/<schema>__<case>.json` and run `api/check.sh` on it; verify scenario "Response matches the contract" with at least one sample per route and per error code [L1]

## 4. Installer authorization and installer resources (spec `api-auth`, `local-api`)

- [ ] 4.1 Implement `PinRecord` creation and the resumable PBKDF2-HMAC-SHA256 verifier (`step(max_iterations)`, pre-keyed HMAC states, constant-time compare); verify the RFC 7914 §11 PBKDF2-HMAC-SHA256 test vectors, scenarios "PIN too short", "Same PIN, different salt", and that chunks of 1, 1000 and all iterations give the same result [L1]
- [ ] 4.2 Time 10 000 iterations and one 1000-iteration step of the verifier in the `spikes/fw-nostd` image on esp32s3 under esp-emu (indicative), and propose the default count for a 250–500 ms target; verify the figures are recorded in design D11 as L2-indicative [L2]
- [ ] 4.3 Implement sessions (128-bit token from injected random bytes, idle 600 s, absolute 3600 s, max 2, logout) and the global lockout shared by login, PIN change and factory reset (5 free, 30 s doubling to 900 s, no hash while locked, one verification at a time); verify scenarios "Idle expiry", "Third login", "Logout", "Fifth wrong PIN", "Escalation", "Concurrent attempts", "User command without a token", "Installer resource without a token" [L1]
- [ ] 4.4 Implement `/auth/pin` (serialised first claim: a pending credentials write counts as claimed; change with a session and `current_pin`, revoking all sessions) and the `pin_not_set` / `pin_already_set` / `recovery_required` answers; verify scenarios "Claim a fresh unit", "Concurrent claims", "Claim attempt on a claimed unit", "Change with a stolen token", "Claim on a unit with lost credentials" [L1]
- [ ] 4.5 Implement `api::installer::Applier` per design D3:
  - one lock per PUT across validate → decide → stage → write result → update `accepted` and `gen`;
  - `accepted = (gen, max, saved)`; "decrease" means below `accepted.max`;
  - a failed write accepts only decreases (`saved = false`);
  - `commission_pending` is cleared only by a confirmed apply;
  - a single `poll_submit` of the latest accepted value, at most one in flight;
  - the retry writer always writes the latest accepted value.
  Build `installer/limits` on it (200 when applied within 1000 ms, else 504 `stored_apply_pending`; 200 `{saved: false}` for an unsaved decrease; commissioning submits `set_installer_max` then `SetPermanentLimit` in one core message), and `installer/system` (one record, keep/clear/set secret, `extra_host_names` validated by `config`, GET with the live `dhcp_domain` from `HostPolicy`, `restart_required`).
  Verify scenarios "Installer lowers the maximum through the API", "Two PUTs with a stalled core", "Commissioning sets the running limit", "Invalid installer value", "Storage failure on an increase", "Storage failure on a decrease", "Failed write above an unsaved decrease", "Unsaved decrease while an older value is in flight", "Wi-Fi password kept", "Extra host names stored", "Loopback extra host name", "Too many extra host names". Add a proptest interleaving PUTs from two sessions, write failures and successes, retries, core stalls and replies, including review cases A (retry superseded), B (unsaved decrease while an older value is in flight), C (failed write above an unsaved decrease) and a 504'd commissioning PUT superseded before the core applies it. Oracle once replies drain: running = latest accepted ≤ stored, and after a commissioning the running permanent limit equals the maximum it carried. Check also that no response or `Debug` output contains a stored secret [L1]
- [ ] 4.6 Implement `api::reset` (confirmation and `current_pin`, `Pause`, wait ≤ 10000 ms for not-charging or link down, then 202 and the `config` erase order) and `installer/restart`; verify scenarios "Unconfirmed factory reset", "Factory reset during a charge", "Pause not confirmed" [L1]

## 5. Installer RAPI commands (`rapi`, design D13)

- [ ] 5.1 Remove the `installer` feature; move `SetCurrentPersistent`, `SetHardwareMax` and `HeartbeatAck` into `InstallerCommand`; add `InstallerGrant` (private field, no `Clone`/`Copy`/`Default`/serde, `pub unsafe fn new`, plus one `#[cfg(test)]` grant helper for rapi's unit tests); `encode` consumes the grant and refuses an expired one; set `[workspace.lints.rust] unsafe_code = "forbid"` in the root `Cargo.toml` with `[lints] workspace = true` in every member except `rapi` and `api`, which declare `unsafe_code = "deny"`; drop the crate-root `forbid` attributes they replace; add `Sessions::grant` (expiry ≤ now + 10000 ms); move the installer-encoding tests from `tests/` into the rapi unit tests; verify scenarios "Expired grant", "Normal commands", "Grant outside a session", and that the `rapi` suite passes [L1]
- [ ] 5.2 Add a workspace test that:
  - checks the `[lints]` tables: every member inherits `forbid` except `rapi` and `api`, which use `deny`, and their other lint entries equal the workspace table minus `unsafe_code`;
  - scans `src/`, `tests/`, `examples/` and `benches/` of every crate for any lint attribute naming `unsafe_code` (`allow`, `expect`, `warn`, also inside `cfg_attr`), allowing exactly the 3 D13 sites;
  - checks that no `.cargo/config*`, CI workflow or build script lowers `unsafe_code` through `RUSTFLAGS`/`rustflags`;
  - forbids naming `InstallerGrant` under `firmware/`.
  Add `compile_fail` checks that `unsafe { InstallerGrant::new(0) }` fails in a rapi example, a rapi integration test and an `api` module outside `auth`. Verify scenario "Grant created elsewhere", and that the test fails when a fourth site, an `expect(unsafe_code)` or a `cfg_attr(…, allow(unsafe_code))` is added [L1]
- [ ] 5.3 Update the `rapi` Cargo comment, the AGENTS.md "installer-only commands" command row, and any `--features installer` use in scripts/CI; verify `grep -rn "features installer" .` (excluding `spikes/` lockfiles and `openspec/changes/archive`) returns nothing

## 6. WebSocket session logic (`api::ws`)

- [ ] 6.1 Implement the per-client session: snapshot first, events with `seq`, a state on change at most 1/1000 ms and at least every 30 s, a queue of 8 cleared on overflow or lag followed by a `resync: true` state, client frames > 125 bytes closing, and the 3-client cap; verify scenarios "Client connects", "Reconnect", "Slow client", "Charger queue overflow", "Fourth client" [L1]

## 7. Cross-cutting verification

- [ ] 7.1 Add `crates/api/tests/end_to_end.rs`: fake controller → `Charger` → API calls and a WS session, with a `config` manager over a map; cover claim → login → commission → user limit → pause/resume flood → mode Off → factory reset → restart; verify no API sequence produces a target above the permitted current or a `$FE` within 60000 ms of a `$FS`, and every body validates with `api/check.sh` [L1]
- [ ] 7.2 Send the `crates/api` and `crates/rapi` diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 8. Firmware-level verification (needs the firmware integration change; L2/L3)

- [ ] 8.1 On a classic ESP32 board, time 10 000 iterations and one 1000-iteration step; verify the default count in design D11 gives 250–500 ms, and that a login during a 16 A charge delays no control frame beyond its period (scenario "Login during a charge") [L3]
- [ ] 8.2 Read 1 MiB from the hardware RNG after Wi-Fi start, as the firmware seeds tokens and salts, and run a standard randomness test battery (e.g. `ent`, or `dieharder` quick); record the result and confirm tokens are drawn only after the radio is up; verify the report is in design D11 [L3]
- [ ] 8.3 Write `tests/l2/api_guard.sh` (curl against the emulated image): foreign Origin, rebinding Host, trailing-dot Host, an extra host name stored then accepted after restart, `<hostname>.<dhcp-domain>` if the emulated network's DHCP server sends option 15 (record whether it does; else this case is L3), look-alike media type, oversized body, 6 wrong PINs → 429 with Retry-After, a WS upgrade with a foreign Origin, a 4th WS client; verify every case returns the D4 status and the script exits 0 [L2]
- [ ] 8.4 In the same L2 setup, flood pause/resume at 10 Hz for 5 min and count `$FE` frames at the relay; verify ≤ 5 `$FE` and that the simulator never saw a resume within 60 s of a sleep [L2]
- [ ] 8.5 With a debug stall hook in the emulated image (core 1 loop paused on demand), send PUT 32000 mA, stall, PUT 16000 mA from a second session, then release; verify with the relay log that `$SC 32 V` is never sent after the 16000 mA PUT was stored, and that `GET /api/v1/installer/limits` and the applied current agree [L2]
- [ ] 8.6 On the owner's home network, read `dhcp_domain` from `GET /api/v1/installer/system` and open the UI by the router's name (`<hostname>.<domain>`); then renew the lease after changing or removing the router's domain; verify the name is accepted, then refused after the change, and that IPv4 and `.local` keep working [L3]

## Workflow follow-up

- Firmware integration change: picoserve binding of `guard`/`route`/`render`; the core-1 channel with a one-shot reply and 1000 ms timeout; re-submission of the stored installer maximum; event fan-out with lag detection; RNG seeding after Wi-Fi start; the restart action; the socket budget (4 HTTP + 3 WS); **DHCP option 15 on the station interface: add 15 to the DHCPv4 parameter request list, read it from each ACK and call `HostPolicy::set_dhcp_domain` on every lease bind/renew/rebind, and `None` on expiry, loss or disconnect** (smoltcp 0.14 has `set_parameter_request_list`, `set_receive_packet_buffer` and `Config.packet`, per docs.rs; whether embassy-net exposes them is unverified, `esp-firmware-dev` to confirm); **a non-open provisioning AP (WPA2, per-unit password that is random or printed on the unit, never derived from the MAC, `device_id` or hostname)**; image size with serde. It unblocks group 8.
- Web UI change (M1 item 8): codes against `api/openapi.yaml`; shows `resume_in_ms` and `too_soon` countdowns; treats any refused first claim (409 `pin_already_set`, or 401 with `pin_status` "claimed") on a unit believed fresh as a possible compromise (USB erase instructions); explains `recovery_required`; warns that commissioning with a vehicle plugged in starts charging after the 60 s resume dwell; shows `saved: false` on an installer decrease; installer system page with the extra host names editor (client-side check of the D9 name rules, a warning that a name the owner does not control lets web pages under it reach the charger) and the live `dhcp_domain`.
- `charge-control` follow-up: expose active warnings as levels in `ChargerState`.
- M3 HA integration: bearer token support; no automatic retry after 504.
- Archive after `m1-config`, 7.2 and the group 8 reports.
