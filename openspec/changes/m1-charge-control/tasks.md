# Tasks

Agent routing: `senior-dev` for groups 1, 3.1, 4.2, 4.5, 5 and 6.1 (safety-path state machines, AGENTS.md); `rust-dev` for 2, 3.2, 3.3, 4.1, 4.3, 4.4, 6.2–6.5. Every task ends with `cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` green. Test names follow the spec scenarios (`scenario_<snake_case_name>`).

## 0. Gate before implementation

- [ ] 0.1 Send the revised `design.md` (D3–D7, failure modes) and both spec deltas to `safety-reviewer` (second pass after the 2026-12-08 FIX verdict); verify a recorded verdict OK, or FIX items folded back and `openspec validate m1-charge-control --strict` still passing
- [ ] 0.2 Record the owner decisions (Q1, Q2, button decision replacing Q3, explicit `Resume` for external stops) in plan M1 items 4 and 5; verify the plan text matches design "Owner decisions"

## 1. Link changes (`rapi::link`, spec `rapi-link` delta)

- [ ] 1.1 Move command selection into `poll_transmit(now_ms)` (reply timer starts when the frame is taken; `handle_*`/`set_target` only update state), design D3; update the link harness and `link_host` example to pass the time; verify the whole existing `rapi` link suite passes and scenarios "Target replaced before the frame is taken", "Decrease set between two frames" [L1]
- [ ] 1.2 Re-read `$GS` before `$FS` when the state reading is older than `status_ms`, and drop the `$FS` if it shows a fault; verify scenario "Stale state before a pause" [L1]
- [ ] 1.3 Replace the implicit resumes with `TargetKind::Run { current_a, start: Start::{Hold, Unlock, Wake} }`: `$FE` only for `Wake` after its `$SC` and `$SB`; `$SB` never for `Hold` or pause; neither `$FS` nor `$FE` to 0xFF; update `reconcile.rs` docs and tests that relied on implicit resumes; verify scenarios "Run target without wake leaves a sleeping controller", "Controller sleeps by itself under a run target", "Wake target resumes a paused controller", "Wake waits for the boot-lock release", "Disabled controller is left alone", "Held run target keeps the lock", "Hold lifted", "Controller rebooted mid-session", "Pause requested", "Controller fault" [L1]
- [ ] 1.4 Expose `Snapshot::run_command` (op, sent time, outcome pending/accepted/refused/unconfirmed, active seen since), kept across `$AB`; verify scenarios "State report before the reply", "Resume refused", "Pause reply lost" [L1]
- [ ] 1.5 Extend the link proptest with random `Start` values and the new invariants (no `$FE` unless a fresh current-generation `Wake` target; no `$SB` for pause, `Hold`, absent or other-generation targets); verify scenario "Random operation sequences" with ≥ 10 000 cases, and `cargo test -p rapi --features installer` [L1]
- [ ] 1.6 Update `crates/rapi/examples/link_host.rs` to use `Start::Wake` on its pause → run step; verify `tests/l2/link_host.sh` passes with `NOVA_L2_AUGMENT=1` and fails closed with `0` as before [L2]

## 2. `charger` scaffold and test support

- [ ] 2.1 Add runtime dependencies `rapi` and `heapless` to `evse-core` (one-line justification each in the task report) and module `charger` with the D1/D8/D9/D10 types and a stub `Charger`; update the `lib.rs` doc (prior D1 amended); verify `cargo build -p evse-core`, clippy, and `grep -n "rapi" crates/evse-core/src/constraints.rs` returns nothing
- [ ] 2.2 Move the snapshot → `Inputs` mapping from `tests/end_to_end.rs` into `charger` with maximum ages derived from `LinkConfig` polls (D2); verify unit tests for Down → `link_up = false`, Unsupported → `controller_supported = false`, never observed → `None`, and that `end_to_end.rs` uses the moved function [L1]
- [ ] 2.3 Extend the scripted fake controller (`crates/rapi/tests/link_support/`) with: `$AT FE` emitted before the `$OK` of `$FS`, in a separate rx chunk; autonomous sleep and wake with `$AT`; button enabled/disabled (flag 0x8000, `$FF B`) with local toggle or `$AN 0`/`$AN 1`; fault entry and self-recovery; reboot into state 0x00 with boot lock; and a ground-truth record of who caused each sleep. Verify a harness test drives each behaviour [L1]

