# Design: m2-schedule-boost

## Context

The charger decides on core 1 with one resolver (caps min-combined, gates AND-ed). `m2-solar-divert` added mode Solar: a cap, and a wait that accepts a resume and starts the charge hours later (its D6b). `m2-session-limits` adds a gate and the "session so far" on core 1. This change adds a second reason to wait, time, and a way to pass over both waits, Boost. The two change the same question, "does the mode allow charging now?", hence one change.

Crates touched: `evse-core` (time, slots, decision, Boost), `config` (user record, validation), `api` (resource, commands, state). `firmware/esp32` only wires them.

Evidence levels: [code] read at `d9a86584`; [L1], [L2], [L3] as usual; [est] estimated, to be measured.

| # | Fact or assumption | Evidence |
|---|---|---|
| A1 | The time server is already a setting (Installer page, `pool.ntp.org`, applied at restart). There is no time zone anywhere: Nova knows UTC only | `clock.rs`, `sntp.rs`, `InstallerSystem.svelte` [code] |
| A2 | The clock goes on without Internet while Nova is powered; it is unset after every start until a sample, asked at 0, 30, 90, 210, 450 s, then every 300 s | `wall-clock` spec, `user.rs` [code] |
| A3 | `Charger` runs a full evaluation at least every 1000 ms | `REFRESH_MS` [code] |
| A4 | Settings owned by core 0 reach core 1 as a level, read at every turn (`GRID_SETTINGS`), and a stored mode Solar with the option off is harmless | `shared.rs`, `control.rs` [code], `m2-solar-divert` D7 |
| A5 | `Solar` starts again from `Off` whenever it is not selected, and enters a running charge as "following" | `solar.rs` [code] |
| A6 | `Gates` is a `u8`, full after `m2-session-limits` | `constraints.rs` [code] |
| A7 | A user write of about 25 B costs at most 0.0099 sector erases; the owner's target is 20 years in normal use | `m1-config` D6 [L1] |
| A8 | UI: 7,480 B free before `m2-session-limits`; `release esp32` 92,864 B under its gate | `m2-solar-divert` D11 [L1] |
| A9 | The browser knows every zone and its changes (`Intl`); the zone list needs a browser of 2022 or later | MDN; to be checked by the tests of 4.2 |
| A10 | The mode selector was drawn for up to four modes | `web-ui` spec |

## Goals / Non-Goals

**Goals:** cheap hours without thinking of it; the sun by day and a top-up at night; "now" in two taps, that undoes itself; hours that stay right all year.

**Non-Goals:** a protection; prices; a current per slot; an end time to reach; anything that needs the Internet once the time is known.

## Decisions

### D1. One question per turn: who decides now?

The mode stays what the user chose. Each control turn works out who decides:

| Mode | Boost runs | In a slot, goal not reached | Otherwise, sun option on and solar enabled | Otherwise |
|---|---|---|---|---|
| Normal | (not possible) | Full | Full | Full |
| Solar | Full | Sun | Sun | Sun |
| Scheduled | Full | Full | Sun | Wait |
| Off | (not possible) | gate "mode Off" | same | same |

- **Full**: as mode Normal, no solar cap.
- **Sun**: the solar law is selected, exactly as in mode Solar.
- **Wait**: `Gate::Schedule` is closed. "Goal reached" and "time unknown" are reasons to be in the last columns, not gates of their own.

A small pure function of (mode, Boost, time, schedule, session so far). Nova never writes the mode, so an edge writes nothing.
*Alternative:* the schedule sets the mode at each edge. Two writes a day per slot, a lost edge after a power cut, and a user's choice overwritten.
*Alternative:* upstream's priorities between claims. Nova has none by principle: gates and caps only combine.

### D2. Slots: the present time, not events

`{days, start, end}` in local minutes. In a slot when `day in days and minute >= start` or `day before in days and minute < end`, for `end <= start`; otherwise the simple test. Judged at every turn from the present local time (result kept for the present minute), so a corrected clock, a restart at 03:00 or a changed slot need no special case. Six slots cover two tariffs with week days and week-ends apart [design choice].

