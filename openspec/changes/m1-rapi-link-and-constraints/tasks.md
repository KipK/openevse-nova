# Tasks

Agent routing: `senior-dev` for groups 2–5 (safety-path state machines, AGENTS.md); `rust-dev` may take 1.1, 3.1 and 6.1. Every task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Test names follow the spec scenarios (`scenario_<snake_case_name>`).

## 0. Gate before implementation

- [ ] 0.1 Send `design.md` (D3–D8, D11, D12, failure modes) and both spec deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back into the artifacts and `openspec validate m1-rapi-link-and-constraints --strict` still passing
- [ ] 0.2 Get the owner's answers to design Q1–Q3 (or explicit acceptance of the defaults); verify they are recorded in `design.md` and in plan M1 item 10

## 1. `evse-core` crate scaffold

- [ ] 1.1 Create `crates/evse-core` (`#![no_std]`, `#![forbid(unsafe_code)]`, no dependencies, `proptest` dev-dependency) with the D12 types (`Reading`, `Inputs`, `UserLimit`, `CapSource`, `Gate`, `Gates`, `CapStatus`, `Resolution`, `ControllerTarget`) and a stub `resolve`; verify `cargo build -p evse-core` and clippy pass

## 2. Constraint resolver (`evse-core::constraints`, spec `charge-constraints`)

- [ ] 2.1 Implement cap collection, min-combination, binding source with the D12 tie order, and per-cap status; verify scenarios "Most restrictive cap wins", "Optional cap absent", "Limited by cable", "Tie between caps" [L1]
- [ ] 2.2 Implement per-source freshness (age > max age, never observed, observation in the future → stale; safe values per D12); verify scenarios "Stale cable cap", "Fresh controller maximum does not refresh the cable cap", "Stale fault state" [L1]
- [ ] 2.3 Implement gates (mode Off, controller fault, heartbeat unavailable, installer configuration invalid, below minimum) and the controller-target conversion (floor, saturate 255, pause); verify scenarios "Invalid installer maximum", "Mode Off and controller fault together", "Higher user limit does not reopen a gate", "Rounding down", "Below the J1772 minimum" [L1]
- [ ] 2.4 Implement the user limit (permanent/temporary on monotonic ms) and the comms-loss cap; verify scenarios "Temporary limit ends", "User lowers the limit during charge", "Link lost during charge", "Link restored" [L1]
- [ ] 2.5 Add proptest invariants: permitted ≤ every active cap or safe value; removing an optional cap never lowers; lowering a cap never raises; making any reading stale never raises; target amps × 1000 ≤ permitted; any closed gate ⇒ pause; no panic on extreme values. Verify scenario "Arbitrary inputs" with ≥ 10 000 cases [L1]

## 3. Link skeleton and transport rules (`rapi::link`, spec `rapi-link`)

- [ ] 3.1 Add module `crates/rapi/src/link/` with the D2 API (`Link`, `LinkConfig` with defaults, `Target`, `Health`, `LinkEvent`, `Snapshot`, `Rejected`) and a scripted fake controller in `crates/rapi/tests/link_support/` (expects frames, replies with real-format frames and seq echo, advances a virtual clock); verify a trivial harness test passes [L1]
- [ ] 3.2 Implement single in-flight, 2000 ms timeout, 3 attempts with fresh seq id, stale-reply discard, bare `$NK` as a failed attempt, `Down` on exhaustion, `$GV` probe every 5000 ms while down; verify scenarios "Second command waits", "Retry uses a new sequence id", "Late reply to an abandoned attempt", "All attempts time out", "Bare NAK on a current command", "Link restored" [L1]
- [ ] 3.3 Implement the bounded event queue (16, drop oldest + counter) and the decreasing-`now_ms` rule; verify with unit tests that overflow keeps the newest 16 events and that a time step backwards triggers no timeout [L1]

## 4. Resync, heartbeat and boot lock (spec `rapi-link`, design D6–D8)

- [ ] 4.1 Implement the resync sequence (`$GV $GY $SY i 6 $SV $GE $GC $GS` → `Synced`), restart on `$AB` during resync, POST-failure reporting, lost-`$AB` detection via boot-lock flag; verify scenarios "Nova starts while the controller is charging", "Resync step fails", "Reboot while a command is pending", "POST failure at boot", "Reboot notice lost" [L1]
- [ ] 4.2 Implement heartbeat verification, the heartbeat-unavailable event, and `$GY` trigger-2 detection; verify scenarios "Controller without heartbeat supervision", "Controller fell back while Nova was rebooting" [L1]
- [ ] 4.3 Implement pulses every interval/3 gated on link up + target fresher than 10000 ms, and missed-pulse recovery (`$SY i 6` then `$SC`); update the codec doc comments of `HeartbeatPulse`/`HeartbeatAck` to point to D7; verify scenarios "Pulse period", "Control loop stalled", "Link down", "Missed pulse while Nova is alive" [L1]
- [ ] 4.4 Implement boot-lock release ordering and refused-`$SB` retry; verify scenarios "Controller rebooted mid-session", "No target yet", "Boot lock release refused" [L1]

