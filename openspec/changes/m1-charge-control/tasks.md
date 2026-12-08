# Tasks

Agent routing: `senior-dev` for groups 1, 3.1, 4.2, 5 and 6.1 (safety-path state machines, AGENTS.md); `rust-dev` for 2, 3.2, 3.3, 4.1, 4.3, 4.4, 6.2–6.4. Every task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Test names follow the spec scenarios (`scenario_<snake_case_name>`).

## 0. Gate before implementation

- [ ] 0.1 Send `design.md` (D3–D7, failure modes) and both spec deltas to `safety-reviewer`; verify a recorded verdict OK, or FIX items folded back into the artifacts and `openspec validate m1-charge-control --strict` still passing
- [ ] 0.2 Get the owner's answers to design Q1–Q3 (or explicit acceptance of the defaults); verify they are recorded in `design.md` and in plan M1 items 4 and 5

## 1. Link changes (`rapi::link`, spec `rapi-link` delta)

- [ ] 1.1 Move command selection from the end of `handle_bytes`/`handle_tick`/`set_target` into `poll_transmit` (reply timer starts when the frame is taken), design D3; verify the whole existing `rapi` link suite passes unchanged and scenarios "Target replaced before the frame is taken", "Decrease set between two frames" [L1]
- [ ] 1.2 Add `wake` to `TargetKind::Run`; send `$FE` only for a fresh current-generation wake target after its `$SC` is applied and the boot lock released; remove the generation-start and implicit pause → run resumes; emit `LinkEvent::RunStateApplied { running }` on the final `$FS`/`$FE` reply; update module docs (`reconcile.rs`) and existing tests that relied on implicit resumes; verify scenarios "Run target without wake leaves a sleeping controller", "Controller sleeps by itself under a run target", "Wake target resumes a paused controller", "Wake waits for the boot-lock release", "Pause requested", "Controller fault" [L1]
- [ ] 1.3 Extend the link proptest with random `wake` values and the new `$FE` invariant (no `$FE` unless the target in force is a fresh current-generation wake target); verify scenario "Random operation sequences" with ≥ 10 000 cases, and `cargo test -p rapi --features installer` [L1]
- [ ] 1.4 Update `crates/rapi/examples/link_host.rs` to set `wake` on its pause → run step; verify `tests/l2/link_host.sh` passes with `NOVA_L2_AUGMENT=1` and fails closed with `0` as before [L2]

## 2. `charger` scaffold and test support

- [ ] 2.1 Add runtime dependencies `rapi` and `heapless` to `evse-core` (one-line justification each in the task report) and module `charger` with the D1/D8/D9/D10 types and a stub `Charger`; update the `lib.rs` doc (prior D1 amended); verify `cargo build -p evse-core`, clippy, and `grep -n "rapi" crates/evse-core/src/constraints.rs` returns nothing
- [ ] 2.2 Move the snapshot → `Inputs` mapping from `tests/end_to_end.rs` into `charger` with maximum ages derived from `LinkConfig` polls (D2); verify unit tests for Down → `link_up = false`, Unsupported → `controller_supported = false`, never observed → `None`, and that `end_to_end.rs` uses the moved function [L1]
- [ ] 2.3 Extend the scripted fake controller (`crates/rapi/tests/link_support/`) with local stop and local resume (0xFE/0xFF with `$AT`), fault entry and self-recovery, and a "sleeps after reboot" switch; verify a harness test drives each behaviour [L1]

## 3. Control loop and state (spec `charge-control`)

- [ ] 3.1 Implement the `Charger` input path (D1): feed link, drain link events, build inputs, resolve, set the generation-tagged target after every input, command and tick, 1000 ms refresh deadline; verify scenarios "Target refreshed without input", "Fault clears without a pause", "Cable cap below the user limit" [L1]
- [ ] 3.2 Implement `state(now_ms)`: status mapping, `Value` with `observed_at_ms` and stale flags, requested vs permitted vs measured; verify scenarios "Nova restart while charging", "Link down hides the status", "Requested, effective and measured current" [L1]
- [ ] 3.3 Implement the event queue (32, drop-oldest, counter, `seq`), change-only emission and link event forwarding; verify scenarios "Consumer reads state then events", "Event overflow leaves a gap", "Controller reboot is reported" [L1]

## 4. Commands, modes and user limit

- [ ] 4.1 Implement `command()` validation, rejection reasons and idempotence (D8); verify scenarios "Limit below the J1772 minimum", "Limit above the installer maximum", "Repeated mode command" [L1]
- [ ] 4.2 Implement modes Normal/Off with Off applied in the accepting call (D6); verify scenarios "Off during charge", "Off while the link is down", "Local resume while Off" [L1]
- [ ] 4.3 Implement permanent and temporary limits and clear (D7, monotonic image for the resolver); verify scenarios "User lowers the limit during charge", "Raise passes through the caps", "Temporary limit ends", "Clear the temporary limit" [L1]
- [ ] 4.4 Implement `set_wall_clock`, restored temporary limits, the "unknown expiry ⇒ lower" rule, settings clamping and settings events (D7, D9); verify scenarios "Temporary limit without a clock", "Restored before the clock is set", "Restored higher limit without a clock", "Clock set after the end time", "Restored mode Off", "Restored limit above the installer maximum" [L1]