## 3. Control loop and state (spec `charge-control`)

- [ ] 3.1 Implement the `Charger` input path (D1): feed the link, read snapshot levels, forward events, build inputs, resolve, set the generation-tagged target after every input, command and tick; `poll_transmit(now_ms)`; `next_deadline_ms` with refresh, reading expiries, temporary end and dwell end; verify scenarios "Target refreshed without input", "Fault clears without a pause", "Cable cap below the user limit" [L1]
- [ ] 3.2 Implement `state(now_ms)`: status mapping (including `Disabled` and `Paused { by }` with External taking precedence), `Value` with `observed_at_ms` and stale flags, requested vs permitted vs measured, `settings_rev`; verify scenarios "Nova restart while charging", "Link down hides the status", "Requested, effective and measured current", "Disabled controller" [L1]
- [ ] 3.3 Implement the event queue (32, drop-oldest, counter, `seq`), change-only emission and link event forwarding; verify scenarios "Consumer reads state then events", "Event overflow leaves a gap", "Controller reboot is reported" [L1]

## 4. Commands, modes, user limit and button

- [ ] 4.1 Implement `command()` validation, rejection reasons, idempotent settings commands and `Pause`/`Resume` validation (D8); verify scenarios "Limit below the J1772 minimum", "Limit above the installer maximum", "Repeated mode command", "Resume with a closed gate" [L1]
- [ ] 4.2 Implement modes Normal/Off with Off applied in the accepting call (D6); verify scenarios "Off during charge", "Off during a controller fault", "Off while the link is down", "Local resume while Off" [L1]
- [ ] 4.3 Implement permanent and temporary limits and clear (D7, monotonic image for the resolver); verify scenarios "User lowers the limit during charge", "Raise passes through the caps", "Temporary limit ends", "Clear the temporary limit" [L1]
- [ ] 4.4 Implement `set_wall_clock`, restored temporary limits with `set_at_unix_s` plausibility, the "unknown expiry ⇒ lower" rule, settings clamping and `settings_rev` (D7, D9); verify scenarios "Temporary limit without a clock", "Restored before the clock is set", "Restored higher limit without a clock", "Clock set after the end time", "Clock earlier than the set time", "Restored mode Off", "Restored limit above the installer maximum", "Settings change survives event overflow" [L1]
- [ ] 4.5 Implement button ownership (D6): `request_feature(ButtonEnable, false)` once per generation when `$GE` shows 0x8000 clear, short press → `Pause`/`Resume` in Normal, reported only in Off, long press reported, `Warning(ButtonNotOwned)` on refusal; verify scenarios "Button disabled at sync", "Short press while charging", "Short press while paused by the button", "Short press in mode Off", "Long press", "Button cannot be disabled" [L1]

## 5. Run-state ownership (design D4, D5)

- [ ] 5.1 Implement transition-based attribution from `Snapshot::run_command` (`nova_paused`, `external_stop`, kept across `$AB` and state 0x00); verify scenarios "Local stop during charge", "State report before the pause reply", "Sleeping controller at Nova start", "Local stop survives a link flap", "Gate blip does not undo a local stop", "Controller reboot keeps a local stop", "Local resume ends the stop" [L1]
- [ ] 5.2 Implement `user_pause`, `user_resume`, the dwell from `gates_open_since_ms` and the `Start` policy (Hold/Unlock/Wake); verify scenarios "User pause", "User resumes an external stop", "Resume cancelled by a closing gate", "Resume after Off", "Automatic resume waits for the dwell", "Flapping gate", "Controller reboot during the dwell" [L1]

## 6. Cross-cutting verification

