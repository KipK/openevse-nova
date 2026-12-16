# Tasks

Agent routing: `senior-dev` for groups 2–5 (safety-path state machines, AGENTS.md); `rust-dev` may take 1.1, 3.1 and 6.1. Every task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Test names follow the spec scenarios (`scenario_<snake_case_name>`).

## 0. Gate before implementation

- [x] 0.1 Send `design.md` (D3–D8, D11, D12, failure modes) and both spec deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back into the artifacts and `openspec validate m1-rapi-link-and-constraints --strict` still passing
- [x] 0.2 Get the owner's answers to design Q1–Q3 (or explicit acceptance of the defaults); verify they are recorded in `design.md` and in plan M1 item 10

## 1. `evse-core` crate scaffold

- [x] 1.1 Create `crates/evse-core` (`#![no_std]`, `#![forbid(unsafe_code)]`, no dependencies, `proptest` dev-dependency) with the D12 types (`Reading`, `Inputs`, `UserLimit`, `CapSource`, `Gate`, `Gates`, `CapStatus`, `Resolution`, `ControllerTarget`) and a stub `resolve`; verify `cargo build -p evse-core` and clippy pass

## 2. Constraint resolver (`evse-core::constraints`, spec `charge-constraints`)

- [x] 2.1 Implement cap collection, min-combination, binding source with the D12 tie order, and per-cap status; verify scenarios "Most restrictive cap wins", "Optional cap absent", "Limited by cable", "Tie between caps" [L1]
- [x] 2.2 Implement per-source freshness (age > max age, never observed, observation in the future → stale; safe values per D12); verify scenarios "Stale cable cap", "Fresh controller maximum does not refresh the cable cap", "Stale fault state", "Observation time in the future" [L1]
- [x] 2.3 Implement gates (mode Off, controller fault, heartbeat unavailable, unsupported controller, installer configuration invalid, below minimum) and the controller-target conversion (floor, saturate 255, pause); verify scenarios "Invalid installer maximum", "Mode Off and controller fault together", "Higher user limit does not reopen a gate", "Rounding down", "Below the J1772 minimum", "Controller rebooted" [L1]
- [x] 2.4 Implement the user limit (permanent/temporary on monotonic ms) and the comms-loss cap; verify scenarios "Temporary limit ends", "User lowers the limit during charge", "Link lost during charge", "Link restored" [L1]
- [x] 2.5 Add proptest invariants (D12 list): permitted ≤ every active cap or safe value; permitted = binding value; `link_up = false` ⇒ permitted ≤ 6000 mA; `Run` ⇒ 6 ≤ amps ≤ 255 and amps × 1000 ≤ permitted; removing an optional cap, lowering a cap or ageing a reading never raises; any closed gate ⇒ pause; no panic on extreme values. Verify scenario "Arbitrary inputs" with ≥ 10 000 cases [L1]

## 3. Link skeleton and transport rules (`rapi::link`, spec `rapi-link`)

- [x] 3.1 Add module `crates/rapi/src/link/` with the D2 API (`Link`, `LinkConfig` with defaults, `Target` with generation, `Health`, `LinkEvent`, `Snapshot`, `Rejected`) and a scripted fake controller in `crates/rapi/tests/link_support/` (expects frames, replies with real-format frames and seq echo, can model boot lock on/off, self-raise of capacity and `$NK` for absent commands, advances a virtual clock); verify a trivial harness test passes [L1]
- [x] 3.2 Implement single in-flight, 2000 ms timeout, failed-attempt accounting (timeout or bare `$NK`), re-selection by the D4 scheduler after every failed attempt with a fresh seq id, stale-reply discard; verify scenarios "Second command waits", "Retry uses a new sequence id", "Late reply to an abandoned attempt", "Bare NAK on a current command", "Decrease during a retry window" [L1]
- [x] 3.3 Implement `Down` after 3 consecutive failed attempts, the `$GV` probe every 5000 ms, and the D5 handling of `$NK` with seq (final, not counted); verify scenarios "All attempts time out", "Link restored" [L1]
- [x] 3.4 Implement the bounded event queue (16, drop oldest + counter) and the decreasing-`now_ms` rule; verify with unit tests that overflow keeps the newest 16 events and that a time step backwards triggers no timeout [L1]

## 4. Reboots, resync, heartbeat and boot lock (spec `rapi-link`, design D5, D7, D8)

