# Design

## Context

- `crates/rapi` (M0) is a stateless, allocator-free codec: `encode(Command, SeqId)`, `LineReader`, `decode`, `correlate`, `typed::*`. Its doc says link management is M1's job.
- The firmware runtime (esp-hal + Embassy vs ESP-IDF std) is still undecided, so nothing here may assume async, threads or a clock source.
- Controller facts come from `.local/docs/audit-m0-existing-firmware.md` §3 and the `rapi-protocol` skill. Facts this design adds were read in `../open_evse` (v9.0 HEAD and v8.2 tag `5a2cf42`); they are **source-level evidence, not yet L3** and each has an L3 task.
- Owner decisions: comms loss = 6 A via heartbeat (plan D5, spec §21.5), caps min-combined / gates AND-ed (§21.3 item 5), PP cable cap shown as a limiting reason (§21.5).

## Goals / Non-Goals

**Goals:** a deterministic, host-tested link state machine and constraint resolver that both runtimes can drive unchanged; every spec scenario as an L1 test.

**Non-Goals:** the runtime glue task, the canonical `EvseState`/command API of `evse-core` (next change), persistence, energy sources, LCD output.

## Decisions

### D1. Crates: `rapi::link` module + new `evse-core`
- The link goes in `crates/rapi` as module `link` (spec §15 defines `rapi` as "transport and protocol"). It stays `no_std`, no allocator, `heapless` only.
- The resolver goes in a new `crates/evse-core` (`no_std`, `forbid(unsafe_code)`, no dependencies), module `constraints`. Plan M1 item 2 already places domain state there.
- `evse-core` does **not** depend on `rapi`. The future firmware glue maps `link::Snapshot` → `constraints::Inputs` and `ControllerTarget` → `link::Target` (a few lines). This keeps policy independent of the transport, so OCPP or another controller can feed the same resolver.
- Rejected: a separate `rapi-link` crate, which adds a boundary with a single consumer. Rejected: the resolver inside the link, which would mix policy into transport.

### D2. Sans-IO link API
```rust
impl Link {
    pub fn new(config: LinkConfig) -> Link;              // starts in Syncing
    pub fn handle_bytes(&mut self, now_ms: u64, rx: &[u8]);
    pub fn handle_tick(&mut self, now_ms: u64);
    pub fn set_target(&mut self, now_ms: u64, target: Target); // Target::{Run{current_a}, Pause}
    pub fn request_feature(&mut self, now_ms: u64, f: Feature, enabled: bool)
        -> Result<RequestId, Rejected>;
    pub fn poll_transmit(&mut self) -> Option<Frame>;
    pub fn poll_event(&mut self) -> Option<LinkEvent>;
    pub fn next_deadline_ms(&self) -> Option<u64>;
    pub fn snapshot(&self) -> &Snapshot;                  // values + observed_at_ms
    pub fn health(&self) -> Health;                       // Syncing | Up | Down
}
```
- The runtime loop is the same on both candidates: wait for UART bytes, the deadline, or a target update; feed the link; write every `poll_transmit` frame; drain events. On Embassy this is a `select`; on ESP-IDF it is a UART read with a timeout.
- Time is injected (`now_ms`, monotonic). A decreasing `now_ms` is treated as no elapsed time.
- `LinkConfig` carries: heartbeat interval (1–60 s, default 30), voltage (default 230000 mV), reply timeout 2000 ms, 3 attempts, probe period 5000 ms, target TTL 10000 ms, poll periods (spec "Polling schedule").
- Edge events (`Synced`, `Down`, `ControllerRebooted`, `HeartbeatMissed`, `HeartbeatUnavailable`, `CurrentApplied{requested_a, applied_a}`, `FeatureDone{id, outcome}`, `SafetyCheckDisabled(..)`, `Fault`, `Button`, `TargetStale`) go to a bounded queue of 16. On overflow the oldest event is dropped and a counter increments; the snapshot stays the source of truth.
- Rejected: an async `Transport` trait. It ties the link to one executor model and makes timing tests non-deterministic. Rejected: the core submitting raw `rapi::Command`s, which would spread resync and heartbeat knowledge into the core.

