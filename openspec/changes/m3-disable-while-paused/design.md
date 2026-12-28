## Context

Today Nova never sends `$FD`, except from the debug console, and leaves state 0xFF (disabled) alone.

Reviewed on 2026-12-28 by an `architect` that had not written it. The first version kept the charger disabled for the whole pause; D1 says why it was replaced.

**Base texts.** `rapi-link` and `charge-control` are modified from the specs of today: none of the changes archived before this one touches these three requirements. Everything else is added, so nothing depends on the final text of `m4-controller-display`.

## Facts

"Source" is the controller's: `J1772EvseController.cpp`, `rapi_proc.cpp`, `main.cpp`. `Enable()`, `Disable()` and `Sleep()` are the same, byte for byte, in 8.2.1, 9.0.0 and the 9.4.3 development branch; 7.1.3 differs only by the cable lock. So 8.x and 9.0 behave the same here.

| # | Fact | Evidence |
|---|---|---|
| F1 | `$FS`: steady +12 V at once; the relay opens when the vehicle stops drawing, 3 s later at most | source, `Sleep()`, `Update()` |
| F2 | `$FD`: -12 V and the relay opened **at once**, under load if there is one. It unlocks the cable if the charger has a lock | source, `Disable()` |
| F3 | `$FE` acts the same from 0xFE and 0xFF: +12 V, state 0x00, then the usual checks. The relay cannot close before 250 ms | source, `Enable()`, `Update()`, `DELAY_STATE_TRANSITION` |
| F4 | `$FS` works from 0xFF: back to 0xFE and +12 V. It never closes a relay | source, `Sleep()` |
| F5 | In 0xFF the pilot is not read: the flag "vehicle connected" (0x0100) keeps its last value, and `$G0` answers 2, unknown. In 0xFE it is read | source, `Update()`, `ReadPilot()`, `$G0` |
| F6 | In 0xFE as in 0xFF, `Update()` returns before the ground, relay, GFI, temperature and heartbeat checks. `$FD` loses none of them | source, `Update()` |
| F7 | `$SC` in 0xFF stores the current and does not touch the pilot; `$FE` then uses it | source, `SetCurrentCapacity()` |
| F8 | The controller's delay timer does not act in 0xFF; in 0xFE it can wake the controller. A press on a button that the controller owns wakes it from both | source, `CheckTime()`, `DoShortPress()` |
| F9 | A button that Nova owns still reports its presses in 0xFF. The Wi-Fi builds of 9.0 have no button | source, `ChkBtn()`; `m3-restart-without-button`, F1 and F4 |
| F10 | A controller restart always leaves 0xFF: it starts awake, or behind its boot lock | source, `setup()` |
| F11 | Only a RAPI command leads to 0xFF: `$FD` is the only caller of `Disable()` | source |
| F12 | OpenEVSE support calls "disabled" a hack for vehicles that do not wake from a normal sleep: "Some vehicle will respond to Disabled to On". It also says that it is an error state for the vehicle, which "may require a new session"; a user reports a 2019 Ioniq and a 2021 Model 3 that did not start again after it | [topic 6000071593](https://openev.freshdesk.com/support/discussions/topics/6000071593), [topic 6000069930](https://openev.freshdesk.com/support/discussions/topics/6000069930) |
| F13 | Upstream has the option, off by default. In 2026 it had to stop trusting the "vehicle connected" flag in 0xFF: a car gone for an hour was still shown | upstream `app_config.cpp`, commit `ba6ce9f6` |
| F14 | How long -12 V must last to wake a vehicle: **unverified**. 5 s is a guess, checked in 4.2 | none |
| F15 | The debug console can already send `$FS`, `$FD`, `$FE` and `$SC n V`, with 60 s between two of the first three | `crates/rapi/src/console.rs`, `link/console.rs` (L1) |
| F16 | A new image is marked valid after 30 s of healthy running, and no `$FE` leaves in the first 30 s of Nova | `firmware/esp32/src/validity.rs`; `MIN_OFF_MS` (L1) |
| F17 | The hand-over note is cleared before Nova resumes, and a first reading other than 0xFE discards it | `own_pause_to_hand_over`, `with_start_hint` (L1) |
| F18 | An unknown presence neither opens nor closes a session, and ends neither a limit nor a Boost | `charger/energy.rs`, `charger/mod.rs` (L1) |

## Decisions

### D1 A short switch-off at the restart, not a disabled pause
By F12, what wakes a vehicle is the way back from "disabled". Disabled for the whole pause would add, by F5:
- a car that leaves in the morning and comes back in the evening is not seen: with a daily schedule, all days become one session, and limits and Boost do not end at the unplug;
- a car that arrives during the pause finds a charger that looks broken;
- a cable that can be taken, where there is a lock (F2);
- a charger that stays off for hours if Nova stops, and a hand-over across restarts to extend.

The switch-off of 5 s has none of these. It does not help a vehicle that shows an error during an ordinary sleep; no evidence says that -12 V, itself an error state, would help it more.

Rejected too: nothing at all, if 0.1 finds that no vehicle needs it.

### D2 One more step before `$FE`, in the link
The core decides a resume as today. The link then sends, for a target marked wake: `$GS`; `$FD` as the next frame if the answer shows 0xFE, a vehicle, the relay open and no boot lock; 5 s later `$SC`, then `$FE` by the rules of today. By F3 nothing can close the relay between that answer and `$FD`. In any other case, `$FE` alone. One `$FD` per resume decision.

The step is every resume of Nova with a vehicle, also after a short pause: one rule, and 5 s cost nothing.

### D3 Level, not sequence
The link knows that a 0xFF is its own: it sent `$FD` and has read no other state since the answer. From there, only the target counts: wake, `$FE` once the 5 s have passed; anything else, `$FS` (F4). So a pause, a closed gate, Off or an update during the 5 s needs no case of its own.

### D4 At its start, Nova puts a disabled controller to sleep
If the first state read after a start of Nova is 0xFF and the option is on, it is taken as the link's own (F11) and as an external stop: `$FS` follows, and a user can resume. Not automatically: nothing says whether the user had just paused. With the option off, 0xFF is left alone as today.

A `$FD` typed on the console later is not Nova's and stays.

### D5 The 5 s are "resuming"
The status is paused by Nova, resuming. The presence is unknown for that time, which the state already allows, and F18 keeps sessions and limits. No new field, no new colour: the LEDs stay violet.

### D6 Vehicle page, existing protection
The option is about the car, so it goes on the Vehicle page and follows its protection: the password, unless the installer opened the page. Opened, the worst that a stranger can do is to add or remove 5 s at a restart; no current and no gate depends on it. It has its own route, `installer/wake`, because the vehicle document belongs to the MQTT record. It is one more optional entry of the system record, applied at once, as `installer/led`.

## Failure modes

| During | Event | Result |
|---|---|---|
| before `$FD` | `$GS` not answered | no `$FD`; the retries and "link down" of today |
| `$FD` | refused, or no answer and 0xFE read next | `$FE` alone: the charge starts as today |
| `$FD` | no answer, 0xFF read next | it was done: the 5 s run, then `$FE` |
| `$FD` | the controller wakes by itself between the reading and the frame | the relay is still open (F3); 0xFF, then `$FE` |
| the 5 s | pause, Off, closed gate, end of a slot, update | `$FS`: 0xFE, an ordinary pause. An external stop that the resume had ended is back |
| the 5 s | installer command | refused, presence unknown. A restart of the controller is accepted: see its row |
| the 5 s | second resume, press on a button that Nova owns | already resuming: nothing changes |
| the 5 s | press on a button that the controller owns | it wakes: the charge starts at the current set before |
| the 5 s | cap lowered | `$SC` before `$FE`, as today (F7) |
| the 5 s | link down | stays off, relay open; after the resync, D3 |
| the 5 s | control turn stalled, target stale | no `$FE`; the watchdog, then the row below |
| the 5 s | crash, restart or power cut of Nova alone | 0xFF read at the start: `$FS`, "paused externally", a resume works (D4) |
| the 5 s | controller restart, or power cut of both | awake or locked (F10): the rules of today; `$FD` again only for a new resume |
| the 5 s | option turned off | the wake ends as it began |
| `$SC` or `$FE` | refused, or no answer | the rules of today; 0xFF with a target other than wake gets `$FS` |
| after | the vehicle does not start | as today: connected, not charging; no second `$FD` |
| after | the vehicle takes -12 V for an error and stays stopped (F12) | unplug and plug in; the text says to turn the option off |
| rollback | an older image starts on 0xFF | it leaves it alone: power cycle of the charger. By F16, only if a new image crashes in the 5 s before it is marked valid |

Invariants, each with a random test (1.2, 1.3):
- no `$FD` unless the answer just read shows 0xFE and an open relay;
- with a target other than wake, 0xFF from Nova gets `$FS`, never `$FE`;
- `$FD` never prevents or repeats a `$FE` that would be sent without the option;
- with the option off, the frames are those of today.

## Risks / Trade-offs

- [No vehicle on the bench needs it] → 0.1 comes first and needs no code. Without such a vehicle, the change waits.
- [5 s is not enough, or too long] → one constant, checked in 4.2.
- [A vehicle gets worse] → off by default; the text says when to use it.
