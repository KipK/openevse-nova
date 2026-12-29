## Context

Crates touched: `evse-core` (run state, pause cause, display state), `api` (one enum value, `charge_enabled`), the web UI. `rapi` keeps its code. Nothing in `firmware/esp32`.

A first version of this change kept the external stop and only widened the release of the boot lock. Both design reviews found the same hole (F3b), and closing it needed a special case. The owner then set the principle: Nova is the master, the controller executes. This version follows it.

### Facts

| # | Fact | Source |
|---|---|---|
| F1 | `$SB` only clears the lock flag. A controller in 0xFE stays in 0xFE; its main loop then runs and reads the pilot. | `rapi_proc.cpp` l.488, `main.cpp` l.2507; probe 0.3 of `m2-session-limits` [L2] |
| F2 | In 0x00 `$SB` starts a charge if a car is there. | `m2-session-limits` D4c |
| F3 | Under a pause target the link sends `$FS` until one is accepted in this controller boot, also to a controller already asleep. Under a held run target it sends neither `$FS` nor `$SB`. | `reconcile_pause`, `boot_lock_release` |
| F3b | An external stop closes no gate: with every gate open the core asks for a held run, and the lock stays for 30 min and more. A user pause always asks for a pause. | `Charger::evaluate`; both design reviews [L1] |
| F4 | Under a pause the link sends `$SB` only with: that `$FS` accepted, 0xFE and the lock read by a `$GS` at most 1000 ms old, delay timer flag 0x1000 off, heartbeat verified, voltage checked, current at or below the cap, no console frame since. | `Link::pause_applied_a`, `boot_lock_release` |
| F5 | While the lock is shown, a controller setting is refused with `controller_state_unknown`, but for turning off the cable detection, the self-test, the ground or temperature check, or the lock. | `ends_own_fault`, `rapi` `installer.rs` |
| F6 | Controller 9.x without its button sleeps by itself only through its delay timer (a build with a clock, off by default) or its time and energy limits, which Nova never sets. | F4, F5 of `m3-restart-without-button` |
| F7 | A user pause yields to a wake at the controller only when a press can act there; else Nova sends `$FS` again. | `RunLatches::on_state` |

### Probe (2026-12-29) [L1]

Every place that latched an external stop was made to hold a user pause and Nova's pause instead, with D3. Off, a user pause and a charge, each followed by a restart of the controller alone, or of both: the lock is released within 60 s, the status is "mode Off", "user pause" or charging, and a Resume or Normal sends exactly one `$FE`. Off, both restarted, then Normal behind a closed gate: the charge starts by itself once the gate is open. The full suite was run on the first version only: no sleeping controller was woken by `$SB`.

## Goals / Non-Goals

**Goals:** one author of every pause; the lock released in every pause; fewer rules; no charge that a person has not allowed.

**Non-Goals:** a state, a text or an event for "sleep not explained"; a pause kept across a power cut.

## Decisions

### D1. An unexplained sleep is held like a user pause

A sleep is explained when Nova's latest `$FS` of this controller boot is pending, unconfirmed or accepted with no other state read since, or when a hand-over hint holds at the first reading. Any other sleep, one reported while the link is down included, sets the user pause and Nova's pause. So does a controller still asleep at the first reading after an answered `$FE`.

The present judgement is too narrow in three cases, harmless when they were rare and wrong now: Nova's own pause became a pause that waits for a person (found by the architect, each one run [L1]):

1. A controller reboot with `$AT 00` lost: no previous state is known, but Nova's `$FS` of this boot was accepted. `nova_stop(rc)` alone decides.
2. A gate that closes right after an answered `$FE`: the later `$FS` explains the sleep.
3. `$AT FE` during a link cut when the last reading was already 0xFE and no press can act: a car was plugged in or out. Nothing changes.

A user pause already held stays in all three.

One case is left, on the safe side: a reboot whose every notice is lost, found only by the meter reading after Nova paused again. The sleep is then a user pause.

The 0xFF of Nova's own `$FD` keeps its rules (`vehicle-wake`): read at the start of Nova, or left by a refused `$FE`, it is held as a user pause.

- The user pause already has the right rules: held across reboots, cuts and gates, ended by every resume decision, released from its lock, never handed over.
- The hint is judged **before** the sleep is latched: a pause accepted before the first reading must stay, and a hint must not leave a user pause behind.
- The latch counts as read asleep (`asleep_since_pause`), so that a press on a button that Nova does not control still ends it (F7).
- In Off the status is "mode Off". Leaving Off ends the pause as it ends any user pause.
- *Alternative, Nova's pause alone, resumed by itself:* a user pause lost in a restart would start a charge. Rejected.
- *Alternative, keep the external stop and convert it only without a button:* two sets of rules instead of one. Rejected.

### D2. A resume is final

The latch `resume_ends_stop` and the rules that bring a stop back go. A resume cancelled by a closing gate leaves Nova's own pause, which ends by the usual rules: the gate open for the dwell, 30 s of off time. This is what already happens to a user pause. A pause or Off chosen meanwhile still wins.

Cancelling and waiting are then the same thing, so this code goes too: the cancel after 15 s of `who_decides`, `resume_outlives_start`, `only_a_start_keeps`, `resume_by_badge`, `held_by_the_current`, and the three branches of `evaluate()` on a closed gate, which become one. The 15 s that keep the gate open for an unanswered start stay.

### D3. The release rule names what keeps the lock

`pause_unlocks()` is true when:

