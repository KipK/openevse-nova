# Design

## Context

Evidence below is from repository inspection. The timings are proposed defaults to check on the bench.

| Assumption | Evidence or probe |
|---|---|
| The Wi-Fi button is distinct from the controller button. Its polarity, pull, accessibility, boot behaviour and availability across board revisions need confirmation. | `.local/docs/audit-m0-existing-firmware.md` lines 31–32, `firmware/esp32/src/board.rs` lines 1–19. Unverified on the target, task 0.1. |
| Wi-Fi policy can keep an AP for setup and has a single radio owner. A mode change can drop the station. | `crates/config/src/wifi.rs` lines 175–215, `firmware/esp32/src/wifi.rs` lines 1–29. Live mode change, recovery latency and memory unverified, task 0.2. |
| Exclusive Off, pause and erase already have distinct phases. HTTP accepts link down as a pause. | `crates/api/src/reset.rs` lines 545–626, `queue.rs` lines 16–28, `firmware/esp32/src/config_task.rs` lines 436–449. |
| The controller owner can be asked for a numbered status read. | `firmware/esp32/src/ota.rs` lines 29–36, 563–570. Verify vehicle and relay evidence under the latch, task 0.3. |
| Only a hardware release drives the LEDs. The LCD has ownership, fault and timing constraints. | `firmware/esp32/build.rs` lines 121–129 and `controller-display` requirements on ownership, timing and faults. |
| HTTP input tokens join the ordered erase. The reader must yield before flash and restart. | Pending contracts in `m3-http-inputs/specs/config` and `m4-reader-bus-guard`. Check the merged tree in 0.3. |

## Goals / Non-Goals

Provide a deliberate local choice with no new privilege on the network. Keep the existing reset sequence and the USB fallback for broken or unsupported units. Never require holding GPIO0 at boot.

## Decisions

**D1. Selection.** In `firmware/esp32` sample the verified board input on the network side every 20 ms. Give a pure state machine in `crates/api` monotonic times and levels. Reject backwards time, read errors and excessive sample gaps. Start disarmed. Debounce edges, consume confirmation independently and emit at most one action on release. A single long hold could erase on a jammed switch. The release and second hold also keep the switch released before restart. Do not fit a second RAPI owner or production gesture injector.

**D2. Access.** Give `config::wifi` an optional deadline in RAM. The radio owner arbitrates admission and expiry between operations. Keep setup-join retention separate from the temporary window. Clear the deadline on startup. If a mode change drops the station, resume retries and let measurements expire normally. Cancel a failed start without widening the window or logging secrets. A permanent AP would extend access to every open page.

**D3. Reset.** The local gesture alone may enter a separate admission path in `crates/api`. Never manufacture an installer session or let a route choose this path. Check live eligibility and reserve exclusive Off in one serialized decision, covering both orders of a race with restore, OTA and restart. The first accepted operation wins. A reset during a live restore is discarded. After an interrupted restore keep its inhibition through Off and clear its marker only as part of the safe reset sequence agreed in `m5-config-backup-restore`. If restore is implemented later its admission must also check this latch.

Share the existing queue, cancellation and reset machinery. For physical approval, require the stricter unplugged check and an explicit post-Off numbered read through the RAPI owner. Keep checking the latest state until the erase order is issued without a yield after final validation. An old answer, link down or superseded read cannot authorize it. Once committed, trigger the normal console shutdown and erase order directly, without waiting for an HTTP reply. The configuration owner alone writes and requests restart. Never start a second erase loop. Preserve the restart holds and reader quiet periods.

**D4. Feedback.** Pass only the current selection stage to `evse-core` LED and screen rendering. Flash in the state colour, 150 ms on and 150 ms off per pulse, then dark to complete 2 s. Keep fault precedence, brightness including 0 %, and backlight wake rules. Example LCD pairs for the stages are `Release Wi-Fi` / `Lacher Wi-Fi`, `Arm reset` / `Armer reset`, `Confirm 3s` / `Confirmer 3s`. The 3 s prompt recommends a duration inside the confirmation window. Accept every hold from 2 s up to but excluding 5 s. Never queue obsolete stages. A display failure has no authority over the gesture.

## Risks / Trade-offs

Physical access can destroy all settings. The default AP password and already open pages can expose controls. Explain both risks, safe access by the installer, reclaiming the unit, and the USB fallback. A mode change can interrupt MQTT or HTTP. The existing per-source expiry and charge constraints apply throughout.

| Acting step | Failure or stale input | Power cut or restart request | Concurrent request or cancellation |
|---|---|---|---|
| Sample and prompt | Cancel invalid samples, ignore stale prompts | Forget gesture on boot | Remote events cannot confirm. A cancelled gesture acts on nothing. |
| Set or release AP | Revert to normal policy on failure, never use a weaker password | Lose deadline, reload stored network | Refuse busy starts. Finish scans and joins before expiry. Client loss cannot prolong access. |
| Reserve and send Off | Reject busy or invalid state. Failed queue releases latch. | Before durable Off previous settings may return. Hold a requested restart under normal reset rules. | One latch winner. Cancel before acceptance releases it. Applied Off stays. |
| Prove pause and order erase | Timeout, stale read, plug or link loss before commitment aborts erase | Same holds, no automatic retry after boot | Recheck while exclusive. Client lifetime is irrelevant. |
| Write Off and erase in order | Use config retries and history exception. Never skip forward on a stalled critical step. | Each durable prefix leaves Off or commissioning closed after durable Off. Respect the existing 60 s restart hold cap. | Latch blocks start, updates and restore. Cancellation cannot undo the order. |
| Restart | Reader wait bounded by existing guard. Stalled erase follows normal warning rules. | Reboot reads only durable records | Coalesce requests. Ignore client loss and old gestures. |

**Invariants.** I1. One release sequence produces at most one action. I2. The AP changes no credentials or policy. I3. No physical erase follows stale evidence or overlaps restore. I4. Once Off is durable, no reset prefix resumes automatically. A previously commissioned unit stays claimed in Off until installer erasure. After that erasure charging requires commissioning again. I5. Recovery never masks a controller fault.