The night of the clock change: local minutes do not exist or exist twice, and the test follows by itself. One relay cycle more, once a year, for a slot that starts or ends inside the repeated hour. Accepted.

An edge is seen within one turn, 1 s at most (A3); `$FS` follows as for any gate; the start waits for the resume dwell of 30 s, as after any gate. So "22:00" starts at 22:00:30 [code].

### D3. Time zone: a rule, not a table

Nova stores `{name, offset_min, summer: {offset_min, start, end}}`, each change being "the Nth or last weekday of a month, at this local minute". This holds the same information as a POSIX zone rule, already split into numbers: strict validation and no text to parse on the charger. Local time is about 60 lines of integer arithmetic, no dependency.

- **The browser gives the rule.** It knows all zones; the UI samples the offsets of the chosen zone, finds the two changes of a year, and checks the rule against the browser for three years. No zone table in the 110 KB of the UI, none in the firmware.
- **Zones with no yearly rule** (Morocco, Israel and a few others, counted by the tests): the present offset, and a sentence that says to save again after a change.
- **A law that changes** (the European Union dropping summer time): save the page once with an up-to-date phone. The guide says so.
- **Who may change it:** everyone, like the slots; it changes nothing but their meaning. So it is stored and sent with them, and not in the installer's system settings beside the time server.
- **Proof for the user:** the page shows the charger's own local time, from the state. A wrong zone is seen at once.

Nothing changes for the time server (owner, 2026-12-24).

### D4. Time unknown

Outside every slot. The sun option and Boost do not need the time. The screen says "waiting for the time from the Internet".
A Nova restart inside a slot, during a charge, therefore costs one pause until the first sample: seconds with the Internet, plus the dwell. Updates never run during a charge, so this means a crash or a power cut.
*Alternative considered:* keep the time across a software restart in RTC memory. More state to trust for one rare relay cycle. Not now.

### D5. A resume while waiting

D6b of `m2-solar-divert` is generalised, not copied: "solar alone closes the gate" becomes "Nova only waits":
- the closed gates are exactly `Schedule`, every cap at least 6000 mA; or
- the closed gates are exactly `BelowMinimum`, the sun decides, and every cap but the solar one is at least 6000 mA.

`resume_waits_for_sun`, `wait_for_sun` and `press_stays_paused` keep their logic with this test, and lose "sun" in their names. The mode Solar suite must pass unchanged.

When Wait becomes Sun or Full in between, nothing special happens: the pause is Nova's, and ends by the same rules.

### D6. End of a slot, of the goal, of a Boost

The owner wants the stop on time. But `Solar` enters a running charge with its hold: 5 min at 6 A at the peak price, every morning. So when the clock hands a running charge to the sun:
- the needed readings are live and the newest are enough: the charge goes on, as if mode Solar had been chosen, hold included for later clouds;
- otherwise the cap is 0 mA in the same turn.

`solar::Turn` gets one flag, "the previous turn was Full with the same mode". A change of mode by the user keeps its present rule. The same applies to the end of a Boost: one rule for the three ends.

### D6b. A start in progress finishes first

`$FE` may have left 1 s before the slot ends or the Boost is stopped. Closing the gate then breaks two rules at once: `solar-divert` keeps the cap at 6 A or more until the outcome of a start is read, and a resume cut before its answer must keep the external stop it ended. So a decision that **was already Full** is kept while a start is in progress (the latch of `m2-solar-divert`, 15 s at most), then changes. The latch never makes a decision Full, and the release of the boot lock of a sleeping controller does not set it (`m2-session-limits` D4b). A pause, Off, the other gates and the caps never wait.

### D7. Boost

None, until a time, or until unplug: in the charger, monotonic, RAM, no clock needed. "Until unplug" is a choice of its own (owner), not the longest time. Started without a car, it runs until the next car leaves.