### D3. Level-triggered target, one-shot requests only for `$FF`
- Current and run state are a **desired state**: the core sets `Target`; the link sends `$SC n V`, `$FS` or `$FE` whenever the controller differs from it (target change, `$AB`, missed pulse, observed mismatch). Re-sends are rate-limited per spec. This makes resync and recovery the same code path as normal operation.
- Only `$FF` is a one-shot request with a completion, because it writes EEPROM.
- `CurrentApplied` reports the `$SC` reply (`$NK n` = clamped). The resolver never uses it as a cap; that would latch a low value. The controller maximum comes from `$GC`.

### D4. Scheduler (one in flight)
The next command is picked in this order:
1. resync step;
2. current decrease, or run → pause;
3. heartbeat (reconfig after a miss, or pulse due);
4. current increase, or pause → run;
5. boot-lock release;
6. pending `$FF` request;
7. earliest due poll.

A decrease is safety-relevant and goes first. The pulse period (interval/3) leaves two spare pulse windows, so the heartbeat cannot starve.

### D5. Retry classes
| Class | Commands | On timeout or bare `$NK` |
|---|---|---|
| Idempotent | all `$G*`, `$SC n V`, `$FS`, `$FE`, `$SB`, `$SV`, `$SY`, `$SY i 6` | re-send with a new seq id, 3 attempts in total |
| EEPROM-writing | `$FF` | re-read `$GE`, re-send only if the flag still differs |

- `$SY i 6` writes EEPROM only when the values differ (v9 `J1772EvseController.cpp` `HeartbeatSupervision()` ≈ l.2337–2350; v8.2 `5a2cf42` ≈ l.2098), so it is safely repeatable.
- A late bare `$NK` can hit the next command. That costs one attempt and is safe.
- Exhausting the attempts → link `Down`.

### D6. Link health and comms loss
- `Down` is entered when any command exhausts its attempts (about 6 s).
- While down: only a `$GV` probe every 5000 ms, **no heartbeat pulse**, no control command. A pulse means "Nova is in control". If only the RX direction is dead, Nova must let the controller fall back to 6 A rather than keep it alive blindly.
- The first valid frame → `Syncing` → full resync, because an `$AB` may have been missed.

### D7. Heartbeat: clear a missed pulse with `$SY <i> 6`, not `$SY 165` (safety-review item)
- Evidence (source, v9 HEAD; same logic in v8.2 `5a2cf42`): `$SY 165` → `HsAckMissedPulse()` → `HsRestoreAmpacity()` → `SetCurrentCapacity(GetMaxCurrentCapacity())`, which is the EEPROM maximum (PP-capped). `HeartbeatSupervision()` (`$SY i a`) instead sets `m_HsTriggered = 0`, resets `m_HsLastPulse` and leaves the current at the fallback.
- **Chosen:** on a `$NK` pulse reply, send `$SY <i> 6`, then `$SC <target> V`. The current goes 6 A → target and never above it.
- Rejected: `$SY 165` followed by an immediate `$SC n V`. That raises the current to the EEPROM maximum for at least one round trip (seconds if the controller is blocked in a GFI self-test), which breaks min-combined caps (a future shedding cap, a user limit).
- Cost: the controller's semi-permanent "missed once" record (trigger 1) is lost. Nova records the event itself, and reads `$GY` before reconfiguring at resync to detect a miss that happened while Nova was away.
- **Control-loop liveness:** pulses also require a fresh target (set within 10000 ms). A stalled core therefore stops the pulses. Worst case for a stall at t0: last pulse ≤ t0 + 10 s, controller at 6 A ≤ t0 + 40 s with the 30 s interval.

