# Design

## Context

- See proposal.md (Why). Builds on `m1-rapi-link-and-constraints`: `rapi::link::Link` (sans-IO, `set_target` with sync generation, `snapshot`, events, 10 s target TTL, read-verified `request_feature`) and `evse_core::constraints::resolve`. Its design D3/D8 and "Risks" list the follow-ups closed here: F3 (a resync sends `$FE` to a controller that went to sleep by itself), relay-cycle dwell for automatic resumes, temporary limit lost on reboot.
- The snapshot → `Inputs` glue currently lives in `crates/evse-core/tests/end_to_end.rs`.
- Runtime is provisionally esp-hal + Embassy (plan M1 note): network on core 0, link and control loop on core 1. Nothing here may assume async, threads, a clock source or an allocator.
- Architecture spec §4.2 (state / command / event), §4.4 (one command handler, report actual separately from requested, resync before publishing state), §5.2 (temporary limit must not be silently lost or extended across reboot), §21.3 item 5 (AND-ed gates), §21.3 item 8 (button).
- Controller facts used here (source level, v9 `843596c` unless stated; **not L3**):
  - `processCmd` sets `g_inRapiCommand`, and `RapiSendEvseState` is a no-op while it is set. The `$AT` caused by `$FS` is therefore sent at the end of `processCmd`, **after** the `$OK` (v9 `rapi_proc.cpp` l.249, l.943–952, l.1199; v8.2 `5a2cf42` l.243, l.863–866). The race is different: an `$AT` the controller sent before processing `$FS` can be received after Nova sent `$FS`. That `$AT` may be the trailing `$AT` of a previous `$SC` (l.952) or a B→C transition.
  - After a reboot with the boot lock on, the state is 0x00 until `$SB` (Init l.1135, `main.cpp` l.2507).
  - Only `$FD` disables (0xFF) (`rapi_proc.cpp` l.304); the local button toggles Sleep/Enable (`main.cpp` l.2135–2170).
  - With `ECF_BUTTON_DISABLED` 0x8000 set (`$FF B 0`, EEPROM; `J1772EvseController.h` l.91), a press is not acted on locally and is sent as `$AN 0` (short) / `$AN 1` (long) (`BtnHandler::ChkBtn` ≈ l.2175–2186; `RAPI_BTN`, `BTN_ENABLE_TOGGLE` in `open_evse.h` l.115, l.278).
  - Upstream WiFi firmware (`f3dea78f`, `src/lcd.cpp` ≈ l.180–186, l.984) sends `$FF B 0` at start and handles a short press as its manual start/stop toggle. Units that ran upstream therefore already have the button disabled.
  - `ButtonEnable` is already in the link's D10 table (flag 0x8000, both families). `$FF B` exists only when `BTN_MENU` is defined (`rapi_proc.cpp` l.318–321). `open_evse.h` l.270 has it commented out and l.373–375 undefines it without an LCD. The m328p PlatformIO env defines it (`firmware/targets/m328p/platformio.ini` l.61); the SAMD env does not. So `$FF B 0` can get `$NK`.
  - The delay timer boots the controller asleep. `EvseReset()` runs `RapiInit()` before `Init()` (`main.cpp` l.2427, l.2435). `Init()` force-sends `$AT 00` (l.1341), the timer's `Sleep()` sends `$AT FE` (l.1384), and `$AB` comes last (≈ l.1390). The wire order is therefore `$AT 00`, `$AT FE`, `$AB`.
  - `$AT 00` is force-sent only at boot and on a UL POST failure (l.1366). Ordinary `RapiSendEvseState` never sends 0x00 (`rapi_proc.cpp` l.1203).

## Goals / Non-Goals

**Goals:** one deterministic, host-tested object the firmware drives with bytes, ticks and commands; every `charge-control` and modified `rapi-link` scenario as an L1 test; the M1 boundary types the API and config changes will consume.

**Non-Goals:**
- Storage, transports, the serialisation format, and SNTP (an owner-confirmed dependency of the config/network change).
- Runtime reconfiguration of installer settings other than the maximum (D12): they apply at a Nova restart.
- Vehicle-connected detection while paused (vflags bit unverified).
- Long-press and multi-press gestures.

## Decisions

### D1. `Charger` owns the `Link`, in `evse-core::charger`
- One sans-IO composite: the runtime feeds bytes, ticks, commands and the wall clock; it writes frames and drains events. The core recomputes the target inside the same call, which D3 needs.
- `evse-core` takes runtime dependencies on `rapi` (already `no_std`, no allocator) and `heapless` (bounded queue, already in the tree). This amends prior D1: only `charger` imports `rapi`; `constraints` stays transport-free (checked by a grep in task 2.1), so OCPP profiles still enter as one more cap.
- Rejected: a separate `charger` crate (a boundary with one consumer, YAGNI). Rejected: core and link as two objects joined by runtime glue (the glue would own the ordering of D3 and be tested only in firmware).

```rust
impl Charger {
    pub fn new(cfg: ChargerConfig, settings: UserSettings) -> Charger;
    pub fn handle_bytes(&mut self, now_ms: u64, rx: &[u8]);
    pub fn handle_tick(&mut self, now_ms: u64);
    pub fn set_wall_clock(&mut self, now_ms: u64, unix_s: u64);
    pub fn command(&mut self, now_ms: u64, cmd: Command) -> Result<Accepted, Rejected>;
    pub fn poll_transmit(&mut self, now_ms: u64) -> Option<Frame>;
    pub fn poll_event(&mut self) -> Option<Event>;
    pub fn next_deadline_ms(&self) -> Option<u64>;
    pub fn state(&self, now_ms: u64) -> ChargerState; // Copy, stale flags computed at now_ms
}
```
- Every input call: feed the link → read the snapshot (levels) and drain link events (forwarding only) → build `Inputs` → `resolve` → decide the start policy (D5) → `link.set_target(Target { generation: snapshot.sync_generation, kind })`. The generation is always the snapshot's, so pre-sync targets are ignored by the link as before.
- `next_deadline_ms` = min of: the link deadline, the next 1000 ms refresh, the next reading expiry (state, controller maximum, cable cap), the temporary-limit end and the dwell end.
- Embassy: core 1 runs the loop; commands arrive through a channel from core 0; the runtime publishes `state()` and events. No locking inside the core.