- [x] 4.1 Implement the resync sequence (`$GV $GY [$SY i 6 only if $GY differs] $SV $GE $GC $GS` → `Synced{generation+1}`), resync-step rejection handling and the `Unsupported` state; verify scenarios "Heartbeat already configured", "Heartbeat configuration differs", "Resync step fails", "Controller without heartbeat supervision", "Controller with a voltmeter rejects SV", "Unsupported controller" [L1]
- [x] 4.2 Implement `$AB` handling: fail in-flight, clear heartbeat availability, immediate re-send of the target in force before `$GV`, restart on `$AB` during resync, POST-failure reporting; verify scenarios "Reboot while a command is pending", "Boot lock disabled and controller reboots during charge", "POST failure at boot" [L1]
- [x] 4.3 Implement lost-reboot detection (vflag 0x4000 after release, `$GG` voltage ≠ accepted `$SV`, `$GS` elapsed decrease in state 0x03); verify scenarios "Unplug and replug is not a reboot", "Reboot notice lost with boot lock enabled", "Reboot notice lost with boot lock disabled", "Elapsed charge time resets" [L1]
- [x] 4.4 Implement sync generations and target acceptance (synced + current generation only), per-boot heartbeat availability, and `$GY` trigger-2 handling deferred until a current-generation target exists; verify scenarios "Restart while charging emits no FS", "Target received during a resync", "Target from a previous generation", "Heartbeat echo mismatch", "Controller fell back while Nova was rebooting", "Restart loop does not hold off the fallback" [L1]
- [x] 4.5 Implement pulses every interval/3 gated on synced + heartbeat available + current-generation target fresher than 10000 ms, and missed-pulse recovery (`$SY i 6` then `$SC`); update the codec doc comments of `HeartbeatPulse`/`HeartbeatAck` to point to D7; verify scenarios "Pulse period", "Control loop stalled", "Link down", "Missed pulse while Nova is alive" [L1]
- [x] 4.6 Implement boot-lock release ordering and refused-`$SB` retry; verify scenarios "Controller rebooted mid-session", "No target yet", "Boot lock release refused" [L1]

## 5. Reconciliation, polling, variants, features

- [x] 5.1 Implement the asymmetric current reconciliation of D3 (above target: always corrected, 1/1000 ms; below target: only after target, max or state change) with the D4 priority and clamp reporting; verify scenarios "User lowers the limit during charge" (link), "Controller capacity above target", "Controller raises its own maximum", "Flood of mismatching state reports", "Request above the controller maximum", "Over-temperature refusal does not loop" [L1]
- [x] 5.2 Implement run-state reconciliation (`$FS`/`$FE`, never `$FD`, rate-limited) and fault reporting; verify scenarios "Pause requested", "Controller fault" [L1]
- [x] 5.3 Implement the polling table (`$GC` 5000 ms in B/C, 30000 ms otherwise) and the snapshot with observation times, generation and heartbeat availability, including the D11 cable attribution; verify scenarios "Vehicle plugged in", "Value ages while the link is down", "Cable cap attribution" [L1]
- [x] 5.4 Implement the D10 variant table (`$GE` bit map, `$FF` letters, PP active) with a source-line citation per entry (v9 HEAD and v8.2 `5a2cf42`) and the disabled-safety-check warnings; verify scenarios "Bit 0x0040 on each generation", "Ground check disabled on the controller", "Boot lock disabled on a v9 controller" [L1]
- [x] 5.5 Implement `request_feature` with `$GE` read-verify and no blind retry; verify scenarios "Feature already in the requested state", "Feature write timed out but was applied", "Link down rejects a feature request", "Boot-lock feature on v8.2" [L1]

## 6. Cross-cutting verification