### D8. Resync order and boot lock
- Order: `$GV` (variant first) → `$GY` (read the outage before clearing it) → `$SY i 6` (protect as early as possible) → `$SV` → `$GE` → `$GC` → `$GS` → `Synced`. Then, only once the core has set a target: `$SC n V`, `$FS` if paused, `$SB` if locked, `$FE` if running and sleeping.
- Evidence (source, v9 `main.cpp` ≈ l.2503–2510): while boot-locked the controller loops on `ProcessInputs()` only. RAPI is served but the EVSE state machine is not running, so `$SC V`/`$FS` before `$SB` are accepted, and current cannot flow before `$SB`. Whether `$FS` survives `$SB` is the open bench item of audit §3.6b (L3).
- The boot lock is Nova's ally: after a controller reboot nothing flows until Nova has applied its own limits. Without a target (core not ready) or without a working heartbeat, `$SB` is never sent.
- A boot-lock flag seen while synced = lost `$AB` → resync.

### D9. Installer commands: follow-up, not in this change
- The M0 review asked for an `InstallerCommand` encodable only with an auth token. The token is meaningful only if it is minted by the module that verifies the installer PIN (config/auth, plan M1 item 6), which does not exist yet. A public constructor in `rapi` would be a token in name only.
- Here the link offers no installer path, and a test proves it even with `--features installer` (spec).
- The auth change adds a separate `rapi::InstallerCommand` enum, `encode_installer(cmd, seq, &InstallerGrant)`, `Link::submit_installer`, and removes the cargo feature. The firmware build must not enable `installer` before then.

### D10. Controller variants
| Item | v8.2 (`.T2` and others) | v9.0 | Unknown / untested |
|---|---|---|---|
| `$GE` 0x0040 | auto-start disabled | PP auto-ampacity enabled | not interpreted |
| `$GE` 0x0800 / 0x2000 / 0x4000 | absent | ZC / boot lock / over-current disabled | not interpreted |
| `$FF` letters | B (BTN_MENU), D, F, G, R, T, V | adds L, O, P (and Z: verify) | `$FF` refused |
| PP active | `.T2` only (compiled in, no runtime flag) | bit 0x0040 | assume not active |
| `$AN` button | forwarded | not emitted by WiFi builds | forwarded |

- Sources: `J1772EvseController.h` ECF defines (v9 l.77–92, v8.2 l.74–88); `rapi_proc.cpp` `case 'F'`.
- An unknown variant still gets reads, heartbeat and current control, plus an "untested controller" warning.

### D11. Cable cap attribution
`$GC` field 4 is `GetMaxCurrentCapacity()`: the EEPROM maximum, lowered to the PP cable rating in states B/C when PP is active (v9 `J1772EvseController.cpp` ≈ l.799–815). The link remembers the value seen in state A (the configured maximum). In B/C with PP active, a lower value is reported as the cable cap. Otherwise everything is the controller maximum. A wrong attribution only changes the label: both values enter the same min.

### D12. Resolver model: a fixed struct, not a plugin system
```rust
pub struct Reading<T> { pub value: T, pub observed_at_ms: u64, pub max_age_ms: u32 }
pub struct Inputs {
    pub now_ms: u64,
    pub installer_max_ma: u32,
    pub controller_max_ma: Option<Reading<u32>>,      // None = never observed = stale
    pub cable_cap_ma: Option<Reading<Option<u32>>>,   // inner None = no cable limit reported
    pub user: UserLimit,                               // permanent_ma + Option<{limit_ma, until_ms}>
    pub link_up: bool,
    pub controller_fault: Option<Reading<bool>>,
    pub heartbeat_available: bool,
    pub mode_off: bool,
}
pub fn resolve(inputs: &Inputs) -> Resolution;
// Resolution { permitted_ma, binding: CapSource, caps: [CapStatus; N], closed: Gates, target: ControllerTarget }
```
- Stale means: age > max_age, never observed, **or** `observed_at_ms > now_ms` (clock fault).
- Safe values: controller maximum and cable cap → 6000 mA; fault state → "fault present".
- Tie order (enum order): comms loss, cable, controller maximum, installer, user.
- Target: `permitted_ma / 1000`, saturated to 255, `Pause` below 6 A or when any gate is closed.
- **Adding a source** (shedding, solar ceiling, OCPP profile) = one enum variant, one `Inputs` field and one line in the caps array. The exhaustive `match` flags every place to update.
- Rejected: a `Constraint` trait with dynamic registration (speculative, allocates, makes the invariants harder to prove). Rejected: a `Vec<Cap>` input (duplicates, missing mandatory sources not caught at compile time).
- Comms loss is a **cap** (6000 mA), not a gate, because the controller keeps charging at the fallback. It mostly informs the UI, since Nova cannot command while down.

