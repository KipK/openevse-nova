# Tasks

Agent routing: `architect` for 1.1 (contract artefact, no code); `senior-dev` for 4.1, 4.3 and 5.1 (auth and installer RAPI path); `esp-firmware-dev` for 4.2; `rust-dev` for everything else. Every code task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Tests are named after the spec scenarios (`scenario_<snake_case_name>`). Needs the `m1-charge-control` boundary types (its task 2.1) and `m1-config` groups 2–3.

## 0. Gate before implementation

- [ ] 0.1 Send `design.md` (D3, D4, D9–D13, failure modes) and both spec deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back and `openspec validate m1-api-v1 --strict` still passing
- [ ] 0.2 Record the owner answers to Q1 (user level open on the LAN) and Q2 (trust on first use for the first PIN) in `design.md` and plan M1 item 7; verify the plan text matches, and update specs/tasks if an answer differs from the recommended default

## 1. Contract first (no handler code before 1.2 passes)

- [ ] 1.1 Write `api/openapi.yaml` (OpenAPI 3.1): every D3 route with request and response schemas, the D4 error envelope and codes per route, the D6 state schema, the D7 WebSocket message schemas (documented on `/api/v1/events`), the D5 conventions and versioning rule, the D9 header rules, bearer security on installer routes, and an example per response; verify every spec scenario's request/response pair appears as an example
- [ ] 1.2 Add `api/check.sh`, which lints the document (`npx @redocly/cli lint` or `openapi-spec-validator`, pinned) and validates every JSON file under a given directory against the schema named in its file name; verify it passes on the 1.1 examples and fails on a deliberately broken example

## 2. Crate scaffold, guard and routing

- [ ] 2.1 Create `crates/api` (`#![no_std]`, no `alloc`) with dependencies `evse-core`, `config`, `rapi`, `serde`, `serde-json-core`, `heapless`, `sha2`, `hmac` (no default features); give a one-line justification per dependency; verify `cargo build -p api --target riscv32imc-unknown-none-elf`
- [ ] 2.2 Implement `guard` (Host allow-list, Origin rule, JSON content type on writes, size limits of D8); verify scenarios "CSRF from another site", "DNS rebinding", "Non-browser client", "Oversized body", plus Origin `null` and a WS upgrade with a foreign Origin [L1]
- [ ] 2.3 Implement `route` with strict request DTOs (unknown fields refused) for every D3 route; verify scenario "Misspelled field", 404/405 cases, and a proptest of arbitrary method/path/header/body bytes for scenario "Arbitrary request" with ≥ 10 000 cases [L1]

## 3. State, commands and contract tests

- [ ] 3.1 Implement command mapping and the render of `Accepted`/`Rejected` per D4 (including 503 `busy` and 504 `outcome_unknown` from a core-call error); verify scenarios "User lowers the limit during a charge", "Mode Off", "Limit above the installer maximum", "Temporary limit without a clock", "Resume with a closed gate", "Charger loop stalled" against a real `Charger` driven by the fake controller [L1]
- [ ] 3.2 Implement the state and info DTOs (D5, D6: `age_ms`, `null` for never observed, enums as strings); verify scenarios "Requested, effective and measured current", "Never-observed measurement", "Version reported", and that the worst-case state serialises within 1536 bytes [L1]
- [ ] 3.3 Make the test suite write every response body it produces to `target/api-samples/<schema>__<case>.json` and run `api/check.sh` on it; verify scenario "Response matches the contract" with at least one sample per route and per error code [L1]

## 4. Installer authorization (spec `api-auth`)