- [x] 6.1 Add proptests over random byte streams interleaved with random ticks, targets (random generations) and feature requests, checking the spec "Link output invariants": every `$SC n V` has n ≤ target in force; no `$FE`/`$SB` while the target is pause, absent or of another generation; no `$FS` from another generation's target (except the post-`$AB` re-send); every `$SY a b` has a = configured interval, b = 6; never `$SY 165`, `$SY 0 x` or `$FD`; no pulse while down or with a stale target; at most one command in flight; no panic. Verify scenarios "Random operation sequences" and "Garbage stream" [L1]
- [x] 6.2 Run the link test suite with `cargo test -p rapi --features installer` and assert that no emitted frame is persistent `SC n` or `SC n M`; verify scenario "Codec built with installer commands" [L1]
- [x] 6.3 Add end-to-end L1 tests in `evse-core` (dev-dependency on `rapi`): fake controller → link snapshot → resolver → link target at 1 Hz, for "user lowers the limit during charge", "controller reboot mid-session" (boot lock on and off) and "restart while charging emits no `$FS`"; verify that no `$SC` value exceeds the resolver's permitted current at any step and that no `$FS`/`$FE` pair is emitted across a Nova restart [L1]
- [x] 6.4 Add a host harness (`crates/rapi/examples/link_host.rs`, std-only example) that listens on TCP for `nova-rapi-relay --strict` connected to OpenEVSE_Emulator; script resync, plug, target change, `inject esp $AB …`, `cut 10`. Verify with `tests/l2/link_host.sh`, and record the simulator gaps (`$SY`/`$SB`) and the expected fail-closed result in the emulation addendum §7 [L2]
- [x] 6.5 Update the `rapi-protocol` skill and audit §3.6 cross-references if implementation found a divergence from D3/D7/D8/D10; verify `grep -n "SY 165" .claude/skills/rapi-protocol/SKILL.md` shows only the "never in normal paths" wording
- [x] 6.6 Send the full diff to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive
- [x] 6.7 Safety review 2026-12-10 (design D7 "A stale target lowers the current to 6 A"): compare the observed capacity with `min(target, 6)` while the target is stale, for the correction and for the decrease class; verify scenarios "Stale target lowers the current to the comms-loss value" and "Undetected controller reboot with a stale target", and the proptest `stale_target_brings_any_raise_back_to_the_comms_loss_value` [L1] **Done (fix d1e0c8f; ticked 2026-12-16 after check): `crates/rapi/tests/link.rs` `scenario_stale_target_lowers_the_current_to_the_comms_loss_value`, `scenario_undetected_controller_reboot_with_a_stale_target`, `scenario_stale_target_correction_after_the_heartbeat_fallback` (decrease class) and the proptest in `link_invariants.rs` (256 cases, each raise corrected within 3000 ms, one `$SC` per raise); `cargo test -p rapi` 414 passed [L1]**
- [x] 6.8 Safety review 2026-12-10, owner decision (design D7 "Synced without a target: the comms-loss value", D8 resync order): synced with no current-generation target for the TTL after the sync, reconcile against a synthetic held 6 A run target (decreases only, no pulse, no `$FS`/`$FE`/`$SB`); fake controller re-checks the heartbeat fallback every interval; proptest checks each raise within 3000 ms; verify scenarios "First target within the TTL after sync", "Short link cut with a healthy core", "Resync with a stalled core", "Real target after the comms-loss correction" [L1] **Done (ticked 2026-12-16 after check): `link.rs` `scenario_first_target_within_the_ttl_after_sync`, `scenario_short_link_cut_with_a_healthy_core`, `scenario_resync_with_a_stalled_core`, `scenario_real_target_after_the_comms_loss_correction`; the fake controller applies its heartbeat fallback at each interval expiry; raises checked within 3000 ms by the `link_invariants.rs` proptest; `cargo test -p rapi` 414 passed [L1]**

## 7. Hardware verification (L3, human only: bench controller v9 and spare charger v8.2, never the production EmonEVSE)

- [ ] 7.1 Let a heartbeat expire (stop pulses), then send `$SY 30 6`: verify that `$GY` shows trigger 0, `$GC` current stays at 6 A until `$SC n V`, and EEPROM is unchanged (`$GY` after power cycle shows 30 6), on v9 and v8.2 [L3]
- [ ] 7.2 Reboot the controller (`$FR` or power), then before `$SB` send `$SC 10 V` and `$FS`: verify that both are accepted, no current flows before `$SB`, and after `$SB` the EVSE stays sleeping at 10 A until `$FE` (audit §3.6b VERIFY) [L3]
- [ ] 7.3 With a vehicle or simulator plugged and PP active, read `$GC` in A and in B/C: verify the cable-cap attribution of D11 and the clamp reply of `$SC 32 V` [L3]
- [ ] 7.4 Cut the RAPI TX line, then the RX line only, for 90 s during charge: verify fallback to 6 A within interval + 10 s in both cases and full recovery (resync, target re-applied, no transient above target on a current-clamp meter) [L3]
- [ ] 7.5 Send 3 commands while the controller is in the GFI self-test before relay close: verify no desync and that every reply or bare `$NK` is handled [L3]
- [ ] 7.6 On the bench controller only, with the boot lock disabled (`$FF L 0` via installer tool, restored afterwards): reboot during charge and verify (a) the post-`$AB` `$SC` lands within one round trip, (b) with Nova's RX line unplugged during the controller reboot so `$AB` is lost, the voltage/elapsed/capacity detection corrects the current within 6 s; also restart Nova every 20 s for 2 min and verify the controller falls back to 6 A [L3]

## Workflow follow-up

- Follow-up change (auth/config, plan M1 item 6): `InstallerCommand` + `InstallerGrant` + `Link::submit_installer`, remove the `installer` cargo feature (design D9).
- Follow-up change (config, plan M1 item 5): persist the temporary user limit across reboot before the firmware exposes it.
- Follow-up change (mode/energy): hysteresis / minimum dwell for automatic pause → run transitions (design D3), including a fault reading going stale on a noisy link that never reaches Down (or refresh the fault reading from `$AT`).
- Follow-up change (firmware integration, after the runtime decision): runtime glue loop, watchdog, firmware L2 scenarios 1, 4, 5, 6, 7 of addendum §4, CI check that the firmware build never enables `installer`.
- Archive after 6.6 and the L3 reports of group 7.