### D2. Snapshot → resolver mapping moves into `charger`
- The test glue moves as is: `link_up = health != Down`, `controller_supported = health != Unsupported`, `heartbeat_available` from the snapshot, fault = state in 0x04..=0x0B or 0x0E..=0x11.
- Maximum ages are derived from `LinkConfig` polls (3 periods): state 3 × `status_ms` (15000 ms), controller maximum and cable cap 3 × `current_range_idle_ms` (90000 ms). No separate knob.
- `mode_off` from the mode. A user pause (D6) forces the target to pause after `resolve`; the resolver is unchanged. `user` comes from D7, with the "unknown expiry ⇒ lower" rule applied before the resolver.

### D3. The link chooses its next command when the frame is taken (`rapi-link` ADDED)
- Today `Link::handle_bytes` ends with `schedule()` (`crates/rapi/src/link/mod.rs`). A reply that ends a fault can therefore make the link pick `$FS` from the previous pause target before the core sees the new state: a relay cycle after every GFCI recovery, and the same lag for every gate change.
- Fix: scheduling moves into `Link::poll_transmit(now_ms)` (new `now_ms` argument: TTL, freshness and the reply timer start use it). `handle_*`/`set_target` only update state. The runtime loop is unchanged apart from passing the time. Existing scenarios keep their meaning.
- Also in the link: before `$FS` (except the immediate re-send after `$AB`, covered by the postcode rule of prior D8), a state reading older than `status_ms + reply_timeout_ms` (7000 ms) is refreshed with `$GS` first. `$FS` is dropped if that reading shows a fault, because `Sleep()` would overwrite the fault. When replies are on time, the threshold leaves no gap in the poll cycle and Off sends `$FS` within 2000 ms. A timeout of the command in flight can add one `$GS` round trip. A failed or refused `$GS` is retried at most once per 1000 ms, and meanwhile no `$FS` is sent. A dead link goes Down. A controller that answers `$GS` with a sequence-id `$NK` 3 times in a row is marked Unsupported, which closes the gate; otherwise it would never go Down and Off would never be sent.
- Reboot during a link cut (code review B1): `lock_released_seen` survives `Down`. A resync `$GS` that shows the boot lock again after it was seen released is a lost reboot (`ControllerRebooted { lost_notice: true }`, run command cleared, resync again). The other lost-reboot checks (voltage, elapsed time) are per boot and cannot see across a cut: `$SV` is re-sent by the resync.
- An encode error (unreachable by construction) counts as a failed attempt, so the normal retry and `Down` path applies instead of a busy loop.
- Rejected: re-feeding the link byte by byte, or "un-scheduling" a taken frame (more state, same effect).

### D4. Start policy is a core decision: `TargetKind::Run { current_a, start }` (`rapi-link` MODIFIED, closes F3)
- `enum Start { Hold, Unlock, Wake }`:
  - `Hold`: no `$SB`, no `$FE`;
  - `Unlock`: `$SB` allowed per "Boot lock is released last", no `$FE`;
  - `Wake`: `$SB`, then `$FE` once the `$SC` is applied, while the controller sleeps (0xFE) or was paused by Nova.
  - `Pause` never sends `$SB`. Nothing is sent to 0xFF or to a fault.
- The link no longer resumes on its own: the generation-start and implicit pause → run `$FE` are removed.
- One `$FE` per resume decision (code review S2, S3): after a `$FE` gets a final answer (`$OK` or `$NK`) with no active state since (`Snapshot::run_command`), no branch of the wake path sends another, across resyncs too, until the core sets a target not marked wake. A controller that answers `$OK` and stays asleep therefore gets one `$FE`, not one per `$GS` poll. A boot-lock release is a resume too: after a controller reboot (state 0x00), `$SB` would start a charge that was stopped. So it is gated by the same decision (review item 3).
- **Run-command level.** The snapshot gains `run_command: Option<RunCommand { op: Sleep|Enable, sent_at_ms, outcome: Pending|Accepted|Refused|Unconfirmed, active_after_outcome, not_asleep_after_outcome }>`.
  - It covers the current controller boot only. It is cleared on an `$AT` reporting 0x00 (the boot marker, which precedes `$AB`), on `$AB` and on a detected lost reboot. It is then set again by every `$FS`/`$FE`, including the post-`$AB` re-send and the post-resync `$FS`.
  - `active_after_outcome` counts only active states received after the final reply, or after the last failed attempt. An `$AT` already in flight when `$FS` left therefore does not count.
  - `not_asleep_after_outcome` (task 6.7) counts, under the same timing rule, any state other than 0xFE, 0x00 included. Only the attribution of a sleep to a `$FS` uses it (D5). It is a separate field so that task 6.7 leaves the `$FE` path (one `$FE` per decision, `enable_spent`, which keeps `active_after_outcome`) unchanged. Using it there would make no reachable difference today: a `$FE` answered under the boot lock (a reboot Nova did not see) leaves the controller in 0x00, but the `$GS` that reads that 0x00 also shows the lock after it was seen released, a detected reboot that clears the run command (test `enable_answered_under_the_boot_lock_meets_no_0x00_reading_of_the_same_boot`; the swap survives the whole suite, 10 000 proptest cases included).
  - It is a level, so it survives event-queue overflow (one large rx chunk can overflow the 16-entry link queue). It replaces the `RunStateApplied` event of the first draft.
  - The link keeps its per-generation `run_applied` bookkeeping for `$FS` re-sends unchanged.
- Rejected:
  - two bools `wake`/`hold` (an invalid combination);
  - a one-shot `request_resume` (two paths to `$FE`);
  - the core sending "pause" for an external stop (the link would fight a local resume).

