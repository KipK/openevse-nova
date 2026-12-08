# Design

## Context

- See proposal.md (Why). Builds on `m1-rapi-link-and-constraints`: `rapi::link::Link` (sans-IO, `set_target` with sync generation, `snapshot`, events, 10 s target TTL) and `evse_core::constraints::resolve`. Its design D3/D8 and "Risks" list the follow-ups closed here: F3 (a resync sends `$FE` to a controller that went to sleep by itself), relay-cycle dwell for automatic resumes, temporary limit lost on reboot.
- The snapshot → `Inputs` glue currently lives in `crates/evse-core/tests/end_to_end.rs`.
- Runtime is provisionally esp-hal + Embassy (plan M1 note): network on core 0, link and control loop on core 1. Nothing here may assume async, threads, a clock source or an allocator.
- Architecture spec §4.2 (state / command / event), §4.4 (one command handler, report actual separately from requested, resync before publishing state), §5.2 (temporary limit must not be silently lost or extended across reboot), §21.3 item 5 (AND-ed gates).

## Goals / Non-Goals

**Goals:** one deterministic, host-tested object the firmware drives with bytes, ticks and commands; every `charge-control` and modified `rapi-link` scenario as an L1 test; the M1 boundary types the API and config changes will consume.

**Non-Goals:** storage, transports, serialisation format, runtime reconfiguration of installer settings (a new `Charger` is built when they change, until the config change says otherwise), vehicle-connected detection while paused (vflags bit unverified), button gestures.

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
    pub fn poll_transmit(&mut self) -> Option<Frame>;
    pub fn poll_event(&mut self) -> Option<Event>;
    pub fn next_deadline_ms(&self) -> Option<u64>;   // min(link deadline, next 1000 ms refresh)
    pub fn state(&self, now_ms: u64) -> ChargerState; // Copy, stale flags computed at now_ms
}
```
- Every input call: feed the link → drain link events into core memory → build `Inputs` from the snapshot → `resolve` → decide wake (D5) → `link.set_target(Target { generation: snapshot.sync_generation, kind })`. The generation is always the snapshot's, so pre-sync targets are ignored by the link as before.
- Embassy: core 1 runs the loop; commands arrive through a channel from core 0; the runtime publishes `state()` and events. No locking inside the core.

### D2. Snapshot → resolver mapping moves into `charger`
- The test glue moves as is: `link_up = health != Down`, `controller_supported = health != Unsupported`, `heartbeat_available` from the snapshot, fault = state in 0x04..=0x0B or 0x0E..=0x11.
- Maximum ages are derived from `LinkConfig` polls (3 periods): state 3 × `status_ms` (15000 ms), controller maximum and cable cap 3 × `current_range_idle_ms` (90000 ms). No separate knob.
- `mode_off` from the mode; `user` from D7 (with the "unknown expiry ⇒ lower" rule applied before the resolver, which is unchanged).

### D3. The link chooses its next command when the frame is taken (`rapi-link` ADDED)
- Today `Link::handle_bytes` schedules at its end, so a reply that ends a fault can make the link pick `$FS` from the previous pause target before the core sees the new state: a relay cycle after every GFCI recovery, and the same lag for every gate change.
- Fix: scheduling moves from the end of `handle_bytes`/`handle_tick`/`set_target` into `poll_transmit` (the reply timer starts when the frame is taken). The runtime loop is unchanged (it always calls `poll_transmit` after an input). Existing scenarios keep their meaning.
- Rejected: the `Charger` re-feeding the link byte by byte, or the link "un-scheduling" a frame (more state, same effect).

### D4. Resume is a core decision: `TargetKind::Run { current_a, wake }` (`rapi-link` MODIFIED, closes F3)
- The link today infers resumes: `$FE` on pause → run within a generation and on the first run target of a generation if the controller sleeps. The second rule is F3: the link cannot tell Nova's pause from a local stop.
- New rule: the link sends `$FE` only for a fresh current-generation run target with `wake = true`, after its `$SC` is applied and the boot lock released, while the controller sleeps, is disabled, or was paused by an acknowledged `$FS` with no active state observed since. It reports the final `$FS`/`$FE` reply as `LinkEvent::RunStateApplied { running }`. It no longer resumes on its own. The `$FE`-before-`$SB` ordering of F3 disappears: `$SB` precedes `$FE`.
- `wake` is level-triggered and stays a pure function of core state (D5), so a dropped or repeated target cannot produce a spurious `$FE`.
- Rejected: keeping the link inference and adding a one-shot `request_resume` (two paths to `$FE`, pending state in the link). Rejected: the core sending "pause" for an external stop (the link would then re-send `$FS` when the user resumes locally, fighting the button).

### D5. Run-state ownership in the core
Two latches, updated from link events and observations:
- `nova_paused`: set by `RunStateApplied { running: false }`; cleared by `RunStateApplied { running: true }` or an active state (0x01–0x03) **observed after** that reply (the snapshot may still hold the pre-`$FS` state).
- `external_stop`: set when a sleeping (0xFE) or disabled (0xFF) state is observed while `nova_paused` is false (this includes the first observation after Nova starts, see Q1); cleared by an active state observed afterwards or by `SetMode(Normal)`. A later Nova pause does **not** clear it, so a gate blip cannot undo a local stop.
- `wake = target is Run ∧ mode Normal ∧ nova_paused ∧ ¬external_stop ∧ fresh state reading ∧ (user_resume ∨ gates open for ≥ resume_dwell_ms)`.
- `user_resume` is set by an accepted `SetMode(Normal)` that changes the mode or clears an external stop; it is consumed by the resume or cancelled when a gate closes.
- `resume_dwell_ms` (default 60000) is in `ChargerConfig`. It is measured from the last time any gate other than mode Off closed. It delays resumes only; a closing gate pauses at once.
- Status mapping: 0xFE/0xFF → `Paused { by: Nova }` if `nova_paused`, else `Paused { by: External }`.

### D6. Modes Normal and Off
- `enum Mode { Normal, Off }`. Off sets `mode_off` (resolver gate) in the accepting call, so the pause target reaches the link at once. While synced `$FS` is a D4 class-3 command: next frame after the one in flight (≤ 2000 ms reply timeout).
- Off is authoritative: a controller that becomes active while Off is paused again by the link's existing `$FS` re-send (≤ 1000 ms rate limit). Q3.
- Later modes (Solar, Scheduled) add variants and resolver inputs; Boost is a command, not a mode (spec §5.1).

### D7. User limit and wall clock
- Commands: `SetPermanentLimit { limit_ma }`, `SetTemporaryLimit { limit_ma, duration_s }`, `ClearTemporaryLimit`. Range 6000 mA ..= installer maximum; duration 60..=86400 s.
- A temporary limit needs the wall clock (`set_wall_clock`, from SNTP in firmware). Stored as `until_unix_s` (persisted) plus its monotonic image `until_ms` (used by the resolver, immune to later clock jumps). Without a clock the command is refused (`ClockNotSet`, Q2).
- Restored temporary limit: until the first `set_wall_clock`, the resolver gets `permanent = min(permanent, temporary)`, no temporary. At the first clock: end time passed ⇒ dropped (settings event); otherwise `until_ms = now_ms + remaining`, remaining capped at 86400 s (corrupt record). Never extended, never silently raised (spec §5.2).
- Clock plausibility: a `unix_s` before 2026-01-01 (1767225600) is ignored.
- Expiry emits a settings event so the config layer deletes the record.

### D8. Commands and rejections
- `enum Command { SetMode(Mode), SetPermanentLimit{..}, SetTemporaryLimit{..}, ClearTemporaryLimit }`.
- `Accepted { seq: Option<u32> }` (the settings event it produced; `None` for a no-op). `Rejected::{ LimitOutOfRange { min_ma, max_ma }, DurationOutOfRange { min_s, max_s }, ClockNotSet }`.
- Idempotent by construction: each command sets a value; repeating it emits nothing. Transports must not retain or replay commands (MQTT non-retained, plan M3), otherwise a replayed `SetMode(Normal)` would clear a later external stop.
- Accepted means "intent recorded and applied to the target"; confirmation is the controller state (spec §4.4).

### D9. Canonical state, units and boundary types
- `ChargerState`: `seq`, `link` (Syncing / Up / Down / Unsupported), `status` (Unknown / Disconnected / Connected / Charging / Paused { by } / Fault { state }), `settings: UserSettings`, `permitted_ma`, `binding: CapSource`, `closed: Gates`, `requested: ControllerTarget`, `controller_capacity_ma`, `measured_current_ma`, `voltage_mv`, `session_energy_wh`, `temperature_dc` (each `Option<Value<T>> { value, observed_at_ms, stale }`), `resume_at_ms: Option<u64>`, `events_dropped`.
- `ChargerConfig { installer_max_ma, link: LinkConfig, resume_dwell_ms }`: read by the core, owned by the config change. `UserSettings { mode, permanent_ma, temporary: Option<TemporarySetting { limit_ma, until_unix_s }> }`: persisted by the config change. Defaults: Normal, installer maximum, none.
- All types are `Copy`, fixed size, integer units, no `String`/`Vec`, no allocator, no serde now. The API change adds serialisation (serde derive or a hand encoder) without changing them. No legacy OpenEVSE field names.

### D10. Events
- `Event { seq: u32, at_ms: u64, kind: EventKind }`, kinds: `Status(ChargeStatus)`, `Limit { permitted_ma, binding }`, `Gates(Gates)`, `Settings(UserSettings)`, `Link(LinkStatus)`, `ControllerRebooted { lost_notice }`, `HeartbeatMissed { while_away }`, `ControllerFault(..)`, `Warning(..)` (safety check disabled, untested controller, target stale, boot lock refused, settings clamped).
- Emitted on change only; measurements are read through `state()`, so telemetry rate is the API's choice.
- Queue of 32 (`heapless::Deque`), drop-oldest with a counter; `seq` keeps counting so a WebSocket client that sees a gap re-reads the state (whose `seq` is the last event). Link events are drained every call, so the 16-entry link queue cannot overflow.

## Failure modes

| Failure | Detection | Behaviour |
|---|---|---|
| Stale state reading (noisy link, not yet down) | age > 15000 ms | fault gate closed → pause; status Unknown; no resume until fresh and the dwell has passed |
| Link down | `Health::Down` | comms-loss cap 6 A (controller heartbeat fallback); status Unknown; commands still accepted and applied at the next resync; Off cannot be enforced until then |
| Nova restart (crash, OTA) | new `Charger` | no target before sync (no `$FS`/`$FE` pair); a sleeping controller is an external stop (Q1); restored settings applied; temporary limit per D7 |
| Controller reboot | `ControllerRebooted` | link re-sends the target in force and resyncs (prior D8); event emitted; status Unknown until sync; `wake` only if Nova had paused it |
| Controller fault, then recovery | fault state | pause target, but the link sends nothing in fault; on recovery D3 makes the core's run target win: no `$FS` |
| Local stop (button, controller timer) | 0xFE/0xFF observed while not paused by Nova | external stop: no `$FE` through resyncs, link flaps, gate blips; ends on a local resume or `SetMode(Normal)` |
| Local resume while Off | active state while target pause | `$FS` within 1000 ms (Q3) |
| Gate flapping | gate changes | pause at once, resume after the dwell: at most one relay cycle per dwell |
| Clock missing or wrong | no `set_wall_clock`, implausible value | temporary limits refused; restored one applies as the lower limit |
| Corrupt restored settings | range check | clamped to 6000 mA..=installer maximum, warning |
| Event consumer too slow | queue full | oldest dropped, counted; seq gap visible |
| Control loop stall | no target for 10000 ms | link stops pulses → controller 6 A (prior D7); `Warning(TargetStale)` |
| Hostile input (UART bytes, commands) | codec, range checks | total functions, bounded memory; proptest |

## Risks / Trade-offs

- [After a Nova restart a controller Nova had paused is treated as externally stopped and waits for the user] → safe and visible; Solar mode (M2) will need pause ownership persisted (one NVS write per Nova pause) — Q1.
- [A controller reboot clears a local stop: the controller restarts awake and Nova releases the boot lock] → controller behaviour, not a Nova resume; L3 task 7.4 records it; revisit if users object.
- [Two local presses during a link outage can be attributed to Nova] → the user can still stop locally again; negligible.
- [Lazy scheduling (D3) touches the link's hot path after its review] → the whole existing link suite must pass unchanged; `safety-reviewer` re-reviews the link diff.
- [`set_wall_clock` from SNTP only; offline installs cannot use temporary limits] → the API change may add "set time from the browser" through the same method.
- [`evse-core` now depends on `rapi`] → module boundary kept by review and a grep check; a crate split costs one hour if a second transport appears.
- [Off cannot stop a charge while the link is down] → physical limit; the controller is at 6 A; the state shows link Down and requested pause.

## Migration Plan

No firmware uses the link yet. Archive `m1-rapi-link-and-constraints` first: this change modifies `rapi-link`, which `openspec validate` reports cannot be archived before that spec exists. The prior design D8 line "`$FE` if running and sleeping" is superseded by D4.

## Owner decisions needed (defaults are written into the specs)

- Q1. Controller found sleeping or disabled when Nova starts: **default: treat as an external stop, leave it asleep until the user sets mode Normal.** Alternative: resume it in mode Normal (simpler UX, but a crash loop or OTA would restart a charge someone stopped at the unit).
- Q2. Temporary limit without a wall clock: **default: refused ("clock not set").** Alternative: accept with a monotonic end that is lost on restart, which spec §5.2 forbids.
- Q3. Local resume at the controller while Nova is in mode Off: **default: Nova pauses it again within 1 s (Off is authoritative, like every gate).** Alternative: the local resume switches Nova to Normal (physical presence wins, but would later bypass RFID/schedule intent).

## Open Questions

- Default `resume_dwell_ms` (60000) may be tuned after L3 relay observations without changing the specs' structure.