## 5. Run-state ownership (design D4, D5)

- [ ] 5.1 Implement `nova_paused` and `external_stop` (observations after the `RunStateApplied` reply only) and the `Paused { by }` status; verify scenarios "Local stop during charge", "Sleeping controller at Nova start", "Local stop survives a link flap", "Gate blip does not undo a local stop", "Local resume ends the stop" [L1]
- [ ] 5.2 Implement the `wake` decision with `user_resume` and the resume dwell; verify scenarios "Resume after Off", "User resumes an external stop", "Automatic resume waits for the dwell", "Flapping gate" [L1]

## 6. Cross-cutting verification

- [ ] 6.1 Add `Charger`-level proptests (random bytes, ticks, commands, wall-clock settings, fake-controller behaviours): no `$SC n V` with n × 1000 above the latest `permitted_ma`; no `$FE` while Off, with an external stop latched, or without a `wake` decision; pause target in every step while Off; event `seq` strictly +1 with drops counted; no panic. Verify scenario "Arbitrary control sequences" with ≥ 10 000 cases [L1]
- [ ] 6.2 Port `tests/end_to_end.rs` to drive `Charger` (user lowers the limit, controller reboot with boot lock on and off, restart while charging emits no `$FS`) and add F3 end-to-end cases: restart with the controller sleeping, then `$AB`, then a 10 s cut; verify no `$FE` in any of them and no `$SC` above the permitted current [L1]
- [ ] 6.3 Add `crates/evse-core/examples/charger_host.rs` (std-only) and `tests/l2/charger_host.sh` modelled on `link_host.sh` (relay `--strict --augment`): resync → charge at 16 A; `SetMode(Off)` → `$FS` within 2000 ms and the simulator sleeping; `SetMode(Normal)` → `$FE`; limit 10000 mA → `$SC 10 V`; relay `reboot lock` → no `$FS`/`$FE` pair; `cut 10` → recovery without `$FE`. With `NOVA_L2_AUGMENT=0`, verify fail-closed (heartbeat gate: no `$FE`, no `$SB`, status reports the closed gate). Verify the script exits 0 in both modes and document it in `tests/l2/README.md` [L2]
- [ ] 6.4 Check whether the simulator HTTP API or the relay augmentation can put the EVSE to sleep by itself (local-stop stand-in); if yes, add an external-stop step to `charger_host.sh` (no `$FE` after the stop, across a `cut 10`); if not, record the gap in `tests/l2/README.md` and the emulation addendum §7. Verify the script or the recorded gap [L2]
- [ ] 6.5 Build `evse-core` for a bare-metal target (e.g. `cargo build -p evse-core --target riscv32imc-unknown-none-elf`, installing the target with rustup if missing) and check no `alloc` use (`grep -rn "extern crate alloc" crates/evse-core/src` empty); verify both
- [ ] 6.6 Send the full diff (link and `charger`) to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 7. Hardware verification (L3, human only: bench controller v9 and spare charger v8.2, never the production EmonEVSE)

- [ ] 7.1 Press the controller button during charge on v9 and v8.2: verify the reported state (0xFE or 0xFF, with `$AT`), that Nova reports "paused externally" and sends no `$FE` for 5 min including a Nova restart, and that a second press resumes charging [L3]
- [ ] 7.2 With a current-clamp meter, set mode Off during a 16 A charge: verify current < 0.5 A and relay open within 3 s of the command; set Normal and verify charging resumes at 16 A [L3]
- [ ] 7.3 Reboot the controller with a pause target in force (boot lock on), then set Normal: verify the frame order `$SC`, `$SB`, `$FE` and that charging starts (audit §3.6b) [L3]
- [ ] 7.4 Stop locally, then power-cycle the controller only: record whether it restarts sleeping or awake, and Nova's resulting status (design risk "controller reboot clears a local stop") [L3]

## Workflow follow-up

- Archive `m1-rapi-link-and-constraints` before this change: the `rapi-link` MODIFIED delta needs the base spec (`openspec validate` info message).
- Config change (plan M1 item 6): persist `UserSettings` on `Settings` events, provide `ChargerConfig`, runtime reconfiguration.
- API change (plan M1 item 7): serialise `Command`, `Event`, `ChargerState`; non-retained commands; optional "set time" feeding `set_wall_clock`.
- Firmware integration (after the runtime decision): Embassy tasks and channels, SNTP → `set_wall_clock`, watchdog, firmware L2 scenarios.
- M2 energy change: persist pause ownership so automatic modes survive a Nova restart (design Q1 risk); tune `resume_dwell_ms`.
- Archive after 6.6 and the L3 reports of group 7.
