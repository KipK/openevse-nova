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
    pub fn set_target(&mut self, now_ms: u64, target: Target);
    // Target { generation: u32, kind: Run { current_a: u8 } | Pause }
    pub fn request_feature(&mut self, now_ms: u64, f: Feature, enabled: bool)
        -> Result<RequestId, Rejected>;
    pub fn poll_transmit(&mut self) -> Option<Frame>;
    pub fn poll_event(&mut self) -> Option<LinkEvent>;
    pub fn next_deadline_ms(&self) -> Option<u64>;
    pub fn snapshot(&self) -> &Snapshot;   // values + observed_at_ms, sync generation, heartbeat_available
    pub fn health(&self) -> Health;        // Syncing | Up | Down | Unsupported
}
```
- The runtime loop is the same on both candidates: wait for UART bytes, the deadline, or a target update; feed the link; write every `poll_transmit` frame; drain events. On Embassy this is a `select`; on ESP-IDF it is a UART read with a timeout.
- Time is injected (`now_ms`, monotonic). A decreasing `now_ms` is treated as no elapsed time.
- `LinkConfig` carries: heartbeat interval (1–60 s, default 30), voltage (default 230000 mV), reply timeout 2000 ms, 3 consecutive failures for down, probe period 5000 ms, target TTL 10000 ms, re-send rate limit 1000 ms, poll periods (spec "Polling schedule").
- Edge events (`Synced{generation}`, `Down`, `ControllerRebooted{lost_notice}`, `HeartbeatMissed{while_away}`, `HeartbeatUnavailable`, `Unsupported`, `CurrentApplied{requested_a, applied_a}`, `FeatureDone{id, outcome}`, `SafetyCheckDisabled(..)`, `Fault`, `Button`, `TargetStale`) go to a bounded queue of 16. On overflow the oldest event is dropped and a counter increments; the snapshot stays the source of truth.
- Rejected: an async `Transport` trait. It ties the link to one executor model and makes timing tests non-deterministic. Rejected: the core submitting raw `rapi::Command`s, which would spread resync and heartbeat knowledge into the core.

### D3. Level-triggered target bound to a sync generation; one-shot requests only for `$FF`
- Current and run state are a **desired state**: the core sets `Target`; the link sends `$SC n V`, `$FS` or `$FE` whenever the controller differs from it. This makes recovery the same code path as normal operation.
- **Sync generation (review item 2).** `Synced` increments a generation number in the snapshot. The core tags each target with the generation of the snapshot it was derived from and re-sends it at ≥ 1 Hz even when unchanged. The link accepts a target only while synced and only for the current generation. Otherwise a target computed from pre-sync data could close a gate on a "never observed" reading: on every Nova restart that would send `$FS`, then `$FE` a second later (a relay cycle while charging). The "target in force" is the last accepted target. It survives `$AB` and resync, and it is what the immediate post-reboot re-send uses.
- **Asymmetric reconciliation (review item 3).** Observed capacity (`$AT` field 3, `$GC` field 3, `$GE` field 1) above the target is always corrected, rate-limited to one re-send per 1000 ms. The controller raises current on its own in three cases (v9 source): it restores `GetMaxCurrentCapacity()` or sets half of it after a temperature throttle (`J1772EvseController.cpp` ≈ l.2107–2130); it applies `SetSvcLevel(2,1)` at the first state C after a POST with the EV plugged, which re-applies the EEPROM maximum (≈ l.1599–1602, 786–792); and it applies the EEPROM maximum after a reboot. Observed capacity **below** the target is re-sent only after the target, the controller maximum or the state changes. This avoids a 1 Hz loop on an over-temperature refusal (`$NK <current>`, `rapi_proc.cpp` ≈ l.517–523) or a PP/L1 clamp.
- `$GC` is polled every 5000 ms in states B/C (every 30000 ms otherwise), so a self-raise not announced by `$AT` is corrected within ≈ 6 s.
- Only `$FF` is a one-shot request with a completion, because it writes EEPROM.
- A `$SC` counts as applied only on `$OK` or on `$NK` with the current in force. `$NK` alone (or an unreadable reply) leaves Nova's current unknown, as a lost reply does: the controller may still run an older, higher current, so `$FE` and `$SB` wait, the capacity is read at once, and the same value is re-sent at most once per 1000 ms (safety re-pass of `m1-debug-console`, 2026-12-14).
- `CurrentApplied` reports the `$SC` reply. The resolver never uses it as a cap; that would latch a low value. The controller maximum comes from `$GC`.
- **A pause applies a lowered cap** (round 5 decision, 2026-12-14, from the `m1-debug-console` safety review). Under a pause, Off or a closed gate (`Pause` for the link) the controller keeps its last current, and a wake by itself (button, delay timer) or a console `$FE` closes the relay at it. So the link also reconciles the charger's effective cap in force (handed in on every turn with the console limits, `Resolution::permitted_ma`, whatever the target): while the controller's capacity is above `max(cap, 6 A)`, or unknown (a lost `$SC` reply), it sends `$SC max(cap, 6) V` (6 A while the target is stale, D7). It is a decrease (D4 class 3), rate-limited like the above-target correction (one re-send per 1000 ms for an unchanged value), and it never raises a known capacity: a capacity at or below the cap gets nothing, a raised cap gets nothing until a run target; with an unknown capacity it sets the cap. Against `$FS` the one ready first goes; on a tie `$FS` (it stops a charge). Run targets are unchanged (the core's run target is already ≤ the cap). Boot lock: `$SB` stays run-only and last, and `$SC V` is accepted in the boot-lock loop (D8). Pulses: one more class-3 frame per cap drop, at most one per second while refused, as the above-target correction. Without a charger (no limits handed in) the link applies no cap.
- **Not added: a minimum dwell before an automatic pause → run.** With generations, the link sees no pre-sync transient. The remaining pause → run causes are real gate changes, such as a fault cleared or the heartbeat verified after a reboot. Hysteresis for energy-driven pause/resume belongs to the mode/energy logic, which knows the cause (follow-up change). The link cannot tell a user resume from an automatic one.

### D4. Scheduler (one in flight, re-evaluated after every completion or failed attempt)
The next command is picked in this order:
1. immediate post-`$AB` re-send of the target in force;
2. resync step;
3. current decrease (below a run target, or to a cap lowered under a pause, D3), or run → pause;
4. heartbeat (reconfig after a miss, or pulse due);
5. current increase, or pause → run;
6. boot-lock release;
7. pending `$FF` request;
8. earliest due poll.

- A failed attempt is not re-sent automatically. The scheduler picks again, so a target change pre-empts a retry (review item 5).
- When `$SC`, `$FS` or `$FE` is picked again, its arguments are rebuilt from the target in force, never copied from the failed frame.
- **A failed `$SC` leaves the current unknown** (safety re-pass of `m1-debug-console`, 2026-12-14). A timed-out or bare-`$NK` `$SC` may have run with only its reply lost, so `attempt_failed` (`crates/rapi/src/link/mod.rs`) clears `current_applied_for` and the capacity the link counts on, and the next pick sends `$SC <target> V` as a decrease (an unknown capacity, so before a due pulse) even when the target equals the value applied before the failed frame. Without this rule, a target of 10 A → 32 A (reply lost) → 10 A sent nothing, and the controller stayed at 32 A until the next `$GC`/`$AT` (≤ 5 s in B/C, 30 s otherwise), possibly above a cap just lowered. The same arm covers a run re-send after `$AB`, which today already starts from a cleared value (the reboot resets it). The console counterpart is decision E of `m1-debug-console` (`console_current_unknown`).
- A decrease is safety-relevant and goes first. The pulse period (interval/3) leaves two spare pulse windows, so the heartbeat cannot starve.

### D5. Failure and rejection semantics
| Reply | Meaning | Action |
|---|---|---|
| none within 2000 ms, or bare `$NK` | failed attempt | count toward link-down; scheduler picks again (same command keeps its priority) with a new seq id |
| `$NK` with matching seq | final rejection (command unsupported or refused) | never retried, never counted toward down; per-command handling below |
| `$NK n` to `$SC` | clamp or over-temperature refusal, `n` in force | report `CurrentApplied`; asymmetric rule of D3 |

Rejection handling during resync (review item 4):
- `$GY` / `$SY` → heartbeat unavailable (gate closed, owner decision Q1); continue.
- `$SV` → skip (VOLTMETER builds); disable the voltage-based lost-reboot check.
- `$GV` / `$GE` / `$GC` / `$GS` → `Unsupported`: no control commands, no pulses. Wait for `$AB`, report a fault, close the "unsupported controller" gate.
- `$SB` → boot lock not compiled in; report, never retry.

`$FF` is read-verified: after a failed attempt, `$GE` is re-read and `$FF` is re-sent only if the flag still differs, at most 3 attempts. `$SY i 6` writes EEPROM only when the values differ (v9 `HeartbeatSupervision()` ≈ l.2337–2350; v8.2 `5a2cf42` ≈ l.2098), so it is repeatable, but see D7: it is also a pulse. A late bare `$NK` can hit the next command: that costs one attempt and is safe.

### D6. Link health and comms loss
- `Down` after 3 consecutive failed attempts with no matched reply in between (≈ 6 s).
- While down: only a `$GV` probe every 5000 ms, **no heartbeat pulse**, no control command, heartbeat marked unavailable. A pulse means "Nova is in control". If only the RX direction is dead, Nova must let the controller fall back to 6 A rather than keep it alive blindly.
- The first matched reply → `Syncing` → full resync, because an `$AB` may have been missed.

### D7. Heartbeat: never `$SY 165`, never a pulse without control (review item 1)
- Evidence (source, v9 HEAD; same logic in v8.2 `5a2cf42`): `$SY 165` → `HsAckMissedPulse()` → `HsRestoreAmpacity()` → `SetCurrentCapacity(GetMaxCurrentCapacity())`, which is the EEPROM maximum (PP-capped). `HeartbeatSupervision()` (`$SY i a`) sets `m_HsTriggered = 0`, **resets `m_HsLastPulse`** (l.2329–2330) and leaves the current at the fallback. `$SY 0 x` calls `HsRestoreAmpacity()` as well (`rapi_proc.cpp` ≈ l.620–624). The codec already refuses interval 0.
- **Missed pulse while synced:** on a `$NK` pulse reply, send `$SY <i> 6`, then `$SC <target> V`. The current goes 6 A → target and never above it.
- **Resync does not pulse.** `$SY i 6` resets the controller timer like a pulse. If the resync always sent it, a Nova crash loop or a flapping link with a period shorter than the interval would hold off the fallback forever at the last current. So the resync reads `$GY` and:
  - if it echoes `<i> 6`, the heartbeat is verified and no `$SY` is sent;
  - if the configuration differs (first install, interval changed), `$SY i 6` is sent once. It persists, so a loop cannot repeat it;
  - if the trigger is 2 (missed while away), the event is reported and the clear (`$SY i 6` + `$SC`) waits until the link is synced **and** a target of the current generation exists. The first ordinary pulse would return `$NK` and take the same path.
- **Pulses require:** synced, heartbeat available, and a current-generation target received within 10000 ms. A stalled core or a core that never produces a post-sync target therefore stops the pulses. Worst case for a stall at t0: last pulse ≤ t0 + 10 s, controller at 6 A ≤ t0 + 40 s with the 30 s interval (Q3).
- **A stale target never raises the current** (safety review of task 6.6). The increase class of D4 (below-target `$SC` re-send, `$FE`) needs the same fresh target as a pulse. `SetCurrentCapacity()` ignores `m_HsTriggered` (v9 `J1772EvseController.cpp` ≈ l.2267), so after the fallback a state change that re-allows the below-target `$SC` (D3) would otherwise bring the stale 16 A back over the 6 A fallback. Corrections above the target and `$FS` stay allowed, but with a stale target every `$SC` carries `min(target, 6)` (as the post-`$AB` re-send): a rate-limited correction that goes out after the fallback must not raise 6 A back to the target.
- **A stale target lowers the current to 6 A** (safety review 2026-12-10). The D3 correction compares the observed capacity with what the link may send, `min(target, 6)` while stale, not with the target. Comparing with the target left a capacity between 6 A and the target uncorrected: a target raised just before the core stalled (up to one interval at the higher current), or a controller rebooted unseen while stale (`$AB` lost, voltmeter build or `$SV` equal to the 240 V boot default, boot lock off, state B), back at its EEPROM value with a fresh heartbeat timer. Only the controller's fallback, one interval later, bounded those. Now the link sends `$SC 6 V` as soon as the target is stale or such a capacity is observed. No resend loop: 6 A is the J1772 minimum, always within the controller's range, and equal to the fallback, so a controller at 6 A matches; a refusal is re-sent under the 1000 ms rate limit like any above-target correction. Once fresh, the target is re-applied as an increase. Worst case for a stall at t0 with the link up: 6 A at t0 + 10 s (TTL) + one round trip; the heartbeat fallback (≤ t0 + 40 s) remains the bound when the link or Nova is down.
- **Synced without a target: the comms-loss value** (safety review 2026-12-10, owner decision). After a resync (link cut, detected reboot, Nova start) the target in force belongs to an older generation, so without this rule a stalled core left the controller at whatever it had, bounded only by its fallback, and a later self-raise again for up to one interval. Once synced with no current-generation target for the TTL, the link reconciles against a synthetic `Run { 6 A, Hold }` (the `COMMS_LOSS` value), under four conditions:
  1. The TTL counts from the later of the sync and the last accepted target (`target_ref_ms`), so a core that answers the sync within 10 s triggers nothing: no 32 → 6 → 32 A dip after a short cut, nothing at first boot.
  2. A held run, never a pause: `Hold` rules out `$FE` and `$SB`, a run rules out `$FS`, so the boot-lock order is untouched; a locked controller stays locked until a real target, then `$SC <target> V` first and `$SB` last as usual.
  3. No pulse: `heartbeat_allowed` and the missed-pulse clear require the core's own fresh target, so the controller's fallback stays the backstop and the comms loss is not masked.
  4. Decreases only: a synthetic target is never fresh, so only the decrease class applies (`$SC 6 V` when the capacity is above 6 A). It leaves `current_applied_for = 6`, which only spares a real 6 A target its `$SC`; any other real value differs and is sent at once. `TargetStale` is emitted at sync + TTL as for a stale target.
- `heartbeat_available` is per controller boot: it is set only by a `$GY`/`$SY` echo of `<i> 6`, and cleared on `$AB`, on a detected lost reboot and on `Down`.
- Rejected: `$SY 165` followed by an immediate `$SC n V`. That raises the current to the EEPROM maximum for at least one round trip (seconds if the controller is blocked in a GFI self-test), which breaks min-combined caps.
- Cost: the controller's semi-permanent "missed once" record (trigger 1) is lost. Nova records the event itself.

### D8. Reboot handling, resync order and boot lock (review item 7)
- **On `$AB`:** fail the in-flight command, then immediately re-send the target in force (`$SC <target> V`, or `$FS` if pause) **before** `$GV`. With the boot lock enabled this is harmless (still locked). With it disabled (`$GE` 0x2000 on v9) the controller is already charging at the EEPROM maximum, and this cuts that window to one round trip instead of a whole resync.
- **No target in force** (Nova just started): the re-send is `$SC 6 V`. It is always safe, and with the boot lock off the controller would otherwise charge at its EEPROM maximum until the resync and the first target.
- **Never `$FS` into a fault.** If the `$AB` postcode is a POST failure (07, 08, 09, 11), or the observed state is a fault when the re-send is picked (a lost reboot seen by `$GS`, or an `$AT` while the re-send is retried), a pause target is re-sent as `$SC 6 V`. The same holds for every reboot detected without `$AB` (vflag, `$GG` voltage, elapsed time): the post-reboot state is unknown until the resync reads `$GS`, after which `$FS` is applied under the fault rule. Under `UL_COMPLIANT` (`open_evse.h` ≈ l.183) the controller stays in POST but serves RAPI, and `Sleep()` would turn the fault into sleeping, e.g. masking a stuck relay. `$SC` never clears a fault.
- **`$AB` resets the consecutive-failure count**: it proves the RX direction works, so a failed re-send right after a reboot does not take the link down and drop the re-send.
- **Re-send only what Nova can vouch for.** If the `$AB` (or a detected lost reboot) arrives while the link is not synced (down or resyncing), or the target in force is not a current-generation target fresher than the target TTL (core stalled), a run target is re-sent as `$SC min(target, 6) V`; a pause target stays `$FS`. While Nova cannot confirm the link or its core, its own decision is the 6 A comms-loss cap; the core's later decisions are not accepted while down, so the target in force may be older and higher than them (found by the task 6.3 property test). Synced with a fresh target: unchanged.
- **Resync order:** `$GV` (variant first) → `$GY` → `$SY i 6` only if needed (D7) → `$SV` → `$GE` → `$GC` → `$GS` → `Synced{generation+1}`. Then, once a current-generation target exists: `$SC n V`, `$FS` if pause, `$SB` if locked and the heartbeat is available, `$FE` if running and sleeping. If none arrives within the target TTL after the sync, the comms-loss correction of D7 applies (`$SC 6 V` if the capacity is above 6 A, nothing else) until one does.
- Evidence (source, v9 `main.cpp` ≈ l.2503–2510): while boot-locked the controller loops on `ProcessInputs()` only. RAPI is served but the EVSE state machine is not running, so `$SC V`/`$FS` before `$SB` are accepted, and current cannot flow before `$SB`. Whether `$FS` survives `$SB` is the open bench item of audit §3.6b (L3).
- **Lost `$AB` detection.** With the boot lock disabled, `Init()` never sets vflag 0x4000 (v9 `J1772EvseController.cpp` l.1308–1310), so that flag alone is not enough. Any of these is treated like `$AB`:
  - (a) vflag 0x4000 after the lock was released;
  - (b) the `$GG` voltage differs from the accepted `$SV` value. `m_Voltage` is volatile and reset to `MV_FOR_L2` (240000) at boot and by `SetSvcLevel`, l.779;
  - (c) the `$GS` elapsed charge time decreased between two polls both in state C;
  - (d) a `$GS` or `$GG` answered after an `$AT 00` with the boot-lock flag and no `$AB` handled since (safety review of the boot report). `Init()` alone sends state 0x00 (`RapiSendEvseState` skips it unless forced, v9 `rapi_proc.cpp` l.1204; same on v8.2.3), before its POST, and the controller reads RAPI only after `$AB` (boot-lock loop, `main.cpp` l.2507; also under `UL_COMPLIANT`). A non-`UL_COMPLIANT` POST failure reads RAPI before `$AB`: one extra resync. The flag survives a link cut.
  - False positives cost one resync and are harmless.
- **No `$SB` while the controller boots.** Frames sent between the opening of its serial port and `$AB` are buffered and run in the boot-lock loop right after `$AB`, before the re-send and the resync: a `$SB` there would release the controller at its EEPROM current. So:
  - after an `$AT 00` with the boot-lock flag, no `$SB` until the reboot is handled (`$AB`, or a lost one detected by (a)–(d)) and the resync has run;
  - the serial port opens about 1.5 s before `$AT 00` (`main.cpp` l.2487, then `OnboardDisplay::Init`), where Nova cannot see the reset. After a `$SB` attempt without an answer (timeout, bare `$NK`), `$SB` is sent again only after a `$GS` answered since, which a rebooting controller answers only after its `$AT 00`. The `$GS` is polled at once. Unanswered `$SB` attempts are counted on their own, since that `$GS` resets the consecutive-failure count: at `failures_for_down` the link goes `Down` as for any failing command. A first `$SB` sent into that window is not detectable (residual risk). In any case, the asymmetric rule of D3 corrects the current within ≤ 1 `$AT`/`$GC` cycle.

### D9. Installer commands: follow-up, not in this change
- The M0 review asked for an `InstallerCommand` encodable only with an auth token. The token is meaningful only if it is minted by the module that verifies the installer PIN (config/auth, plan M1 item 6), which does not exist yet. A public constructor in `rapi` would be a token in name only.
- Here the link offers no installer path, and a test proves it even with `--features installer` (spec).
- The auth change adds a separate `rapi::InstallerCommand` enum, `encode_installer(cmd, seq, &InstallerGrant)`, `Link::submit_installer`, and removes the cargo feature. The firmware build must not enable `installer` before then.

### D10. Controller variants
| Item | v8.2 (`.T2`, `.EU` and others) | v9.0 | Untested generation or unrecognised suffix |
|---|---|---|---|
| `$GE` 0x0040 | auto-start disabled | PP auto-ampacity enabled | read with the nearest known table (generation ≤ 8: v8, newer or unparseable: v9) + warning |
| `$GE` 0x0800 / 0x2000 / 0x4000 | absent | ZC / boot lock / over-current disabled | nearest table |
| `$FF` letters | B (BTN_MENU), D, F, G, R, T, V | adds L, O, P (and Z: verify) | nearest table; writes verified by `$GE` |
| PP active | `.T2` only (compiled in, no runtime flag) | bit 0x0040 | unparseable version: not active; else per nearest table |
| `$AN` button | forwarded | not emitted by WiFi builds | forwarded |

- Sources: `J1772EvseController.h` ECF defines (v9 l.77–92, v8.2 l.74–88); `rapi_proc.cpp` `case 'F'`.
- Owner decision 2026-12-16: Nova never blocks a controller feature on the firmware version. An unrecognised suffix keeps generation/minor/patch (`Suffix::Other`, everything after the third dot); only a string not starting with three numbers is `Unknown`. `Family::of` always answers: generation ≤ 8 → v8, generation ≥ 9 or `Unknown` → v9. The `UntestedController` warning (generation not 8 or 9, or `Unknown`) now means "flags read with the nearest known table". A misread table cannot cause a blind write: every `$FF` is verified by `$GE` and ends in `NotFollowed` if the bit does not follow after 3 attempts (cancellations by link loss, `$AB` or a new sync generation end `Failed` instead). To bound EEPROM wear, the core does not request the button takeover again after a `NotFollowed` until the `$GV` firmware string changes or Nova restarts. A feature the nearest table lacks (e.g. boot lock on v8) is still refused: the controller lacks the letter, not a version gate.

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
    pub heartbeat_available: bool,                     // link's per-boot verification (D7)
    pub controller_supported: bool,                    // false after a rejected $GV/$GE/$GC/$GS
    pub mode_off: bool,
}
pub fn resolve(inputs: &Inputs) -> Resolution;
// Resolution { permitted_ma, binding: CapSource, caps: [CapStatus; N], closed: Gates, target: ControllerTarget }
```
- Stale means: age > max_age, never observed, **or** `observed_at_ms > now_ms` (clock fault).
- Safe values: controller maximum and cable cap → min(6000 mA, last observed value), 6000 mA if never observed (a plain 6000 would let ageing raise a cap below 6 A); fault state → "fault present". The resolution reports the fault state as clear / present / stale.
- Tie order (enum order): comms loss, cable, controller maximum, installer, user.
- Target: `permitted_ma / 1000`, saturated to 255, `Pause` below 6 A or when any gate is closed.
- Invariants proven by proptest (review item 6): permitted ≤ every active cap or safe value; permitted = binding cap value; `link_up = false` ⇒ permitted ≤ 6000 mA; `Run` ⇒ 6 ≤ amps ≤ 255; adding an optional cap, lowering a cap, losing the link, closing a gate or ageing a reading never raises the result (removing a cap may raise it, by design); a future-timestamped reading is stale.
- **Adding a source** (shedding, solar ceiling, OCPP profile) = one enum variant, one `Inputs` field and one line in the caps array. The exhaustive `match` flags every place to update.
- Rejected: a `Constraint` trait with dynamic registration (speculative, allocates, makes the invariants harder to prove). Rejected: a `Vec<Cap>` input (duplicates, missing mandatory sources not caught at compile time).
- Comms loss is a **cap** (6000 mA), not a gate, because the controller keeps charging at the fallback. It mostly informs the UI, since Nova cannot command while down.

