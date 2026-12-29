## Context

Today Nova never sends `$FD`, except from the debug console, and leaves state 0xFF (disabled) alone.

This is the third version. The first kept the charger disabled for the whole pause. The second, reviewed on 2026-12-28, switched it off for 5 s before every restart. On 2026-12-28 the owner chose to act only after a failed start, with fixed durations, added the short charge, and lifted the wait for a vehicle: users test after the release.

**Base texts.** `rapi-link` and `charge-control` are modified from the specs of today. So are one requirement each of `solar-divert`, `charge-schedule` and `boost`. Neither `m4-session-history` nor `m4-rfid` touches any of them. `m4-rfid` was archived first: its gate and its taps are folded in here (D6, D7).

Reviewed on 2026-12-28 by an `architect` that had not written it; then by the `safety-reviewer`; the findings of both are folded in.

## Reports

Read on 2026-12-28. All come from users, none from a manufacturer. The BYD Atto 3 thread (Whirlpool) could not be read.

| # | Vehicle | Report | Source |
|---|---|---|---|
| R1 | Think City 2010 | after a long sleep, a start does nothing; `$FD`, 10 s, start: charges | upstream issue 83 |
| R2 | MG5 | asleep 30 min, a start fails for 10 min; disable, then start: charges soon after. The "more than 3 s" without pilot is hearsay | OpenEnergyMonitor 16914, posts 6 and 8 |
| R3 | Peugeot iOn | does not start after a pause; `$FD` then `$FE`: charges (2019). Another iOn is cured by "disabled" for the whole pause (2024) | OpenEnergyMonitor 11376, posts 5 and 8 |
| R4 | Zoe R90 22 kWh | `$FD` then `$FE` starts the charge; a short charge before the sleep did not help | ESP8266_WiFi_v2.x issue 223 |
| R5 | Zoe 2015 and 2017 | 30 s at 6 A at plug-in, and a restart of the controller for the start; `$FE` alone does nothing | same issue |
| R6 | Zoe, model not given | 30 s at 8 A at plug-in; before the start, disabled for 30 s | issue 512, 2025-08-22 |
| R7 | Zoe R90 2018 | neither sleep nor disabled helps; the key does | issue 512, 2024-01-15 |
| R8 | Dacia Spring 2024 | disabled does not help; 10 s of charge at plug-in was enough for pauses of 8 h, until the spring of 2025, then no longer. A door or the key undoes it | issue 512, 2024-12-03, 2025-04-07 |
| R9 | Zoe ZE50 | the "2 s at plug-in" often quoted: its author removed it and the car charges without | issue 512, 2023-05-20 and 07-05 |
| R10 | a Zoe next to the MG5 of R2 | "disabled" for the whole pause broke its timed charge | OpenEnergyMonitor 16914 post 7, 18002 post 2 |
| R11 | 2019 Ioniq, 2021 Model 3 | did not start again after "disabled" | F12 |