1. none of these gates is closed: controller fault (a stale reading included), heartbeat unavailable, unsupported controller, installer configuration invalid, firmware update;
2. Nova owns the button, or there is none (`no_local_press()`);
3. the minimum off time has passed.

- *Why these gates:* with the first four Nova does not know the state or the limits of what it would release. An update ends in minutes with a restart of Nova, which could not pause again meanwhile.
- *Why the button:* under the lock, a press starts nothing.
- *Why the 30 s:* `charge-control` asks them for every release under a pause. When the controller alone restarts while asleep they have already passed, and the release takes a few seconds.
- *Rejected:* allowing `$SB` under a held run in the link. In 0x00 it would start the charge (F2).

The release is not a resume: it clears no pause, no mode, no undo of the button, no pending decision. It has one wanted effect on the hand-over: a load shedding stop after a controller restart now ends unlocked, so it can be handed over to the next run.

### D4. The API loses a value

`paused_by: external` goes; `api_version` stays, the API is not published. The web page drops the text "Paused by the controller", and "Paused by the user" becomes neutral: "Paused. Press Resume to charge." After a restart nobody may have paused. The display drops its state `ControllerPause`. `charge_enabled` reads `OFF` as for a user pause.

## Invariants

- I1. After a sleep that no `$FS` of Nova explains, no `$FE` leaves without a decision made after it: resume, badge, Boost, leaving Off, Solar or Scheduled chosen. It ends with a power cut of both, and with a press on a foreign button that woke the controller. A valid hand-over hint explains the sleep. The installer's console `$FE` is judged by its own rules.
- I2. `$SB` leaves for a pause target only when 0xFE was read at most 1000 ms before, since the last accepted `$FS` of this controller boot, with the delay timer off, none of the gates of D3 closed, no button that is foreign or not known yet, the minimum off time passed, no console frame since that reading, and a `$SC` right before it, not above the cap of the pause. No `$FE` follows it but by the resume rules; the user pause and the mode are the same before and after.

## Failure modes

| Step | Error | Power cut | Restart of Nova | Concurrent request | Stale or lost input |
|---|---|---|---|---|---|
| Unexplained sleep | n/a | Both restart: the controller is awake, the usual start (user pause lost, as today) | Held again as a user pause at the first reading; Off stays Off | Resume in the same turn: the sleep read after it wins, a new resume is needed | Sleep reported during a cut: held |
| Resume accepted | `$FE` answered, still asleep: held as a user pause, one `$FE` per decision | As above | Decision lost: user pause | Pause or Off: they win | `$FE` unanswered, a gate closes: Nova's pause, `$FE` again after the dwell |
| Pause under the lock | `$FS` lost: sent again. `$SB` `$OK 1`: retried after the fault. No answer: again after a new reading, at most 3 times | Same rule at the next boot | `$FS`, then `$SB` 30 s after the start | A setting written now: 409, "try again in a moment", true for 30 s | Reading older than 1000 ms: no `$SB` before the next |
| Controller wakes from the pause by itself | `$FS` within 1000 ms, each time. Foreign button: the wake ends the pause | n/a | n/a | n/a | No `$AT`: at the next poll, 5 s |

## Risks / Trade-offs

- **R1. A reset that Nova does not see, in the last second before `$SB`.** `$SB` then starts a charge (F2). It needs all of these: a full controller boot within 1000 ms of the last `$GS`, Nova stalled for more than 400 ms at that moment, and both boot notices lost. A reset after the `$SC` that goes right before loses the `$SB`: the controller opens its serial port only after 400 ms. Accepted for the waits in `m2-session-limits` D4b; it now exists for every pause. Bounds: the cap of the pause, 6 A at least (in Off that can be the user's limit), but the stored maximum of the controller if the reset falls between the answer to `$SC` and a stalled `$SB`; `$FS` at the first awake reading, 5 s at most, about 7 s if a `$GS` is lost; the relay opens up to 3 s later. The pause itself is kept.
- **R2. Looser on purpose.** (a) A user resumes, a gate closes before the start: the charge now starts when the gate opens. The user asked for it. (b) Off, Nova restarts, then Normal behind a closed gate: same. Before, both needed a second Resume. Normal chosen before the first reading after a restart is the exception: the sleep read next needs a Resume.
- **R3. The delay timer of an old controller:** during its window it wakes the controller about once per second, Nova pauses it each time, and the relay can close on each pass. Off and user pauses do so today. It needs a clock chip and a build option that is off by default. Owner (2026-12-29): nobody uses it, no code for it. The guides say to turn it off before installing Nova.
- **R3b. A button that Nova does not control:** a press to start is undone when a reading falls on the 0x00 in between, during a link cut, or just after an installer command. Known today for a commanded pause; it now concerns every stop made there. From 8.2.3 on, the minimum version, `$FF B 0` gives Nova the button or there is none: this remains only when that write failed, and the page offers Resume.
- **R4. What still keeps the lock:** the delay timer on, a foreign button, a `$SB` refused with `$NK`, a controller disabled (0xFF) by something else than Nova. Same as today.
- **R4b. The minimum off time can be a few seconds short** when Nova restarts just as a charge starts: its first reading is 0x00, the relay closes unseen, then the controller restarts too. Known before this change, no charge that nobody asked for. Owner (2026-12-29): not corrected.
- **R5. A large part of the tests names the external stop.** Each one is judged: its check of the `$FE` stays, only the name of the pause or the rule of D2 changes.

## Migration Plan

None: no record changes. An older image shows "paused externally" again.