- **Accepted** when `resume_check` would accept with Boost in force and no reached session limit, except that the minimum off time defers instead of refusing (the state shows the countdown, as for Off to Normal). Then `decide_resume`, and the undo of a button resume is dropped, as for a resume. The check must run on a resolution made **with the Boost applied**: `resolve_now` holds the solar cap of the last turn, and `command()` looks again at the older resolution. Otherwise a Boost at night answers "gate closed", or is accepted and does nothing (design review).
- **Refused behind load shedding at 0 A**, like a resume: the answer names it. Once running, a Boost outlives a shedding pause.
- **No vehicle needed**: start it, then plug in. Its time runs from the tap.
- **Ends** by the table of the spec. "Unplugged" is the debounced presence of the energy meter going from true to false.
- **Mode Normal refuses it**: nothing to pass over, and "Boost" there would suggest more current than the limit.
- **Stopping it gives the charge back to the mode, not to a pause** that the Boost had ended: the banner says when the charge starts next, and "Stay paused" is there.
- **Lost at a restart** (owner). After a crash in the night the car waits again; the screen shows no Boost.

| | Boost | Raising temporary limit | Mode Normal |
|---|---|---|---|
| Changes | when | how much | when |
| Ends by itself | yes | yes | no |
| Needs the clock | no | yes | no |

The second is what the code calls "a boost" today: comments, test names, one spec scenario. They become "raising temporary limit"; no behaviour changes. MODIFIED cannot rename a scenario, so the requirement is removed and added under a new name, word for word.

### D8. Storage and wear

The schedule belongs to core 0 (validated there, sent to core 1 as a level, A4) and to the **user record**: no password protects it, so it must not share the installer's record, which holds the current limits.

The settings, the session limit and the schedule are three parts of the one value that `UserWriter` compares and writes (`m2-session-limits` D6). User record v3 = v2 plus the schedule. Written in v3 only when the schedule is not at its default or the mode is Scheduled; otherwise v2 or v1 as in `m2-session-limits` D6. Before the image mark, in an older format, the candidate itself is reduced: without the schedule, and mode Scheduled written as Off, the only mode that never charges at the wrong time. After the mark the comparison by value stores the rest.

`UserWriter` compares and writes one value: settings from core 1, schedule from core 0. So one record never holds mode Scheduled without its slots. Normal to Scheduled is urgent, like Normal to Solar.

| Case | Writes a day | Sector erases a day [est, 0.02 per write of about 140 B] | Lifetime |
|---|---|---|---|
| Normal use: a few mode changes, one session limit, 3 h of charging | 45, of which 37 for the meter | 0.6 | centuries |
| Slot edges, goals, Boosts, time samples | 0 | 0 | |
| Automation that changes a limit every second | 2,880 | 58 | about 23 years |
| Hostile change of mode without a pause (Normal, Scheduled, Off in every 10 s) | 25,920 | 518 | about 2.6 years of continuous attack (about 5 today, with Solar) |

A typical record (two slots, "Europe/Paris") is about 75 B, half of the worst case. To be measured with the wear run of `nova-nvs` (task 2.4). If the third row falls under 20 years, the name of the zone leaves the record first: it is the largest part and only for display.

### D9. API, state

`GET`/`PUT /api/v1/schedule`, two Boost commands, `schedule` and `boost` in the state (spec `local-api`). The document of the slots is not in the state: it is read once and again when `rev` moves, like the installer resources. `duration_s` of a Boost is required, null meaning until unplug; `boost` is null or `{"left_s": ...}`, with null for no time. `next_minute` is worked out by the charger from the slot edges, so that the UI, and later Home Assistant, do not repeat the slot rules.

### D10. UI