### D5. Run-state ownership in the core
Latches change only on **transitions into 0xFE** and on later observations. A first reading with no known previous state counts as a transition: at Nova start, and after a reboot whose `$AT 00` was lost (`ControllerRebooted`, or a reboot the link detects). Such a first reading of 0xFE is always external, whatever the run command (code review C8):
- **Attribution of a transition into 0xFE.** The stop is Nova's if `run_command` (current controller boot) is a `$FS` that is pending, or is unconfirmed or accepted with `not_asleep_after_outcome = false`. A state other than 0xFE read after the outcome means a later sleep is external: after a failed `$FS` it shows the controller did not sleep from it, and after an accepted one it shows the controller left that sleep (task 6.7: a press wakes a boot-locked controller into 0x00, a second press sleeps it again). That 0x00 cannot come from a reboot Nova saw: `$AT 00` and a detected lost reboot clear the run command first. Nor from Nova's own resume, because `$FE` and `$SB` replace the `$FS` or are not run commands. A `$FS` is not re-sent on a 0x00 reading (only on an active one), so no later `$FS` of Nova's is misread. This covers the real order (`$OK`, then `$AT FE`), a trailing `$AT 03` received after `$FS` left, the robustness case of `$AT FE` before `$OK`, and a lost reply. A `$FS` lost on a cut line followed by an autonomous sleep or a local button press reads the same as a lost reply, so it is attributed to Nova too (the delay-timer residual risk and "Residual risk: a local stop while Nova's `$FS` is unsettled" below). Any other transition latches `external_stop`. That includes the first observation at Nova start (Q1) and a controller booting asleep under its delay timer: the boot's `$AT 00` already cleared the previous `$FS`. It also includes the first state read after a reboot whose `$AT 00` was not seen: a sleeping controller then cannot be told apart from a delay-timer boot, even if the re-sent `$FS` was accepted, so it reads as external (the conservative side: only a resume decision ends it, a `Resume`, a press or Off → Normal; seen at L2, where the relay's `reboot` leaves the simulator asleep).
- **Link cuts (code review B1).** The previous state and the run command are kept across `Down` and the resync: the latches describe the controller, not the line, so a resync does not turn Nova's own pause (Off, gate, user) into an external stop. They are reset only by a controller reboot: `$AT 00`, `$AB`, or a lost reboot the link detects (`ControllerRebooted { lost_notice }`, which clears the run command and makes the next observation one with no known previous state).
- **Sleep reported while the link is down (task 6.7).**
  - While the link is down, only an unsolicited `$AT` can arrive (the probe `$GV` changes nothing). The controller sends one only for a change of its own: `RapiSendEvseState()` is not forced and compares state, pilot, capacity and flags with the last one sent.
  - An `$AT FE` received then means the controller slept by itself during the cut, even if Nova's last reading was 0xFE already. Examples: a press after an unseen reboot, including one Nova cannot detect at all because the boot lock was never seen released.
  - It latches `external_stop` and cancels a pending resume as soon as it is received, whether or not the resync then detects a reboot.
  - Exception: Nova's own `$FS` was still unsettled when the link dropped (pending, or unconfirmed with no other state read since, the `active_after_outcome` timing rule). Then it reads as that `$FS` with its reply lost ("Attribution" above).
  - The rule is limited to `Down`. While `Syncing`, the resync's own `$SC` to a sleeping controller gets a trailing `$AT FE` (v9 `processCmd()` sends one after every command), which says nothing about a sleep.
  - Known false positive, on the conservative side: a vehicle plugged or unplugged while the controller sleeps also sends an `$AT FE` (v9 `Update()`, flag `ECVF_EV_CONNECTED`). If that `$AT` reaches Nova while the link is down, a Nova pause becomes "paused externally" until a resume. The controller stays asleep across unplug and replug, so the false external stop lasts too: scheduled or Normal charging stays held until a manual resume or Off → Normal (accepted by the owner, 2026-12-10).
  - Without such a reading the latches are unchanged: a resume accepted before or during the cut still stands if the controller comes back awake.
- **Residual risk: a reboot unseen during a cut.** With the boot lock enabled, the link detects it at the resync (lock shown again after it was seen released, D3), so a delay-timer sleep entered by that boot is an external stop. With the boot lock disabled nothing on the wire tells it apart: if the controller reboots during the cut into a delay-timer sleep while Nova's pause was in force, the sleep reads as Nova's pause, and Nova may end it after the dwell or on Normal. The window is the cut itself (≥ 3 failed attempts, about 6000 ms, before `Down`). The effect is the one already listed for the delay timer ("a dwell resume of a Nova pause can override its window"): a charge outside the timer window, at the permitted current, with every gate and the controller's own safety checks in force. No current above the permitted one, no `$FE` to a fault.
- **Residual risk: a local stop while Nova's `$FS` is unsettled.** With the button not owned, a short press that sleeps the controller while Nova's latest `$FS` of the current boot is pending (a press racing it on a live line) or unconfirmed (lost on a cut line, or its reply lost), with no state other than 0xFE read since, cannot be told apart on the wire from that `$FS` taking effect. It is attributed to Nova and reported as "paused by Nova". Nova may then end it whenever it would end its own pause (Off → Normal, the gate that caused the `$FS` reopening, a dwell resume), without a resume command. The window runs from that `$FS` to the first state other than 0xFE read after it. Effect: a charge the user stopped locally restarts at the permitted current, with every gate and the controller's own safety checks in force; no `$FE` to a fault. With the button owned (`$FF B 0`), presses arrive as `$AN` and the case does not arise. Checked at L1 (`charger_invariants.rs`, `regression_press_right_after_a_lost_user_pause_is_attributed_to_nova`).
- **Unconfirmed wake.** From the moment Nova's `$FE`, or the `$SB` that releases the boot lock, is taken until a state reading arrives with no `$FE` pending, the relay may be closed even though the last known state is 0xFE or 0x00 (late `$AT`). A reboot, a noticed `$AT 00` (even one that repeats a last known 0x00), a first reading of 0xFE, or a `$FS` in that interval counts as one from state 0x03 for the minimum off time (D11): the controller may have closed and opened its relay between two readings.
- `nova_paused`: set by a Nova-attributed transition, or when Nova's `$FS` is accepted while the controller already sleeps and no external stop is latched. Cleared by an active state (0x01–0x03) received after the `$FS` outcome, and by a final answer (`$OK` or `$NK`) to Nova's `$FE` (code review S2): the decision is spent. If the first state read after that answer is still 0xFE, `external_stop` is latched: the status is already "paused externally" (D9 rule 3), and the spec "Pause ownership survives a link cut" lets only a new resume end it, so neither a Nova pause taken on top of it nor its dwell may resume it (proptest seed of the 6.6 verification: a wake and a local sleep both unseen during a cut). Off → Normal is such a new resume since the owner reversed Q1 (2026-12-13). With that reversal `nova_paused` is still not set when the `$FS` of Off is accepted over a latched external stop: the Off → Normal that follows ends the stop as a resume, so the latch does not need to change hands.
- `external_stop`:
  - cleared by an observed active state or an accepted resume decision: a resume command, a short press that resumes, or a real Off → Normal (owner decision 2026-12-13, reverses Q1), each only when every gate other than Off is open at that moment, and for Off → Normal also not on a controller read as disabled (0xFF, where `Resume` is refused);
  - a resume decision that ended it and is dropped before its `$FE` is taken (a closing gate, Off, a pause, a hold of a button resume) latches it again (`resume_ends_stop`, safety review of the Off → Normal change, 2026-12-13): otherwise a cancelled deferred resume would leave a sleeping controller with nothing holding it, and a later reboot into the boot lock would be released. A `$SB` taken does not settle it (a released lock wakes no sleeping controller); a `$FE` taken does, and its outcome rules apply (one `$FE` per decision);
  - never cleared by a `SetMode(Normal)` that does not leave Off (a replay, or Normal already in force): an external stop is respected as long as nobody touches the mode;
  - Nova never mirrors an external stop into the persisted mode (no automatic Off): the controller's delay timer wakes by itself, and an Off would re-pause it;
  - not cleared by a Nova pause on top of it, and not by a controller reboot (0x00 clears neither latch);
  - because it latches only on a transition, a resume that clears it is not re-latched by the controller still being at 0xFE.