## 5. Reconciliation, polling, variants, features

- [ ] 5.1 Implement current reconciliation with the D4 priority, observed-mismatch re-send, clamp reporting and the 1000 ms rate limit; verify scenarios "User lowers the limit during charge" (link), "Controller capacity above target", "Request above the controller maximum", "Flood of mismatching state reports" [L1]
- [ ] 5.2 Implement run-state reconciliation (`$FS`/`$FE`, never `$FD`) and fault reporting; verify scenarios "Pause requested", "Controller fault" [L1]
- [ ] 5.3 Implement the polling table and the snapshot with observation times, including the D11 cable attribution; verify scenarios "Vehicle plugged in", "Value ages while the link is down", "Cable cap attribution" [L1]
- [ ] 5.4 Implement the D10 variant table (`$GE` bit map, `$FF` letters, PP active) with a source-line citation per entry (v9 HEAD and v8.2 `5a2cf42`) and the disabled-safety-check warnings; verify scenarios "Bit 0x0040 on each generation", "Ground check disabled on the controller" [L1]
- [ ] 5.5 Implement `request_feature` with `$GE` read-verify and no blind retry; verify scenarios "Feature already in the requested state", "Feature write timed out but was applied", "Link down rejects a feature request", "Boot-lock feature on v8.2" [L1]

## 6. Cross-cutting verification

- [ ] 6.1 Add proptests over random byte streams interleaved with random ticks, targets and feature requests: no panic, at most one command in flight, never `SY 165`, never `$SB` before `$SC` after a reboot, never `$FD`; verify scenario "Garbage stream" [L1]
- [ ] 6.2 Run the link test suite with `cargo test -p rapi --features installer` and assert that no emitted frame is persistent `SC n` or `SC n M`; verify scenario "Codec built with installer commands" [L1]
- [ ] 6.3 Add an end-to-end L1 test in `evse-core` (dev-dependency on `rapi`): fake controller → link snapshot → resolver → link target, for "user lowers the limit during charge" and "controller reboot mid-session"; verify that no `$SC` value exceeds the resolver's permitted current at any step [L1]
- [ ] 6.4 Add a host harness (`crates/rapi/examples/link_host.rs`, std-only example) that listens on TCP for `nova-rapi-relay --strict` connected to OpenEVSE_Emulator; script resync, plug, target change, `inject esp $AB …`, `cut 10`. Verify with `tests/l2/link_host.sh`, and record the simulator gaps (`$SY`/`$SB`) and the expected fail-closed result in the emulation addendum §7 [L2]
- [ ] 6.5 Update the `rapi-protocol` skill and audit §3.6 cross-references if implementation found a divergence from D7/D8/D10; verify `grep -n "SY 165" .claude/skills/rapi-protocol/SKILL.md` shows only the "never in normal paths" wording
- [ ] 6.6 Send the full diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 7. Hardware verification (L3, human only: bench controller v9 and spare charger v8.2, never the production EmonEVSE)

- [ ] 7.1 Let a heartbeat expire (stop pulses), then send `$SY 30 6`: verify that `$GY` shows trigger 0, `$GC` current stays at 6 A until `$SC n V`, and EEPROM is unchanged (`$GY` after power cycle shows 30 6), on v9 and v8.2 [L3]
- [ ] 7.2 Reboot the controller (`$FR` or power), then before `$SB` send `$SC 10 V` and `$FS`: verify that both are accepted, no current flows before `$SB`, and after `$SB` the EVSE stays sleeping at 10 A until `$FE` (audit §3.6b VERIFY) [L3]
- [ ] 7.3 With a vehicle or simulator plugged and PP active, read `$GC` in A and in B/C: verify the cable-cap attribution of D11 and the clamp reply of `$SC 32 V` [L3]
- [ ] 7.4 Cut the RAPI TX line, then the RX line only, for 90 s during charge: verify fallback to 6 A within interval + 10 s in both cases and full recovery (resync, target re-applied, no transient above target on a current-clamp meter) [L3]
- [ ] 7.5 Send 3 commands while the controller is in the GFI self-test before relay close: verify no desync and that every reply or bare `$NK` is handled [L3]

## Workflow follow-up

- Follow-up change (auth/config, plan M1 item 6): `InstallerCommand` + `InstallerGrant` + `Link::submit_installer`, remove the `installer` cargo feature (design D9).
- Follow-up change (config, plan M1 item 5): persist the temporary user limit across reboot before the firmware exposes it.
- Follow-up change (firmware integration, after the runtime decision): runtime glue loop, watchdog, firmware L2 scenarios 1, 4, 5, 6, 7 of addendum §4, CI check that the firmware build never enables `installer`.
- Archive after 6.6 and the L3 reports of group 7.