### D13. Temporary user limit uses monotonic time
The end time is a monotonic ms value. Turning it into wall-clock time and persisting it across reboots is plan M1 item 5 (config change).

## Failure modes

| Failure | Detection | Behaviour |
|---|---|---|
| Stale controller data (replies missing, link not yet down) | reading age > max age (3 poll periods) | resolver uses safe values → current lowered, never raised |
| RAPI cut / controller mute | 3 timeouts (≈ 6 s) | `Down`; no pulses → controller at 6 A ≤ interval later; comms-loss cap shown; recovery = full resync, `$GY` reports the miss |
| RX-only failure | same as above | same: no blind pulses |
| Controller reboot (`$AB`) | `$AB`, or boot-lock flag seen while synced | in-flight fails; resync; `$SB` only after target applied |
| Nova reboot | link starts `Syncing` | no assumption that charging stopped; `$GY` detects a fallback; target applied after `Synced` |
| Nova control loop stalls | target older than 10000 ms | pulses stop → 6 A |
| Nova crash or hang | no pulses | controller 6 A after interval (watchdog reboot is firmware follow-up) |
| Whole-unit power loss | both reboot | controller boot-locked until Nova resyncs; temporary user limit lost (see risks) |
| Heartbeat not supported or not echoed | `$SY i 6` reply | "heartbeat unavailable" gate closed → pause, no `$SB` |
| Controller blocked 1–5 s (GFI self-test) | timeout | covered by 3 × 2000 ms |
| Over-temperature refusal / PP clamp | `$NK n` | `CurrentApplied` reports it; no retry loop |
| Garbage, flood, hostile frames | codec rejects; counters | bounded buffers; reconciliation rate-limited (1 re-send/s) |

## Risks / Trade-offs

- [Source-level evidence only for D7/D8/D11] → L3 tasks 7.1–7.4 before any live charging with Nova.
- [Retries pile into the controller's serial RX buffer while it is blocked; 3 × 31 bytes may exceed a 64-byte Arduino buffer (unverified)] → a truncated frame gets a bare `$NK`, which fails safe; L3 task 7.5.
- [The 10 s target TTL adds coupling between core and link] → it is the only way the controller fallback can cover a stalled control loop; the value is configurable.
- [Temporary user limit lost on Nova reboot raises the current to the permanent limit] → acceptable only on the bench; the firmware must not expose temporary limits until the config change persists them (blocking follow-up).
- [Heartbeat-unavailable gate blocks charging on a controller built without `HEARTBEAT_SUPERVISION`] → fail-closed is the default; owner question Q1.
- [The codec still exposes `Command::HeartbeatAck`] → the link never emits it (property test); doc comments updated in task 2.4.

## Open questions (owner; defaults are implemented unless answered)

- Q1. Controller without a working heartbeat: block charging (default) or allow it with a permanent warning?
- Q2. Controller reports a safety check or the boot lock disabled: warn only (default) or also close a gate?
- Q3. Target TTL 10 s (stall → 6 A within ≈ 40 s): acceptable?