- `user_pause` and `user_resume` are one transient `UserIntent { None, Pause, Resume }` (exclusive by construction).
- `user_pause` (D6):
  - set by a pause command or a short press;
  - cleared by a resume, by Off → Normal, and by a Nova restart (not persisted);
  - also cleared by the wake itself (0xFE → active, seen while the link stayed up) that follows an accepted `$FS` of the current controller boot, but only when `button_owned` is false and no debug-console `$FE` may explain it (taken, and no state read after its exchange ended: `m1-debug-console` D6, L3 regression 2026-12-16). That is a local resume, which a transient user pause yields to. Later active readings do not count: a pause taken after the wake (e.g. during a cut, when no new `$FS` replaces the run command) must survive them (proptest seed of the 6.6 verification). A wake first seen after a cut does not count either: it may be a reboot unseen with the boot lock disabled.
  - otherwise (button owned, so the wake comes from the delay timer; or after a reboot with the boot lock disabled) the pause target stays and the link re-pauses. Off always re-pauses.
- `user_resume`:
  - set by an accepted resume, by a short press that resumes, or by a real Off → Normal, and only when every gate is open at that moment (for Off → Normal also not on a controller read as disabled; with a gate closed Off → Normal only ends a user pause, and an external stop stays). Each of these also clears a latched external stop;
  - cancelled by a closing gate, a new external stop, a pause or Off;
  - consumed when an active state is observed or `$FE` gets a final answer.
- **Dwell.** `gates_open_since_ms` is the last time all gates (except mode Off) reopened. The dwell is satisfied when `now − gates_open_since_ms ≥ resume_dwell_ms` (default 30000, `ChargerConfig`). It only delays resumes; closing gates pause at once.
- `resume = Normal ∧ gates open ∧ ¬user_pause ∧ ¬external_stop ∧ fresh state ∧ (user_resume ∨ (nova_paused ∧ dwell))`.
- Start policy:
  - `Wake` if `resume`;
  - otherwise `Hold` if `external_stop ∨ nova_paused ∨ user_pause`;
  - otherwise `Unlock`. This is the normal case, e.g. a controller reboot mid-session once its minimum off time has passed (D11).
- Status: 0xFE, or 0x00 under `Hold` → `Paused { by }` per D9. 0x00 under `Unlock` or `Wake` (boot lock about to be released) → Unknown. 0xFF → `Disabled`.