- [ ] 4.1 Implement `PinRecord` creation and the resumable PBKDF2-HMAC-SHA256 verifier (`step(max_iterations)`, pre-keyed HMAC states, constant-time compare); verify the RFC 7914 §11 PBKDF2-HMAC-SHA256 test vectors, scenarios "PIN too short", "Same PIN, different salt", and that stepping in chunks of 1, 1000 and all iterations gives the same result [L1]
- [ ] 4.2 Time 10 000 iterations of the verifier in the `spikes/fw-nostd` image on esp32s3 under esp-emu (indicative only), report the figure and the 1000-iteration step time, and propose the default iteration count for a 250–500 ms target on classic ESP32; verify the numbers are recorded in `design.md` D11 as L2-indicative [L2]
- [ ] 4.3 Implement sessions (128-bit token from injected random bytes, idle 600 s, absolute 3600 s, max 2, logout) and the global lockout (5 free, 30 s doubling to 900 s, no hash while locked, one verification at a time); verify scenarios "Idle expiry", "Third login", "Logout", "Fifth wrong PIN", "Escalation", "Concurrent attempts", "User command without a token", "Installer resource without a token" [L1]
- [ ] 4.4 Implement `/auth/pin` (first PIN without a session while unclaimed; change with a session and `current_pin`, revoking all sessions) and the `pin_not_set` answers; verify scenarios "Claim a fresh unit", "Claim attempt on a claimed unit", "Change with a stolen token" [L1]
- [ ] 4.5 Implement the installer routes over `config` (GET view with `*_set`, PUT with keep/clear/set secrets, `restart_required`, restart and factory reset with confirmation); verify scenarios "Installer lowers the maximum through the API", "Invalid installer value", "Wi-Fi password kept", "Storage failure", "Unconfirmed factory reset", and that no response or `Debug` output contains a stored secret [L1]

## 5. Installer RAPI commands (`rapi`, design D13)

- [ ] 5.1 Remove the `installer` feature from `crates/rapi`; add `InstallerCommand { SetCurrentPersistent, SetHardwareMax }` and `InstallerGrant { expires_ms }`, with `encode(seq, &grant, now_ms)` refusing expired grants; add `Sessions::grant(token, now_ms)` in `api::auth`; verify scenarios "Expired grant", "Normal commands", "Grant outside a session", and that the existing `rapi` suite passes without the feature [L1]
- [ ] 5.2 Add a workspace test that fails if `InstallerGrant::new` appears outside `crates/api/src/auth` and `crates/rapi` tests; verify it fails when a call is added to another file and passes on the tree [L1]
- [ ] 5.3 Update the `rapi` Cargo comment, the AGENTS.md "installer-only commands" command row, and any `--features installer` use in scripts/CI; verify `grep -rn "features installer" .` (excluding `spikes/` lockfiles and `openspec/changes/archive`) returns nothing

## 6. WebSocket session logic (`api::ws`)

- [ ] 6.1 Implement the per-client session: snapshot first, events with `seq`, a state on change at most 1/1000 ms and at least every 30 s, a queue of 8 cleared on overflow or lag followed by a `resync: true` state, client frames > 125 bytes closing, and the 3-client cap; verify scenarios "Client connects", "Reconnect", "Slow client", "Charger queue overflow", "Fourth client" [L1]

## 7. Cross-cutting verification

- [ ] 7.1 Add `crates/api/tests/end_to_end.rs`: fake controller → `Charger` → API calls and a WS session, together with a `config` manager over a map; cover claim → login → commission (installer maximum) → user limit → mode Off → restart (reload, sessions lost) → snapshot; verify that no API sequence produces a target above the permitted current, and that every body validates with `api/check.sh` [L1]
- [ ] 7.2 Send the `crates/api` and `crates/rapi` diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 8. Hardware verification (L3, human only)

- [ ] 8.1 On a classic ESP32 `openevse_wifi_v1` board, run the verifier timing image from 4.2 and record the 10 000-iteration time and the 1000-iteration step time; verify the default iteration count in `design.md` D11 gives 250–500 ms [L3]

## Workflow follow-up

- Firmware integration change: picoserve binding of `guard`/`route`/`render`, the core-1 command channel with a one-shot reply and 1000 ms timeout, the published `ChargerState`, event fan-out with lag detection (e.g. `embassy-sync` pub/sub), RNG after Wi-Fi start, the restart action, the socket budget (4 HTTP + 3 WS); L2 scenarios with curl (Origin/Host refusals, lockout, WS snapshot and resync), and image size with serde.
- `charge-control` follow-up: expose active warnings as levels in `ChargerState` (design risk).
- The web UI change (M1 item 8) codes against `api/openapi.yaml`; the M3 HA integration supports a bearer token from day one (design D10).
- Archive after `m1-config`, after 7.2 and the L3 report 8.1.