### D13. Temporary user limit uses monotonic time
The end time is a monotonic ms value. Turning it into wall-clock time and persisting it across reboots is plan M1 item 5 (config change).

## Failure modes

| Failure | Detection | Behaviour |
|---|---|---|
| Stale controller data (replies missing, link not yet down) | reading age > max age (3 poll periods) | resolver uses safe values → current lowered, never raised |
| RAPI cut / controller mute | 3 consecutive failed attempts (≈ 6 s) | `Down`; heartbeat unavailable; no pulses → controller at 6 A ≤ interval later; comms-loss cap shown; recovery = full resync, `$GY` reports the miss |
| RX-only failure | same as above | same: no blind pulses |
| Flapping link or Nova crash loop faster than the interval | — | resync never sends `$SY` when `$GY` already echoes `<i> 6`; no pulse without a post-sync target → fallback is not held off (D7) |
| Controller reboot (`$AB`) | `$AB` | target in force re-sent at once (run target capped at 6 A if the link was not synced or the target was stale; `$SC 6 V` if there is no target); in-flight fails; failure count reset; resync; `$SB` only after a current-generation target is applied and the heartbeat is verified |
| Controller reboot with POST failure, or any lost reboot | `$AB` postcode 07/08/09/11; vflag, `$GG` voltage or elapsed time | no `$FS`/`$FE` re-send (it could clear a fault): a pause target is re-sent as `$SC 6 V`, `$FS` follows the resync `$GS` if no fault; POST failure reported |
| Controller reboot, boot lock disabled (`$GE` 0x2000) | `$AB`; if lost: voltage ≠ `$SV`, elapsed reset, capacity > target | controller charges at EEPROM max for ≤ 1 round trip after `$AB` (immediate re-send), or ≤ one `$AT`/`$GC` cycle (≤ 6 s) if `$AB` was lost; prominent warning (Q2) |
| Lost `$AB`, boot lock enabled | vflag 0x4000 while synced; a `$GS`/`$GG` answered after an `$AT 00` with the lock flag (D8 (d)) | handled as `$AB` |
| Controller booting (from the opening of its serial port to `$AB`) | `$AT 00` with the lock flag; a `$SB` without an answer | no `$SB` until the reboot is handled and the resync has run; after an unanswered `$SB`, a `$GS` answered first (D8) |
| Controller raises current itself (temperature restore, service-level change) | `$AT`/`$GC`/`$GE` capacity > target | `$SC <target> V` within 1000 ms of observation, regardless of clamps |
| Over-temperature refusal / PP or L1 clamp | `$NK n` with n < target | `CurrentApplied` reports it; no re-send until target, max or state changes |
| Command not compiled in the controller | `$NK` with seq | final, never retried, link not marked down; per-step handling (D5) |
| Nova reboot | link starts `Syncing` | no assumption that charging stopped; pre-sync targets ignored (no `$FS`/`$FE` relay cycle); `$GY` detects a fallback |
| Nova control loop stalls | no current-generation target for 10000 ms (since the last target, or since the sync if none) | `$SC 6 V` at once if the capacity is above 6 A, pulses stop → controller fallback 6 A as backstop; any later capacity above 6 A corrected to 6 A; no below-target `$SC` and no `$FE` from the stale target, so a later state change does not lift the fallback |
| Nova crash or hang | no pulses | controller 6 A after interval (watchdog reboot is firmware follow-up) |
| Whole-unit power loss | both reboot | controller boot-locked until Nova resyncs; temporary user limit lost (see risks) |
| Heartbeat not supported or not echoed | `$GY`/`$SY` reply | "heartbeat unavailable" gate closed → pause, no `$SB` (Q1) |
| Controller blocked 1–5 s (GFI self-test) | timeouts | 3 consecutive failures needed for `Down`; a decrease pre-empts retries |
| Garbage, flood, hostile frames | codec rejects; counters | bounded buffers; corrective re-sends rate-limited (1/s) |
| Controller in a fault state (`$GS`/`$AT` state ≥ 0x04, not sleeping/disabled) | state | no `$FS`/`$FE` while the fault lasts: on v9 `Sleep()` turns a fault into sleeping, i.e. a RAPI fault clear; `Fault::ControllerState` reported once |
| Controller goes to sleep by itself (local button, own limits) while the run target is unchanged | `$GS`/`$AT` | the link does not resume it; only a pause → run change or the first run target of a generation sends `$FE`. Resuming against a local stop is a core/mode decision (follow-up) |