### D6. Modes, pause/resume commands and the controller button
- `enum Mode { Normal, Off }`. Off sets `mode_off` in the accepting call, so the pause target reaches the link at once. While synced and not in a fault, `$FS` is a class-3 command (≤ 2000 ms). During a fault the link sends nothing, and `$FS` follows the fault's end because the target stays pause (D3).
- Off is authoritative: a controller that becomes active while Off is paused again by the link's `$FS` re-send (≤ 1000 ms).
- Explicit `Pause`/`Resume` commands rather than overloading `SetMode(Normal)` (review item 2). `SetMode` stays a pure, persisted, idempotent setting. `Pause`/`Resume` are transient actions that are never persisted, so a replayed `SetMode(Normal)` cannot undo a later stop. In M1 the UI's primary action maps to them; Off stays the persistent "do not charge".
- **Off → Normal (owner decision 2026-12-13, reverses Q1).** A real change from Off to Normal is a resume decision like `Resume`, an external stop included, when every gate other than Off is open and the controller is not read as disabled. It is never refused: inside the minimum off time it is deferred (D11). A `SetMode(Normal)` while Normal is in force changes nothing, so an external stop holds as long as nobody touches the mode. Nova never writes Off by itself to mirror an external stop (rejected: it would fight the controller's delay timer, which wakes by itself and would be re-paused). Reason: after an ESP-only reboot (OTA, watchdog, a supply blip of the Wi-Fi module) over a sleeping controller, Normal never resumed and Off → Normal, the gesture users try first, did not help either (bench report 2026-12-13, L3). Accepted risks: Off → Normal overrides the controller's own delay timer and a stop made by another firmware, unit or local button, also when an automation replays Off then Normal; every gate, the minimum off time and the controller's own safety checks still apply, at the permitted current. Forward note for the transports (MQTT, Home Assistant, `m1-api-v1` and later): a retained or replayed `SetMode(Normal)` delivered after a Nova restart with Off persisted is a real Off → Normal and would resume an external stop. Those paths must not replay mode commands (D8 already requires non-retained commands) and need a guard when they land.
- **Button (owner decision, replaces Q3).**
  - Nova owns the button like upstream. After each `Synced`, if `$GE` shows 0x8000 clear, the core calls `request_feature(ButtonEnable, false)` once per generation. The write is read-verified and touches EEPROM only on change; `B` is not a safety letter.
  - Link `Button { long_press: false }` in Normal:
    - `Pause` in states 0x02/0x03;
    - `Resume` in any paused or held state: 0xFE, held 0x00 after a reboot, Nova pause in a dwell or behind a closed gate. A resume refused by a closed gate yields an event;
    - in state 0x01, in a fault (0x04–0x11) or in 0x00 under `Unlock` the press is only reported.
  - In Off, a short press is only reported ("Off is authoritative"). A long press is only reported in M1.
  - A refused (`$NK`, e.g. a build without `BTN_MENU`) or failed `$FF B 0` emits `Warning(ButtonNotOwned)`. A press then sleeps the controller locally and the external-stop path applies.
  - Accepted risk (owner to confirm): `$FF B 0` persists in EEPROM, so while Nova is down or hung the button does nothing. The only local stop is then unplugging, as with upstream firmware.
  - `external_stop` therefore covers autonomous sleeps: the delay timer, a button Nova could not take over, or another firmware.
  - Button events travel through the lossy link queue: a dropped press is a press the user repeats.
- Later modes (Solar, Scheduled) add variants and resolver inputs; Boost is a command (spec §5.1).

### D7. User limit and wall clock
- Commands: `SetPermanentLimit { limit_ma }`, `SetTemporaryLimit { limit_ma, duration_s }`, `ClearTemporaryLimit`. Range 6000 mA ..= installer maximum; duration 60..=86400 s.
- A temporary limit needs the wall clock (`set_wall_clock`, from SNTP in firmware, owner decision Q2). It is stored as `TemporarySetting { limit_ma, set_at_unix_s, until_unix_s }` (persisted), plus its monotonic image `until_ms`, which the resolver uses and which is immune to later clock jumps. Without a clock the command is refused (`ClockNotSet`).
- Restored temporary limit:
  - above the permanent limit (a boost): dropped at the restart, `settings_rev` + 1 (config safety review). Its monotonic end would be fixed from the first plausible clock sample, and a plausible but wrong SNTP time could extend it by up to 86400 s; a dropped boost is the safe reading;
  - until a plausible clock is known, the resolver gets `permanent = min(permanent, temporary)` and no temporary limit;
  - a clock is plausible for the record when it is ≥ 2026-01-01 (1767225600) and ≥ `set_at_unix_s`;
  - once one is known: end passed ⇒ dropped; otherwise `until_ms = now_ms + remaining`, with remaining capped at 86400 s (corrupt record). Never extended, never silently raised (spec §5.2).

### D8. Commands and rejections
- `enum Command { SetMode(Mode), SetPermanentLimit{..}, SetTemporaryLimit{..}, ClearTemporaryLimit, Pause, Resume }`.
- `Accepted { settings_rev: u32 }`. `Rejected::{ LimitOutOfRange { min_ma, max_ma }, DurationOutOfRange { min_s, max_s }, ClockNotSet, ModeOff, GateClosed(Gates), ControllerDisabled, TooSoon { retry_after_s } }` (`TooSoon`: D11).
- Settings commands are idempotent (each sets a value). `Pause` in Off and `Resume` with nothing to resume are accepted no-ops. Transports must not retain or replay commands (MQTT non-retained, plan M3).
- Accepted means "intent recorded and applied to the target"; confirmation is the controller state (spec §4.4).

### D9. Canonical state, units and boundary types
- `ChargerState` fields:
  - `seq`, `link` (Syncing / Up / Down / Unsupported);
  - `status`: Unknown / Disconnected / Connected / Charging / Paused { by } / Disabled / Fault { state };
  - `settings: UserSettings`, `settings_rev: u32`;
  - `permitted_ma`, `binding: CapSource`, `closed: Gates`, `requested: ControllerTarget`;
  - `controller_capacity_ma`, `measured_current_ma`, `voltage_mv`, `session_energy_wh`, `temperature_dc`, each `Option<Value<T>> { value, observed_at_ms, stale }`;
  - `resume_at_ms: Option<u64>`, `button_owned: bool`, `events_dropped`;
  - `pause_confirmed_at_ms: Option<u64>` (added for the `m1-api-v1` factory reset, its safety review S1): when the latest state reading was received, if it shows the controller asleep (0xFE) and came, in wire order, after the controller accepted Nova's latest run command of this controller boot, a `$FS`. `None` while a `$FS` or `$FE` waits for its answer, before a reading follows the answer, or once a later reading is not asleep. The status alone cannot prove a stop: with mode Off it says "paused" from a 0xFE read before a `$FE` that is waking the controller.
- `Paused { by }` (code review S1), first match:
  0. `Nova(Resuming)`: sleeping (0xFE) after Nova's `$FE` was answered `$OK`, until the next state reading (safety review 6.6 item 4). The reply comes before the `$AT` of the wake, so `External` would flash on every resume; the next reading decides (active, or still asleep → `External` per rule 3);
  1. `External`: an external stop is latched (even with a Nova pause);
  2. `Nova(ModeOff)`, then `Nova(UserPause)`, then `Nova(Gate)` while a gate other than Off is closed;
  3. `External`: sleeping (0xFE) with no Nova pause and no pending resume. Nothing of Nova's holds it and only a resume decision ends it (`Resume`, a press, Off → Normal), e.g. a resumed external stop whose resume a closing gate cancelled before `$FE`, or a `$FE` the controller refused. `Unknown` was rejected: the state is known and stable, and `Unknown` already means "no fresh reading";
  4. Nova's pause waiting for the dwell → `Nova(Gate)`, or for the minimum off time → `Nova(MinOffTime)`, whichever ends later. `MinOffTime` also covers a controller held in 0x00 only by the window (power-on with the boot lock, a Nova restart);
  5. otherwise `Nova(Resuming)`: the resume is decided and `$FE` not answered yet.
- `PauseCause = { ModeOff, UserPause, Gate, MinOffTime, Resuming }`, `PausedBy = { External, Nova(PauseCause) }` (the API mirrors them).
- `resume_at_ms`: in Normal with every gate open, no user pause and no external stop, when a resume is pending (`user_resume`, `nova_paused`, or 0x00 held only by the window): the end of the minimum off time, and for Nova's own pause without a resume decision the later of it and the dwell end; `None` when already due.
- **Persistence reads the state, not events (review item 4).** The config layer persists `settings` whenever they differ **in value** from the last settings it stored (`m1-config` D6). `settings_rev` is a change hint for clients only, so it may restart from 0. A dropped `Settings` event cannot lose a lowered limit or Off.
- `ChargerConfig { installer_max_ma, link: LinkConfig, resume_dwell_ms }` is read by the core and owned by the config change.
- `UserSettings { mode, permanent_ma, temporary: Option<TemporarySetting> }` is persisted by the config change. Defaults: Normal, the installer maximum, no temporary limit. A user pause is not part of it.
- All types are `Copy`, fixed size, integer units, no `String`/`Vec`, no allocator, no serde now. The API change adds serialisation without changing them. No legacy OpenEVSE field names.

### D10. Events
- `Event { seq: u32, at_ms: u64, kind: EventKind }`. Kinds:
  - `Status(ChargeStatus)`, `Limit { permitted_ma, binding }`, `Gates(Gates)`, `Settings(UserSettings)`, `Link(LinkStatus)`;
  - `ControllerRebooted { lost_notice }`, `HeartbeatMissed { while_away }`, `ControllerFault(..)`;
  - `Button { long_press, action }`;
  - `Warning(..)`: safety check disabled, untested controller, target stale, boot lock refused, settings clamped, button not owned.
- Emitted on change only. Measurements are read through `state()`, so the telemetry rate is the API's choice.
- Queue of 32 (`heapless::Deque`), drop-oldest with a counter.

### D11. Minimum off time before any resume (safety review of `m1-api-v1`, item 6)
- User level is open on the LAN (`m1-api-v1` Q1), and an explicit resume skips the dwell (D5). Without a bound, any LAN client could cycle the relay under load through Pause/Resume or Off/Normal.
- Rule: the core keeps the start of an off window, kept across controller reboots. No `$FE`, and no `$SB` that ends a held pause, is allowed before window start + `MIN_OFF_MS`. `MIN_OFF_MS` = 30000 (owner decision 2026-12-17, down from 60000), a constant, not configurable in M1. The rule covers every path: API, button, mode change and automatic resume. Pausing never waits.
- Window start (safety re-review amendments A and B), the latest of:
  - the Nova start time, so a Nova crash or restart cannot shorten the bound;
  - the send time of a `$FS` taken while synced and while the last known state was 0x01–0x03 (from `Snapshot::run_command`). State A counts (safety review 6.6 item 3): the vehicle may have been plugged in and the relay closed since the last reading;
  - an observed 0x02/0x03 → 0xFE transition;
  - a controller reboot (`$AT 00`, `$AB`, or a lost reboot the link detects) when the last known state was 0x02/0x03 (safety review 6.6 item 1, owner decision Q5 option A): the reboot opened the relay, so a supply that resets the controller at every relay closure cannot cycle the contactor faster than once per 30 s. A charge interrupted by a controller reboot resumes 30000 ms later; status `Nova(MinOffTime)`;
  - a `$FE` or `$SB` not yet followed by a state reading (D5 "Unconfirmed wake") counts as state 0x03 for the two rules above (`$FS`, reboot).
  A `$FS` sent while the last known state was 0x00 or 0xFE does not restart it: the post-`$AB` re-send after the `$AT 00` boot report, and the per-generation `$FS` to a controller already sleeping. Otherwise a link resyncing less than 30 s apart would defer a resume forever.
  The post-`$AB` re-send does restart it when the `$AT 00` boot report was lost and the last known state was 0x02/0x03 (coordinator decision after the code review, the more conservative reading: Nova cannot tell when the controller stopped). The taken `$FS` is recognised from the frame itself.
- Inside the window `Unlock` is downgraded to `Hold` (amendment B): after Nova's `$FS`, a controller reboot can come before any transition into 0xFE latched `nova_paused`, and releasing the boot lock would then close the relay within seconds.
- A controller reboot from 0x01 or 0xFE does not start the window: the relay was open. A reboot detected (`$AB` or a lost reboot) while the last known state is 0x00 does (round 5 of `m1-debug-console`, coordinator decision 2026-12-14, from proptest seed "SB at 120000 within the minimum off time from 60250"): 0x00 may be `Enable()`'s phase (v9: 0x00 for 250 ms, then the relay closes), e.g. after a `$FE` sent by a previous Nova run, and the closure and the reboot can both fall in a cut. Cost: a second reboot seen from 0x00 (a boot-locked controller rebooting again) delays `$SB` by up to 30 s. Repeated 0x00 readings do not restart it, only a detected reboot.
- Power restore (owner decision Q5, option A): the window from Nova's start also applies when the controller boots at the same time with its boot lock, so charging resumes ≥ 30000 ms after every Nova start. This protects the contactor and the vehicle when power returns unstably (repeated micro-cuts), in the spirit of post-outage start delays (e.g. the UK smart-charge rules use a randomised delay). Cost: about 30 s per outage. The status shows `Nova(MinOffTime)` with `resume_at_ms`.
- Paths:
  - `Resume` inside the window is refused with `TooSoon { retry_after_s }`; the API returns 409.
  - A short press that would resume emits `Button { action: ResumeRefusedTooSoon }`.
  - `SetMode(Normal)` from Off is a setting, so it is accepted. Its implied resume is deferred until the window ends, and `resume_at_ms` shows when.
  - Automatic resumes already wait `resume_dwell_ms` (30000) from the reopening of the gates, which is never before the pause. The rule makes the bound independent of later dwell tuning.
- Why 30000 ms (owner decision 2026-12-17, "je pense qu'on peut garder 30s pour 1 2 et 3": manual resumes, the automatic dwell and the hold after every Nova start or controller reboot; it was 60000 ms, and 60 s felt too long after a pause):
  - it bounds hostile cycling to ≤ 2880 relay operations a day. Contactor electrical life is typically ~10^5 operations (catalogue class figure, unverified for the controller's relay), so an attack needs months and stays visible;
  - it matches the automatic dwell, so users see one rule;
  - a human correcting a mistaken pause waits ≤ 30 s, with a countdown.
- Upstream has a 600 s minimum *charge* time, but only for solar divert (audit §2.2), and no off-time bound on manual paths (unverified). Some EVs stop accepting a charge after repeated interruptions (anecdotal, unverified), which is another reason to bound cycling.
- Rejected:
  - an API rate limit (the button and future MQTT would bypass it);
  - a per-client limit (IP addresses are a weak identity on a LAN);
  - a minimum on-time (pausing must never wait).

### D12. Installer maximum changed in place (`m1-api-v1` review item 7)
- `Charger::set_installer_max(now_ms, max_ma)` replaces the "rebuild the `Charger`" path for the installer maximum. Latches, the user pause and the dwell are kept.
- In the same call it updates `ChargerConfig.installer_max_ma`, clamps the permanent and temporary user limits into 6000..=max (`settings_rev` + 1 and a `SettingsClamped` warning when a value changes) and recomputes the target. A decrease is therefore the next control frame; an increase passes through every cap.
- `0` (and any value < 6000) is accepted. It closes the gate "installer configuration invalid", user limits are clamped to 6000 mA, and nothing panics. `Charger::new` accepts it too (`m1-config` fresh unit).
- Because latches are kept, a unit commissioned with a vehicle plugged in (maximum 0, then set) has `nova_paused` from the pause the closed gate caused: charging starts after the 30 s dwell once the maximum is set (accepted).
- No other `ChargerConfig` field is changed at run time in M1: the heartbeat interval is not exposed, and the voltage applies at a Nova restart. `seq` keeps counting, so a WebSocket client that sees a gap re-reads the state, whose `seq` is the last event. Events are for display and forwarding only: no core decision and no persistence depends on them (D4, D9).

### D13. Firmware integration notes
- `Charger` is about 3 KB (link, snapshot, queues): place it in a `static` (`StaticCell`) owned by the core-1 task, not on a task stack.
- After every input call (`handle_bytes`, `handle_tick`, `command`, `set_wall_clock`, `set_installer_max`), call `poll_transmit(now_ms)` until it returns `None`, writing each frame at once; then drain `poll_event`.
- `next_deadline_ms()` may already be due (a frame is ready): call `handle_tick`/`poll_transmit` at once rather than sleeping.
- `observed_at_ms`, `resume_at_ms` and `Event::at_ms` are in the runtime's monotonic milliseconds: convert them to wall-clock time at the API edge. Every deadline saturates at `u64::MAX`.

## Failure modes

| Failure | Detection | Behaviour |
|---|---|---|
| Stale state reading (noisy link, not yet down) | age > 15000 ms | fault gate closed → pause, but the link re-reads `$GS` before `$FS` (D3); status Unknown; resume only when fresh and after the dwell |
| Link down | `Health::Down` | comms-loss cap 6 A (controller heartbeat fallback); status Unknown; commands accepted and applied at the next resync; Off cannot be enforced until then; latches and the run command kept, so the pause owner is unchanged after the resync |
| Controller reboot during a link cut | resync `$GS` shows the boot lock after it was seen released | lost reboot: run command cleared, next observation has no previous state (a sleep is external); from 0x02/0x03 the minimum off time starts at the detection. Boot lock disabled: undetected (D5 residual risk) |
| `$FE` answered `$OK` (or `$NK`) and the controller stays asleep | run command `$FE` final, first reading after it still 0xFE | one `$FE` per decision; Nova's pause and the resume decision are spent; external stop latched, status paused externally until a new resume decision (`Resume`, a press, or Off → Normal; a Normal that does not leave Off does not end it) |
| `$AT` sent before `$FS` was processed but received after it (trailing `$AT` of `$SC`, B→C); `$AT FE` before `$OK`; `$FS` reply lost | `run_command` pending/unconfirmed/accepted, `not_asleep_after_outcome` | attributed to Nova (D5), not an external stop |
| Boot-locked controller paused by Nova: a press wakes it into 0x00, Nova reads it, a second press sleeps it | `run_command` `$FS` accepted, `not_asleep_after_outcome` set by the 0x00 | external stop (D5, task 6.7); a Normal that does not leave Off does not resume it; a resume or Off → Normal does |
| Press on a boot-locked controller with nothing on the wire (`Enable()` into 0x00 sends no `$AT`; `Sleep()` from 0x00 whose `$AT` repeats the last one sent), in the same instant as Nova's resume (`$SB`, `$FE`) | nothing until the next `$GS` poll | accepted race (task 6.7), bounded by the `$GS` period (5000 ms): Nova's command may cross the press, as when the user presses just after it. The next `$GS` shows the sleep: a 0x00 → 0xFE transition after Nova's `$FS` outcome is an external stop (D5), and no further `$FE` is sent (test `sb_crossing_a_silent_button_sleep_is_followed_by_no_fe`) |
| Quick double press on a boot-locked controller held by Nova's pause: a wake into 0x00, then a sleep back to 0xFE, both silent, within one `$GS` period | none: no `$AT`, and the next `$GS` reads 0xFE as before | Nova sees no transition into 0xFE and keeps "paused by Nova"; a later Normal or schedule resume sends `$SB`/`$FE`. Accepted by the owner (2026-12-10): the net effect of a double press is no change, and it cannot be told apart on the wire |
| `$AT FE` received while the link is down (a sleep of the controller's own, after a reboot Nova may never detect; or a plug change while asleep) | state reading 0xFE with health `Down`; `run_command` not an unsettled `$FS` | external stop, pending resume cancelled (D5, task 6.7); an unsettled `$FS` of Nova's explains it instead. Plug change: a false "paused externally" (conservative) that lasts across unplug and replug, since the controller stays asleep; scheduled or Normal charging stays held until a manual resume or Off → Normal (accepted by the owner, 2026-12-10) |
| Controller boots asleep (delay timer) | `$AT 00` (clears `run_command`), `$AT FE`, `$AB` | external stop |
| Controller refuses `$GS` repeatedly | 3 consecutive sequence-id `$NK` | Unsupported → gate closed |
| Nova down or hung with the button owned | — | the button does nothing (`$FF B 0` is in EEPROM); the only local stop is unplugging; the controller is at 6 A after the heartbeat interval (accepted risk, owner to confirm) |
| Nova restart (crash, OTA) | new `Charger` | no target before sync (no `$FS`/`$FE` pair); a sleeping controller is an external stop (Q1); user pause lost (the controller stays asleep as an external stop); settings from the config layer |
| Power cut (Nova and controller restart together), boot lock enabled | new `Charger`, state 0x00 locked | a user pause is lost: the controller boots awake and locked, nothing holds it, and Nova releases the lock 30000 ms after its start, so charging resumes then (safety review 6.6 item 5, owner decision Q5 option A). Only mode Off persists across a power cut; a user who wants no charge after an outage sets Off. Solar mode (M2) will need pause ownership persisted |
| Installer maximum changed | `set_installer_max` (D12) | in place: latches kept; a decrease is the next control frame; user limits clamped. Other installer values apply at a Nova restart (`m1-config`, `m1-api-v1` D3) |
| Hostile or repeated pause/resume (API, button) | off window (D11) | no `$FE`/pause-ending `$SB` within 30000 ms of the last relay opening by Nova or of Nova's start, and `Unlock` held as `Hold` meanwhile: ≤ 1 relay cycle per 30 s |
| Controller reboot | `ControllerRebooted`, state 0x00 | latches kept; `Hold` keeps the boot lock while stopped or the dwell runs; mid-charge (from 0x02/0x03, no latch) the minimum off time starts at the reboot, so `Hold` keeps the lock 30000 ms, then `Unlock` resumes (D11). The link re-sends the target at once: `$SC n V`, or for a pause `$FS` then `$SC 6 V`, since the reboot reset the current to the EEPROM maximum and a controller that wakes by itself before Nova sets it then runs at the comms-loss value (safety review 6.6 item 2, `rapi-link` MODIFIED "Controller reboot is handled immediately") |
| Controller reboot, boot lock disabled | `$AB` | the controller restarts on its own; an observed active state then ends a latched stop (controller behaviour; "boot lock disabled" warning already shown) |
| Controller fault, then recovery | fault state | link sends nothing in fault; on recovery D3 lets the core's run target win: no `$FS`; Off: `$FS` right after the fault ends |
| Autonomous controller sleep (delay timer, button not owned) | transition into 0xFE without a Nova `$FS` | external stop: no `$FE`/`$SB` through resyncs, link flaps, gate blips, reboots; ends on an active state or a resume decision (Off → Normal included, owner 2026-12-13) |
| Delay timer configured on the controller | (not read: codec lacks `$GD`) | its sleeps latch external stops; a dwell resume of a Nova pause can override its window, because `Sleep()` while asleep is a no-op without `$AT` (risk); so does a user's `Resume` or Off → Normal (accepted by the owner, 2026-12-13) |
| Button press lost (link queue overflow) | counter | the press has no effect; the user presses again |
| `$FF B 0` refused (no `BTN_MENU`, e.g. SAMD/no-LCD builds) or failed | `FeatureDone` | `Warning(ButtonNotOwned)`; local presses act locally → external-stop path; a local resume ends a user pause; retried at the next sync |
| Local resume while Off | active state while target pause | `$FS` within 1000 ms |
| Gate flapping | gate changes | pause at once, resume after the dwell: at most one relay cycle per dwell |
| Clock missing or implausible | no or bad `set_wall_clock` | temporary limits refused; a restored one applies as the lower limit |
| Corrupt restored settings | range check | clamped to 6000 mA..=installer maximum, `settings_rev` incremented, warning |
| Restored temporary boost, wrong SNTP time | temporary above permanent at restart | boost dropped at restart, `settings_rev` incremented |
| Event consumer too slow | queue full | oldest dropped, counted; seq gap visible; persistence unaffected (`settings_rev`) |
| Control loop stall | no target for 10000 ms | link stops pulses → controller at 6 A (prior D7) |
| Hostile input (UART bytes, commands) | codec, range checks | total functions, bounded memory; proptest |

## Risks / Trade-offs

- [After a Nova restart, a pause Nova made itself (or a user pause) is treated as an external stop and waits for a resume] → safe and visible (Q1). Solar mode (M2) will need pause ownership persisted.
- [Off → Normal ends an external stop (owner decision 2026-12-13, Q1 reversed)] → it overrides the controller's own delay timer and a stop made by another firmware, unit or local button, also when an automation replays Off then Normal. Accepted by the owner: the user's gesture wins; gates, the minimum off time (≤ 1 relay cycle per 30 s) and the controller's safety checks still apply. A Normal that does not leave Off never ends one.
- [Controller delay timer not read: the codec has no `$GD`] → Nova never configures the timer; follow-up adds `$GD` to the codec (a `rapi-protocol` change) and a warning when it is enabled.
- [`$FF B 0` writes controller EEPROM once per unit] → read-verified; same choice as upstream; reverting to upstream leaves the button disabled, which upstream also expects.
- [Lazy scheduling (D3) and the start policy (D4) touch the link after its review] → the whole existing link suite must pass; `safety-reviewer` reviews the link diff again (task 6.6).
- [SNTP is a dependency: offline installs cannot use temporary limits] → owner-confirmed follow-up (config/network change); the API may add "set time from the browser" through `set_wall_clock`.
- [`evse-core` now depends on `rapi`] → module boundary kept by review and a grep; a crate split is cheap if a second transport appears.
- [Off cannot stop a charge while the link is down] → physical limit; the controller is at 6 A; the state shows link Down and requested pause.

## Migration Plan

No firmware uses the link yet. Archive `m1-rapi-link-and-constraints` first: this change modifies `rapi-link`, and `openspec validate` reports it cannot be archived before that spec exists. The prior design D8 line "`$FE` if running and sleeping" is superseded by D4.

## Owner decisions (2026-12-08)

- Q1. Controller found sleeping when Nova starts: **leave it asleep until the user resumes** (decided). ~~In M1, setting Normal from Off resumes only a Nova pause; an external stop needs `Resume` (D6).~~ **Second sentence reversed by the owner (2026-12-13):** a real Off → Normal with every gate open is a user resume and ends an external stop too; a Normal that does not leave Off never does, and Nova never sets Off by itself. Reason: after an ESP-only reboot over a sleeping controller, Off → Normal (the obvious gesture) left the unit stuck until a manual `Resume` (bench, 2026-12-13). See D6 "Off → Normal" for the accepted risks.
- Q2. Temporary limit without a wall clock: **refused** (decided). SNTP is required anyway: follow-up in the config/network change.
- Q3. Closed by the button decision (D6): Nova owns the controller button via `$FF B 0`; in Normal a short press pauses in B/C and resumes any paused or held state; it does nothing in Off or state A.
- Q4. With the button owned, it does nothing while Nova is down or hung, so the only local stop is unplugging (same as upstream): **accepted by the owner (2026-12-08)**.
- Q5. Power restore with the boot lock: **keep the hold after every Nova start (option A), now 30000 ms (owner decision 2026-12-17; first 60000 ms)**, including when the controller boots at the same time (D11). Rationale: protects the contactor and the vehicle under unstable power return (repeated micro-cuts), like post-outage start delays (e.g. the UK smart-charge rules' randomised delay); cost ~30 s per outage; the status shows `MinOffTime` with its resume time.

## Open Questions

- Default `resume_dwell_ms` (30000, was 60000 until 2026-12-17) may be tuned after L3 relay observations.