- **Settings, Schedule**, first in the list because it needs no PIN: switch; slots (days as seven toggles, two native time fields); goal; sun option; time zone and charger time; save.
- **Charge screen:** fourth mode "Scheduled" ("Programmé"); the banner of the spec; Boost as a second button beside the main action, which opens a small choice: 1 h, 2 h, 4 h, until unplugged.
- French words: "Programmation", "Plage", "Boost", "Charger maintenant, sans attendre le soleil ni l'horaire".
- Help topics: `schedule`, `goal`, `time_zone`, `boost`. Guides: a page `scheduled-charging.md` in both languages with three examples (cheap night hours; sun by day and top-up at night; "I need the car now"), and the vocabulary limit, session limit, goal, Boost in one table.

### D11. Budgets

| Item | After `m2-session-limits` [est] | This change [est] |
|---|---|---|
| UI gzip, limit 110,592 B | about 105,000 B | + 5 to 6 KB: **at or just over the limit** |
| Image `release esp32`, gate 1,372,864 B | about 1,290,000 B | + 25 to 30 KB, about 50 KB left |
| Image `release esp32s3` | about 56 KB left | about 27 KB left |
| State buffer | 2,960 B | + about 160 B: 3,120 B, + 160 B per stream and per reply, + 320 B on the upload reserve |
| Heap, classic, 3 streams | about 64,000 B for a need of 62,088 B | about 63,500 B for 62,400 B |
| Heap, esp32s3, 2 streams and an upload | about 700 B over the need | about 60 B over: **too thin**, so `MAIN_BYTES` of the esp32s3 is lowered (its main stack has room); probe 0.2 |
| Static RAM, classic | at the floor | + 400 to 700 B (schedule on core 1, in the level cell, and in the four copies of the writer), from `MAIN_BYTES`; probe 0.2 |

**The UI limit.** Measured before any code by a prototype (task 0.3), with the shared pieces of `m2-ui-size`. If it does not fit, the limit becomes 118,784 B (+ 8 KiB), accepted by the owner on 2026-12-24 for that case only: the image has the room. More than that is asked again.

## Invariants (each has a test task)

- INV1. With the schedule off and no Boost, every decision is the one of today, in the three modes.
- INV2. In every turn the permitted current is at most the lowest cap other than the solar one, Boost or not.
- INV3. The schedule, the goal, the clock and the end of a Boost never end a user pause or an external stop.
- INV4. A slot start gives at most one `$FE`, and never within 30 s of the last pause.
- INV5. In mode Scheduled with an unknown time and no Boost, nothing charges but by the solar rules.
- INV6. In a slot or not depends only on the present local time and the slots: same time, same answer, whatever happened before.
- INV7. No Boost survives a restart, an unplug, a pause or a change of mode.
- INV8. No flash write is caused by time, a goal, a slot or a Boost.
- INV9. A stored record never starts Nova in mode Scheduled without the slots that were in force with it.
- INV10. A change to Off is stored as fast as today.
- INV12. While a start of Nova's is in progress, 15 s at most, a decision that was Full stays Full, and one that was not never becomes Full because of it.
- INV11. Local time in Rust equals the browser's for every zone with a yearly rule, for three years.

## Failure modes, by step

Steps: S1 schedule saved; S2 slot starts, `$FE`; S3 slot ends, `$FS`; S4 waiting; S5 Boost; S6 the clock.