- [ ] 6.1 Add `Charger`-level proptests (random bytes, ticks, commands, wall-clock settings, fake-controller behaviours including `$AT`-before-reply ordering and large rx chunks). The oracle is the fake controller's ground truth, not the core's latches. Check: no `$SC n V` with n × 1000 above the latest `permitted_ma`; no `$FE` or `$SB` while Off, after an autonomous sleep not followed by a resume, or without a resume decision; pause target in every step while Off; event `seq` strictly +1 with drops counted; no panic. Verify scenario "Arbitrary control sequences" with ≥ 10 000 cases [L1]
- [ ] 6.2 Port `tests/end_to_end.rs` to drive `Charger` (user lowers the limit, controller reboot with boot lock on and off, restart while charging emits no `$FS`) and add F3 end-to-end cases: restart with the controller sleeping, then `$AB` (boot lock on: no `$SB`), then a 10 s cut; verify no `$FE`/`$SB` in any of them and no `$SC` above the permitted current [L1]
- [ ] 6.3 Add `crates/evse-core/examples/charger_host.rs` (std-only) and `tests/l2/charger_host.sh` modelled on `link_host.sh` (relay `--strict --augment`): resync → charge at 16 A; `SetMode(Off)` → `$FS` within 2000 ms and the simulator sleeping; `SetMode(Normal)` → `$FE`; limit 10000 mA → `$SC 10 V`; `inject esp $AN 0` → `$FS`, again → `$FE`; relay `reboot lock` → no `$FS`/`$FE` pair; `cut 10` → recovery without `$FE`. With `NOVA_L2_AUGMENT=0`, verify fail-closed (heartbeat gate: no `$FE`, no `$SB`, status reports the closed gate). Verify the script exits 0 in both modes and document it in `tests/l2/README.md` [L2]
- [ ] 6.4 Check whether the simulator HTTP API or the relay augmentation can put the EVSE to sleep by itself (autonomous-sleep stand-in) and whether the augmentation answers `$FF B`; add an external-stop step to `charger_host.sh` (no `$FE`/`$SB` after it, across `cut 10` and `reboot lock`) where possible, otherwise record the gaps in `tests/l2/README.md` and the emulation addendum §7. Verify the script or the recorded gaps [L2]
- [ ] 6.5 Build `evse-core` for a bare-metal target (e.g. `cargo build -p evse-core --target riscv32imc-unknown-none-elf`, installing the target with rustup if missing) and check no `alloc` use (`grep -rn "extern crate alloc" crates/evse-core/src` empty); verify both
- [ ] 6.6 Send the full diff (link and `charger`) to `safety-reviewer`; verify verdict OK (or FIX items resolved) before archive

## 7. Hardware verification (L3, human only: bench controller v9 and spare charger v8.2, never the production EmonEVSE)

- [ ] 7.1 On v9 and v8.2 with the button enabled: start Nova and verify `$FF B 0` is sent once and `$GE` then shows 0x8000; press the button during charge and verify `$AN 0` arrives, Nova pauses (`$FS`), and a second press resumes (`$FE`). Restore the button (`$FF B 1`, installer tool) to leave the bench as found [L3]
- [ ] 7.2 With a current-clamp meter, set mode Off during a 16 A charge: verify current < 0.5 A and relay open within 3 s of the command; set Normal and verify charging resumes at 16 A [L3]
- [ ] 7.3 Send `$FS` and record the order of `$AT FE` and `$OK` on the wire (design D5 attribution); then reboot the controller with Nova's pause in force (boot lock on) and verify no `$SB` until the dwell or a resume, then the frame order `$SC`, `$SB`, `$FE` and that charging starts (audit §3.6b) [L3]
- [ ] 7.4 Put the controller to sleep without Nova (button with `$FF B 1`, or the delay timer), then power-cycle the controller only: with the boot lock on, verify Nova sends no `$SB` until `Resume`; with it off (bench controller only, restored afterwards), record whether the controller restarts charging and Nova's resulting status [L3]

## Workflow follow-up

- Archive `m1-rapi-link-and-constraints` before this change: the `rapi-link` MODIFIED delta needs the base spec (`openspec validate` info message).
- Config/network change (plan M1 item 6): persist `UserSettings` when `settings_rev` changes, provide `ChargerConfig`, runtime reconfiguration, **SNTP** feeding `set_wall_clock` (owner: required).
- API change (plan M1 item 7): serialise `Command`, `Event`, `ChargerState`; non-retained commands; optional "set time" through `set_wall_clock`.
- `rapi-protocol` follow-up: add `$GD` (delay timer) to the codec and warn when the timer is enabled (design risk).
- Firmware integration (after the runtime decision): Embassy tasks and channels, watchdog, firmware L2 scenarios.
- M2 energy change: persist pause ownership so automatic modes survive a Nova restart; tune `resume_dwell_ms`.
- Archive after 6.6 and the L3 reports of group 7.