In R1 to R3 a plain start had failed before the switch-off worked: that is the sequence chosen here.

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
| F12 | OpenEVSE support calls "disabled" a hack for vehicles that do not wake from a normal sleep. It also says that it is an error state for the vehicle, which "may require a new session" | [topic 6000071593](https://openev.freshdesk.com/support/discussions/topics/6000071593), [topic 6000069930](https://openev.freshdesk.com/support/discussions/topics/6000069930) |
| F13 | Upstream has the option "disabled while paused", off by default. In 2026 it had to stop trusting the "vehicle connected" flag in 0xFF: a car gone for an hour was still shown | upstream `app_config.cpp`, commit `ba6ce9f6` |
| F14 | How long -12 V must last to wake a given vehicle: **unverified** | R1 to R8 |
| F15 | The debug console can already send `$FS`, `$FD`, `$FE` and `$SC n V`, with 60 s between two of the first three | `crates/rapi/src/console.rs`, `link/console.rs` (L1) |
| F16 | A new image is marked valid after 30 s of healthy running, and no `$FE` leaves in the first 30 s of Nova | `firmware/esp32/src/validity.rs`; `MIN_OFF_MS` (L1) |
| F17 | The hand-over note is cleared before Nova resumes, and a first reading other than 0xFE discards it | `own_pause_to_hand_over`, `with_start_hint` (L1) |
| F18 | An unknown presence neither opens nor closes a session, and ends neither a limit nor a Boost | `charger/energy.rs`, `charger/mod.rs` (L1) |
| F19 | A vehicle that asks for current puts the controller in 0x03; in 0x02 the relay is open. So 0x02 is the reading "does not start", whatever the current sensor or the car's own app says. Exception: builds with `AUTH_LOCK` (OCPP) hold a car that asks in 0x02 | source, `Update()`, `open_evse.h:318` |
| F20 | A `$FS` sent in 0x02 starts the 30 s of the minimum off time; Nova's own pause resumes once the gates have been open for the dwell. While the sun decides, any pause drops the solar cap to 0, which closes "below minimum" | `pause_sent`, `resume_wanted`, `Solar::evaluate` (L1) |
| F21 | A plug-in is counted only after a confirmed absence, so not at a start of Nova or behind the boot lock | `EnergyTracker`, `plug_ins` (L1) |
| F22 | When a slot or a Boost gives way to the sun without enough of it, the charge stops in the same turn, without the solar hold | `solar.rs`, `handed_over` (L1) |

## Decisions

### D1 A switch-off after a failed start, not a disabled pause
What wakes a vehicle is the way back from "disabled" (R1 to R4). Disabled for the whole pause would add, by F5:
- a car that leaves and comes back during the pause is not seen: sessions merge, limits and Boost do not end at the unplug;
- a car that arrives finds a charger that looks broken, and a cable that can be taken where there is a lock (F2);
- a charger that stays off for hours if Nova stops;
- a known loser (R10).

A switch-off before every restart would impose an error state on vehicles that need nothing (R11). After a failed start it costs only the slow ones: about 100 s before the second start.

### D2 The wake decides in `evse-core`, the link executes
A small module of the charger, `charger/wake.rs`, pure and single task like its neighbours, keeps: the start being watched, the tries used, whether the vehicle finished by itself. Load shedding, solar charging and the schedule know nothing of it.

Watched: a `$FE` of Nova with an accepted answer, if the last reading before it showed a vehicle. A reading of 0x02 after it starts 60 s; only fresh readings of 0x02 count.

| Reading or event | Effect |
|---|---|
| 0x03 | the vehicle started: tries back to 0, nothing watched |
| 0x01 | the 60 s end; a car that is there can show it once on the way of a start |
| confirmed unplug (two readings) | nothing watched; tries back to 0; "finished" and a switch-off not sent yet are forgotten |
| 0x03 then 0x02 without a pause by Nova, outside a short charge | "finished": no try until 0x03 or an unplug |
| fault, link down, controller restart | nothing watched until the next `$FE`; a charge that this ended is not "finished" |
| 0x02 for 60 s, tries left | the target becomes a pause; the next resume carries the switch-off |
| 0x02 for 60 s, two tries used | given up: shown, no more tries until 0x03, an unplug, or a request by the user: the end of a pause, an external stop, a reached limit or mode Off, a new Boost, a badge. Not a Resume that ends none of these: an automation may repeat it |
| closed gate, user pause, mode Off | nothing watched; a switch-off not sent yet stays for the next resume |
| any active reading once the pause of a try has been seen | a switch-off not sent yet is forgotten: the controller woke otherwise |
| `$FE` of a short charge | not watched; if the charge goes on into its slot or with the sun, the 60 s start then |

The pause of a try is Nova's own pause: a pause target, as for the user's, without a gate. The target lasts until 0xFE is read after its `$FS`, or 0x01 or 0x03; a lost `$FS` is thus sent again, and from the 0xFE on Nova's ordinary pause holds the controller. The gates stay open, so the dwell has passed and the minimum off time alone (F20) decides when `$FE` may leave.

While the sun decides, the pause of a try is a solar pause too (F20): the next start waits for a new steady surplus and the dwell, as `solar-divert` asks of every pause. The switch-off is kept until then. No exception: it would need a second way to a start in the solar rules.

No new gate, no new pause cause. A try is used when its `$FD` is sent or, without one, its `$FE`: a vehicle whose flag drops while the controller sleeps must not be paused every 90 s all night. One that is broken off before, by a restart of the controller or a wake that is not Nova's, does not count.

One series per plug-in, unless the vehicle charges or the user asks: a vehicle that is full looks the same as one asleep, and must not be shaken at each cloud.

### D3 The durations are 60 s, then 10 s and 30 s
60 s: the reports of a vehicle that starts by itself are of 7 s (R8). 10 s is R1 and more than the 3 s of R2; 30 s is R6. No setting: nobody can know the right value, and two tries cover all of them. Constants, in one place.

In time from the first start: 60 s, pause of 30 s, 10 s off, second start at about 100 s; third start at about 220 s; given up at about 280 s. In mode Solar each start comes at least 60 s later, and only with enough sun.

### D4 One more step before `$FE`, in the link
The target says how long the switch-off is, or none. For one with a switch-off the link sends: `$GS`; `$FD` as the next frame if the answer shows 0xFE, a vehicle, the relay open and no boot lock; then, once the time has passed, `$SC`, then `$FE` by the rules of today. "Next" has the bound that the link already has for such pairs (`JUST_DONE_MS`, 50 ms), and no other state may have been read since: F3 protects for 250 ms only, and a stalled turn can last longer. The answer can wait in the UART during such a turn, so its age alone proves nothing: the `$GS` itself must have left at most 100 ms before (a round trip takes 35 ms, 71 ms with a flash write). The runtime checks both again right before it writes the frame. Later, `$GS` is sent again; after two answers that came too late, the wake goes on without its switch-off. In any other case the rules of a resume apply without `$FD`, and a 0xFF that is not Nova's gets nothing. One `$FD` per resume decision.

### D5 Level, not sequence
A 0xFF is Nova's when the last `$FD` sent since Nova started is its own, answered or not, whatever was read since, controller restarts included (F11), or by D6. So a late `$AT`, a lost reply or a `$FD` that a restarting controller had buffered leaves no charger in 0xFF. A `$FD` from the console, also one typed during a switch-off, makes it foreign until another state is read.

From there, only the target counts: wake, `$FE` once the time has passed; anything else, `$FS` (F4). Once the `$FE` is sent, only a 0xFF read after its final answer counts as still disabled: the controller does not report 0x00, so the reading before stays for up to 250 ms, and the decision is already consumed. A `$FE` with a final answer that leaves 0xFF ends the decision as today: `$FS`, and an external stop. So a pause, a closed gate, Off or an update during the switch-off needs no case of its own.

### D6 At its start, Nova puts a disabled controller to sleep
If the first state read after a start of Nova is 0xFF and the option is on, it is taken as the link's own (F11) and as an external stop: `$FS` follows, and a user can resume. Not automatically: nothing says whether the user had just paused. With the option off, 0xFF is left alone as today; so turning it off during a switch-off ends that one at once with `$FS`.

A `$FD` typed on the console later is not Nova's and stays.

In `evse-core`, the 0xFF of a try, and only that one, counts as asleep wherever 0xFE does: the current asked, the button, a badge, `resume_check`, Off then Normal, `paused_by`, the status, and a local wake in `run_state.rs`. The current asked is 0 until the `$FE` of the try is sent, whatever the start policy, a pause and a resume in between included: otherwise load shedding counts a charge that does not run and lowers its cap too late.

### D7 The short charge is one more answer to "who decides"
At a counted plug-in (F21), with the option on and the decision "wait", or "sun" with a closed gate for lack of it, the schedule and the sun do not decide for a while: as in a Boost, without being one. It is part of the present decision itself (`decision_now`), so a resume during it is judged by it, and it is its own value there: the 8 A follow the decision in force, also while a start in progress keeps it past the 180 s. A schedule or solar charging turned off is no wait: nothing starts. It ends after 30 s of readings 0x03, at 180 s after the plug-in (up to 15 s later if a start is in progress, as for a slot), or when a Boost starts, a mode is chosen, the user pauses, a badge stops the charge, or the vehicle leaves.

- The start is Nova's ordinary automatic resume: no user pause, no external stop, gates open for the dwell of 30 s, minimum off time. So the vehicle charges about 30 s after the plug-in. No new way to a `$FE`.
- The current asked is the lower of the permitted current and 8 A: upstream's choice, since some old Zoes start at no less than about 7 A. It bounds the target, below every cap; it is not a new cap source.
- The end is the end of a slot: `$FS` at once, or the sun without its hold (F22). A pause by Nova, so the vehicle has not "finished".
- 180 s leave room for the dwell and a slow start. A vehicle that does not start in that time is left waiting: no try is made for a short charge.
- About 20 Wh on one phase, 50 Wh on three. The random delay of a slot does not apply.
- A badge that is required holds it like any other gate: a tap within the 180 s starts it, later the permission waits for the slot or the sun.
- A pause or an external stop from before the plug-in puts it off, within the same 180 s (owner's test, 2026-12-29: paused, unplugged, plugged in again, badge 9 s later, no short charge). A pause given after the plug-in ends it.
- Choosing mode Solar or Scheduled ends a user pause (owner, 2026-12-29): the sun or the schedule decides from there. Only a change of mode, since an automation may repeat it; an external stop stays. Mode Normal keeps the pause: it would start the charge at once.
- It is once per plug-in. R8 says that a door undoes it: nothing tells Nova.

Both options together are the sequence of R6.

### D8 What is shown
During a try the status is paused by Nova: minimum off time, then resuming. In 0xFF the presence is unknown, which the state already allows, and F18 keeps sessions and limits. The LEDs stay violet; the screen of the controller shows its own "disabled" for the 10 or 30 s.

One field is added to the state of the charger, `vehicle_wake`: null, `waking` from the pause of a try to its start while nothing else holds the charge, `no_answer` once given up. The Charge screen turns it into a sentence. For `no_answer` it says that the vehicle asks for no current: it may be full, wait for its own timer, or sleep. It cannot know which.

During the short charge the field is `short`, and `permitted_ma`, on MQTT too, is at most 8 A: the driver saw 10 A allowed while the car got 8 A. `binding` still names the lowest cap, so the Charge screen says "short charge" instead.

No MQTT entity: nothing needs one yet.

### D9 Vehicle page, existing protection
Both options are about the car, so they go on the Vehicle page and follow its protection. Opened, the worst that a stranger can do is to make a vehicle that does not start wait longer, or to allow 30 s of charge per plug-in; no limit and no protection depends on them. They have their own route, `installer/wake`, because the vehicle document belongs to the MQTT record, and one optional entry of the system record, applied at once, as `installer/led`.

## Failure modes

| During | Event | Result |
|---|---|---|
| watching | Nova restarts | nothing watched: no try before the next `$FE` |
| watching | the vehicle starts as `$FS` leaves | an ordinary pause (F1), then the start with its switch-off; at worst one more relay cycle |
| before `$FD` | `$GS` not answered | no `$FD`; the retries and "link down" of today |
| pause of a try, before `$FD` | Nova restarts | "paused externally", a resume works; with a gate closed, as in mode Solar, the hand-over of today. It covers gate pauses only; extending it is not worth it for 30 s on a car that had not started |
| pause of a try, before `$FD` | the controller restarts | the rules of today; the switch-off is forgotten |
| before `$FD` | the vehicle was unplugged | no vehicle in the answer: `$FE` alone |
| `$FD` | refused, or no answer and 0xFE read next | `$FE` alone |
| `$FD` | no answer, 0xFF read next | it was done: the time runs, then `$FE` |
| `$FD` | the controller wakes by itself between the reading and the frame | the relay is still open within the 50 ms (F3, D4); 0xFF, then `$FE` |
| switch-off | pause, Off, closed gate, end of a slot, update | `$FS`: 0xFE, an ordinary pause |
| switch-off | installer command | refused, presence unknown. A restart of the controller is accepted: see its row |
| switch-off | resume by the user, press on a button that Nova owns | accepted, nothing changes: it is already resuming |
| switch-off | press on a button that the controller owns | it wakes: the charge starts at the current set before |
| switch-off | badge stop, permission lost | the gate closes: `$FS`, an ordinary pause; the next tap is a start |
| switch-off | `$FS` typed on the console | the controller sleeps, the time still runs, then `$FE` |
| switch-off | the vehicle is changed for another in those 10 or 30 s | not seen, as the pilot is not read (F5): the session, the limit and the permission by badge of the first go on. Accepted: it takes a swap within 30 s on a car that had not started |
| switch-off | link down, then a factory reset or the option lost at the next start | 0xFF is foreign: left alone, relay open. Console `$FS`, or a power cycle |
| switch-off | cap lowered | `$SC` before `$FE`, as today (F7) |
| switch-off | link down | stays off, relay open; after the resync, D5 |
| switch-off | control turn stalled, target stale | no `$FE`; the watchdog, then the row below |
| switch-off | crash, restart or power cut of Nova alone | 0xFF read at the start: `$FS`, "paused externally", a resume works (D6) |
| switch-off | controller restart, or power cut of both | awake or locked (F10): the rules of today |
| switch-off | option turned off | `$FS` at once, an ordinary pause; no try follows |
| switch-off | `$FD` typed on the console | 0xFF is no longer Nova's: left alone, as today |
| `$SC` or `$FE` | refused, or no answer | the rules of today; 0xFF with a target other than wake gets `$FS` |
| after two tries | the vehicle still asks for nothing | connected, not charging, as today; `no_answer` |
| after | the vehicle takes -12 V for an error and stays stopped (F12) | unplug and plug in; it had not started anyway |
| short charge | load shedding, limit, fault, Off, user pause | the charge stops or never starts, by their own rules; the 180 s go on |
| short charge | Nova or the controller restarts | not resumed: no plug-in is counted (F21) |
| short charge | the presence flag does not show a vehicle that arrives while the controller sleeps (task 2.13 of `v1-real-charger-validation`) | no short charge; the pause goes on as today |
| rollback | an older image starts on 0xFF | it leaves it alone: power cycle of the charger. By F16, only if a new image crashes during a switch-off before it is marked valid |

Invariants, each with a random test:
- the relay of the model is open whenever it processes a `$FD` of Nova's, with stalled turns, late `$AT` and local wakes between the frames;
- with a target other than wake, 0xFF from Nova gets `$FS`, never `$FE`; once the target rests, the model is not left in 0xFF by a `$FD` of Nova's, lost replies and controller restarts included; a console `$FD` is never undone;
- two `$FD`, and two pauses of a try that reached its `$FE`, at most between two of: a reading of 0x03, an unplug, a resume or Boost by the user;
- no short charge in mode Off, during a user pause or an external stop, or with a gate closed other than for the sun or the schedule; never above 8 A nor the permitted current, the 15 s after its end included;
- with both options off, the frames are those of today.

## Risks / Trade-offs

- [Nobody has seen it wake a vehicle] → off by default; the texts say "may help"; the guide asks users to report the model and what happened.
- [A full vehicle gets two switch-offs] → once per plug-in, and never after a charge that it ended itself.
- [A vehicle that takes more than 60 s to start, or waits for its own timer] → two switch-offs at most, then nothing more for that plug-in; the option can be turned off.
- [R7 and R8: nothing helps] → `no_answer` tells the driver instead of a silent "connected".
- [The short charge draws from the grid in mode Solar] → its text says so.