| Step | Error | Power cut | Restart of Nova | Concurrent request | Client gone | Stale or lost input |
|---|---|---|---|---|---|---|
| S1 | Invalid: 422, nothing changed. Write fails: it applies, unsaved, warning as today | Within 30 s: the previous schedule is back, unless the mode was changed too (stored at once, together) | Planned: stored first | Two clients: last one wins, `rev` shows it to the other. Turned off while mode Scheduled is chosen: outside every slot, no charge | Accepted: it applies | n/a |
| S2 | `$FE` refused: "paused externally", as today: the car is not charged in the morning, the screen says it | Clock unset: S6 | Before `$FE`: pause handed over, clock unset, then the slot. No confirmed pause to hand over (Nova alone lost power): "paused externally", a resume is needed, as today | Pause, Off before `$FE`: they win | n/a | Heartbeat or state stale at 22:00: the gate holds, the charge starts 30 s after it reopens |
| S3 | `$FS` lost: sent again | The controller starts locked, Nova pauses at boot | `$FS` at boot: outside the slots, or time unknown | Boost at 06:00:00: judged in order, either way at most one cycle | n/a | Link down at 06:00: the car goes on at the fallback current until the link is back. Nova cannot do better |
| S4 | n/a | Car still connected: waits again, by the present time. The controller is put to sleep and unlocked (`m2-session-limits` D4b), so a car that leaves or comes is seen; not with the delay timer of the controller enabled, whose lock stays while it waits: the kWh of the next car then count on toward the same goal | Handed over | Resume: accepted, waits. Boost: starts | n/a | Unplug and plug-in while waiting: a new session, the goal counts from 0 |
| S5 | Refused: nothing changed, the reason is named. Stopped just after `$FE`: D6b | Lost | Lost | Two Boosts: the last time wins. Boost and Off: the last command wins | It runs to its time | Unplug not seen (cars swapped during a link cut): it runs to its time, or, without a time, until the next unplug that is seen. The screen shows it all along |
| S6 | Wrong but plausible time from the server: wrong hours, until the next sample, 1 h. Not a protection | Unset until a sample: outside the slots | Same | Zone changed: applies at once | n/a | No Internet after a start: no slot at all; the screen says it, Boost and the sun work |

Damaged user record: mode Off, no schedule, as today.

## Risks / Trade-offs

- **R1. A house without Internet** never knows the time after a power cut: the slots do not work. Said on the page. The time server can be a box on the local network.
- **R2. Shared solar code** (D5, D6): the mode Solar suite unchanged, and INV1.
- **R3. Many cars sleep** when nothing comes for hours, and may ignore a start at 22:00. Only real cars can tell: `v1-real-charger-validation`.
- **R4. Every charger starting at 22:00:30** in a street: a random start is out of scope for v1, noted for later.
- **R5. The goal is not the battery level.** The guide explains it in kWh and in rough km.
- **R6. RAM and UI at their limits** (D11): probe before code, measured after each group.
- **R7. Four modes, a goal, a session limit, a temporary limit and Boost** are many ideas. Everything new is off or hidden until used, and one table in the guide separates them.

## Migration Plan

Additive; `api_version` unchanged; no record rewritten by the update. Before going back to an older image: choose Normal, turn the schedule off and remove its slots and zone ("Clear the schedule" on the page), then wait 30 s. Otherwise that image starts in mode Off at 6 A with "user settings lost".

Later work is not blocked: Home Assistant can write the schedule and start a Boost with the same commands; a "ready at" target would be one more row of D1.

## Owner decisions (2026-12-24)

| Question | Answer |
|---|---|
| Schedule and solar together | Mode Scheduled; option "charge with the sun outside the slots" |
| "Charged enough" | Optional goal in kWh since plug-in, sun included; else the car stops by itself |
| What Boost is | "Charge now", within the chosen current limit; a time, or until unplug, as the user chooses; for kWh, add a session limit |
| Time unknown after a power cut | Wait for the time and say so; sun and Boost still work |
| End of a slot | Stop on time, go on at the next slot |
| Restart | Slots and mode kept, Boost lost |
| Who may change what | Slots and Boost: everyone on the network |
| Time | The time server exists already; the time zone was missing |
| UI size limit | 118,784 B (+ 8 KiB) accepted if the prototype of 0.3 shows that 110,592 B is not enough |

Defaults announced, no objection so far: 6 slots, to the minute; a slot belongs to the day it starts; Boost refused in Off, not offered in Normal; a pause ends a Boost. **Changed, then confirmed by the owner on 2026-12-24:** the end of a slot or of a Boost without sun stops at once, instead of holding 6 A for 5 min (D6).