## Risks / Trade-offs

- [Source-level evidence only for D3 self-raise paths, D7, D8, D11] → L3 tasks 7.1–7.6 before any live charging with Nova.
- [Lost-reboot heuristics (D8 b, c) can false-positive] → the cost is one resync; current safety does not depend on them (D3 asymmetric rule).
- [No pause → run dwell in the link] → relay-cycle protection for automatic resumes is a follow-up in the mode/energy change (D3).
- [Retries pile into the controller's serial RX buffer while it is blocked; 3 × 31 bytes may exceed a 64-byte Arduino buffer (unverified)] → a truncated frame gets a bare `$NK`, which fails safe; L3 task 7.5.
- [The 10 s target TTL adds coupling between core and link] → it is the only way the controller fallback can cover a stalled control loop; the value is configurable.
- [Temporary user limit lost on Nova reboot raises the current to the permanent limit] → acceptable only on the bench; the firmware must not expose temporary limits until the config change persists them (blocking follow-up).
- [Heartbeat-unavailable gate blocks charging on a controller built without `HEARTBEAT_SUPERVISION`] → fail-closed, owner decision Q1.
- [Safety review F3: the first run target of every sync generation sends `$FE` to a sleeping controller, so a resync (link flap, voltage false positive) undoes a local button or delay-timer stop; while boot-locked, `$FE` precedes `$SB`] → follow-up with the mode logic (respect local stops); ordering checked by L3 task 7.2.
- [Safety review F5: the below-target re-check has no rate limit under flapping `$AT`] → at most one `$SC` per round trip, never above target; harmless, revisit if L3 shows flapping.
- [Post-`$AB` re-send with a user limit below 6 A while the link is down is still `SC 6 V` until the resync applies the pause] → accepted: equals the comms-loss cap; the window is the resync plus one core refresh.
- [The codec still exposes `Command::HeartbeatAck`] → the link never emits it (property test); doc comments updated in task 4.3.

## Owner decisions (2026-12-08)

- Q1. Controller without a working heartbeat: **block charging** (decided).
- Q2. Controller reports a safety check or the boot lock disabled: **warn only**, prominently; no gate (decided).
- Q3. Target TTL **10 s** (stall → 6 A within ≈ 40 s) (decided).
