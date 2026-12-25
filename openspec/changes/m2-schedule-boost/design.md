# Design: m2-schedule-boost

## Context

The charger decides on core 1 with one resolver (caps min-combined, gates AND-ed). `m2-solar-divert` added mode Solar: a cap, and a wait that accepts a resume and starts the charge hours later (its D6b). `m2-session-limits` adds a gate and the "session so far" on core 1. This change adds a second reason to wait, time, and a way to pass over both waits, Boost. The two change the same question, "does the mode allow charging now?", hence one change.

Crates touched: `evse-core` (time, slots, decision, Boost), `config` (user record, validation), `api` (resource, commands, state). `firmware/esp32` only wires them.

Evidence levels: [code] read at `d9a86584`, the facts of `m2-session-limits` read again at `782786fa` (task 0.1); [L1], [L2], [L3] as usual; [est] estimated, to be measured.

| # | Fact or assumption | Evidence |
|---|---|---|
| A1 | The time server is already a setting (Installer page, `pool.ntp.org`, applied at restart). There is no time zone anywhere: Nova knows UTC only | `clock.rs`, `sntp.rs`, `InstallerSystem.svelte` [code] |
| A2 | The clock goes on without Internet while Nova is powered; it is unset after every start until a sample, asked at 0, 30, 90, 210, 450 s, then every 300 s | `wall-clock` spec, `user.rs` [code] |
| A3 | `Charger` runs a full evaluation at least every 1000 ms | `REFRESH_MS` [code] |
| A4 | Settings owned by core 0 reach core 1 as a level, read at every turn (`GRID_SETTINGS`), and a stored mode Solar with the option off is harmless | `shared.rs`, `control.rs` [code], `m2-solar-divert` D7 |
| A5 | `Solar` starts again from `Off` whenever it is not selected, and enters a running charge as "following" | `solar.rs` [code] |
| A6 | `Gates` is a `u8`, full after `m2-session-limits` | `constraints.rs` [code] |
| A7 | A user write costs at most 0.0099 sector erases in v1, 0.0092 with a session limit, 0.0134 with a temporary limit too (34 B, the largest record today); the owner's target is 20 years in normal use | `m1-config` D6, `m2-session-limits` D6 [L1] |
| A8 | After `m2-session-limits`, its last task on the web UI (4.5) not counted: UI 5,827 B free, `release esp32` 82,336 B under its gate | `m2-session-limits` D9 [L1 size] |
| A9 | The browser knows every zone and its changes (`Intl`); the zone list needs a browser of 2022 or later | MDN; to be checked by the tests of 4.2 |
| A10 | The mode selector was drawn for up to four modes | `web-ui` spec |
| A11 | The version of a user record follows its value, before the image mark too: a v2 record whose limit ends is written in v1. Before the mark a record may be written in the version read or any older one, in v1 if none was read | `UserRecord::version`, `user_write`, `FormatGate::may_write` [code], tests of `502a992b` [L1] |
| A12 | A mode command and a schedule change can both be accepted only inside one control turn: core 1 reads the settings of core 0 at the start of the turn, and publishes the new mode before it wakes the handler | `observe_grid`, `Turn::commands` in `control.rs` [code] |
| A13 | Without an installer session a page sees `clock.state` (`unset` or `synced`), not the time server | `state.rs`, `openapi.yaml` [code] |
| A14 | The meter is saved every 300 s while it changes; a pause does not end the session nor save it sooner | `ENERGY_SAVE_PERIOD_MS`, `save_due_ms` [code] |
| A15 | A planned restart waits for a change of mode that is due and for a session limit that became reached, not for the other user settings | `user_write_due`, `restart_waits_for_user_write` [code] |
| A16 | After a change to a mode that charges, only Off, and Solar over a stored Normal, are stored at once; any other change of mode waits up to 10 s. A session limit that becomes reached is stored at once too | `mode_urgent`, `reaches_limit`, `due_ms` [code] |
| A17 | Three `$FE` or `$SB` in a row without an answer take the link down, about 6 s after the first one (2 s each), sooner with a bare `$NK`; the `$SC` answered before each one no longer hides them. The heartbeat gate then closes, which cancels the resume: an external stop that it had ended is back, in mode Solar too | `attempt_failed`, `go_down`, `reset_boot`, `evaluate` [code], `scenario_wake_never_answered` [L1, link alone] |
| A18 | `$FE` and `$SB` leave right after a `$SC` that was applied; a target that changes between the two is taken into account, so no `$FE` leaves after the end of a slot | `start_action`, `poll_transmit` [code], `m2-session-limits` D4c |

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
- **Schedule off, or without a slot or a zone, in mode Scheduled:** Wait, whatever the sun option. Only the race of D8 leads there.

"The sun decides" means this table, everywhere: cap, hold, state, screen. `in_slot` is a fact about the clock. With the goal reached, the sun may decide inside a slot.

A small pure function of (mode, Boost, time, schedule, session so far). Nova never writes the mode, so an edge writes nothing.
*Alternative:* the schedule sets the mode at each edge. Two writes a day per slot, a lost edge after a power cut, and a user's choice overwritten.
*Alternative:* upstream's priorities between claims. Nova has none by principle: gates and caps only combine.

**The goal** is compared with the session so far at each turn; nothing about it is latched or written (INV8). After a restart the count goes on from the last save of the meter, 300 s of charging behind at most (A14): each power cut can add that much, 0.9 kWh at 11 kW. A reached session limit is stored and still holds. A session ends when Nova sees the car leave; a car swapped behind the boot lock is taken for the first one (S4).

### D2. Slots: the present time, not events

`{days, start, end}` in local minutes. In a slot when `day in days and minute >= start` or `day before in days and minute < end`, for `end <= start`; otherwise the simple test. Judged at every turn from the present local time (result kept for the present minute, and dropped when the slots, the zone or the clock change), so a corrected clock, a restart at 03:00 or a changed slot need no special case. Six slots cover two tariffs with week days and week-ends apart [design choice].

The night of the clock change: local minutes do not exist or exist twice, and the test follows by itself. One relay cycle more, once a year, for a slot that starts or ends inside the repeated hour. Accepted.

**The next change** is looked for in UTC: the edges of the slots over the next 15 days, under both offsets, and the clock changes themselves; it is the first instant at which "in a slot" differs from now. So a minute that does not exist is never announced, and one that comes twice is found at each passage. 15 days, because a slot of one day a week can lose a week to the missing hour. The state gives it as a local minute counted from the Monday of the present week, 10,080 or more in a later week. On the Sunday of the repeated hour, at the first 02:55 (8815), the second 02:10 is 8770 and the one of the next Sunday 18,850. No byte is added.
*Alternative:* the minutes left, beside the local minute: 20 B in each state for the same information.

An edge is seen within one turn, 1 s at most (A3); `$FS` follows as for any gate; the start waits for the resume dwell of 30 s, as after any gate. So "22:00" starts at 22:00:30 [code].

### D3. Time zone: a rule, not a table

Nova stores `{name, offset_min, summer: {offset_min, start, end}}`, each change being "the Nth or last weekday of a month, at this local minute". This holds the same information as a POSIX zone rule, already split into numbers: strict validation and no text to parse on the charger. Local time is about 60 lines of integer arithmetic, no dependency.

- **The browser gives the rule.** It knows all zones; the UI samples the offsets of the chosen zone, finds the two changes of a year, and checks the rule against the browser for three years. No zone table in the 110 KB of the UI, none in the firmware.
- **Zones with no yearly rule** (one in the browser's list with tzdata 2026e, `America/Santiago`, whose changes at 24:00 no rule of ours can say; counted by the tests): the present offset, and a sentence that says to save again after a change.
- **How far the rule is checked:** three years from the day it is saved. A few zones (Israel, Greenland, Egypt) have a rule that ours follows for three years and misses by one week in a later one: checked over six years they would keep a fixed offset, an hour wrong for half of each year until someone saves again, which is the greater harm (tried in 5.6).
- **A law that changes** (the European Union dropping summer time): save the page once with an up-to-date phone. The guide says so.
- **Who may change it:** everyone, like the slots; it changes nothing but their meaning. So it is stored and sent with them, and not in the installer's system settings beside the time server.
- **Proof for the user:** the page shows the charger's own local time, from the state. A wrong zone is seen at once.

Nothing changes for the time server (owner, 2026-12-24).

### D4. Time unknown

Outside every slot. The sun option and Boost do not need the time. The screen says that the charger does not know the time yet; the page adds that it asks the time server set on the Installer page, and that without one the slots do not start. This is right for a blank server, one that does not answer, and one on the local network. The page cannot tell them apart without an installer session (A13).
*Alternative:* a field "no server" in the state, 15 to 20 B in each one, for a setting that is blank only on purpose.
A Nova restart inside a slot, during a charge, therefore costs one pause until the first sample: seconds with the Internet, plus the dwell. Updates never run during a charge, so this means a crash or a power cut.
*Alternative considered:* keep the time across a software restart in RTC memory. More state to trust for one rare relay cycle. Not now.

### D5. A resume while waiting

D6b of `m2-solar-divert` is generalised, not copied: "solar alone closes the gate" becomes "Nova only waits":
- the closed gates are exactly `Schedule`, every cap at least 6000 mA; or
- the closed gates are exactly `BelowMinimum`, the sun decides, the solar option is on, and every cap but the solar one is at least 6000 mA.

The test is `solar_alone_closes` today. `gates_beyond_waits` puts a reached session limit aside before it, for the resume check and for the release of the boot lock (`pause_unlocks`): both then take the schedule gate with no rule of their own. `resume_waits_for_sun`, `wait_for_sun` and `press_stays_paused` keep their logic with this test, and lose "sun" in their names. The mode Solar suite must pass unchanged.

When Wait becomes Sun or Full in between, nothing special happens: the pause is Nova's, and ends by the same rules. When Full ends under a start without an answer, D6b applies first.

### D6. End of a slot, of the goal, of a Boost

The owner wants the stop on time. But `Solar` enters a running charge with its hold: 5 min at 6 A at the peak price, every morning. So when the clock hands a running charge to the sun:
- the needed readings are live and the newest are enough, with the lowest current that the car may have drawn in them: the charge goes on, as if mode Solar had been chosen, hold included for later clouds. With the highest one, as in mode Solar, a Boost stopped before the meter saw the car took the car's own current for sun, and held 6 A for 5 min at night (found in group 3). So a hand-over may stop once without need when the car's current is not read or still rises (`$GG` silent for 2.5 s, or about 10 s after a start): the cost is one pause, until the sun has been steady again;
- otherwise the cap is 0 mA in the same turn.

`solar::Turn` gets one flag, "the previous turn was Full with the same mode". A change of mode by the user keeps its present rule. The same applies to the end of a Boost: one rule for the three ends. After a goal reached in a slot, the sun decides until the next plug-in, hold included: a later cloud does not give the slot its current back.

### D6b. A start in progress finishes first

`$FE` may have left 1 s before the slot ends or the Boost is stopped. Closing the gate then breaks two rules at once: `solar-divert` keeps the cap at 6 A or more until the outcome of a start is read, and a resume cut before its answer must keep the external stop it ended. So a decision that **was already Full** is kept while a start is in progress (the latch of `m2-solar-divert`, 15 s at most), then changes. So is Sun when nothing would decide after it (safety review of group 3): the user takes mode Scheduled outside the slots, or turns the sun option off, just after the sun started the charge. Closing the gate at once would send `$FS`, and the 0xFE read next would look like a start that failed, an external stop: the night slot would start nothing. The exception is solar charging disabled by the installer: there is no cap left to hold the start at, so the gate closes at once. A start without an answer is then cancelled at once as well, and gives an external stop back, as behind any other closed gate; an answered one is decided by the next reading, so a controller that Nova puts to sleep before it was read awake counts as stopped externally. The latch never makes a decision Full, and the release of the boot lock of a sleeping controller does not set it (`m2-session-limits` D4b). A pause, Off, the other gates and the caps never wait.

**No answer.** The decision leaves Full, or Sun for Wait, and the start command (`$FE`, or `$SB` for a run) still has no final answer, 15 s after the first one. The resume behind it is then cancelled (`cancel_resume`, as for any other closed gate) and does not become a wait: an external stop that it was to end is in force again. What allowed the start is gone, and nobody knows what the controller did. The next slot starts nothing. If a later reading shows the controller awake, the wake is proved: the stop ends (`on_state`), `$FS` is sent, the pause is Nova's.

Most often the link is down before those 15 s (A17): its closed gate already cancels the resume, with the same result. Losses alone never get that far: with every pattern of losses over the first 16 frames of a start (65,536), it was answered or the link was down within 11.1 s, since a lost `$SC` is sent again at once and three misses take the link down [L1]. The 15 s are reached only with a refused `$SC` that does not tell the current in force, which none of the controllers read (v7, v8, v9) sends. The rule stays as the bound of the latch.

**A resume made during the latch.** The Boost is stopped, `$FE` has no answer, and the user resumes: it is accepted, since the decision kept is still Full. What allowed the start was gone when they did, so the end of the start says nothing of it: it is not cancelled, it waits, as one made in the evening does. A Boost is no such resume: its own end takes it back.

Not concerned:
- A resume whose start command has not left: it waits, as one made in the evening does.
- An answered one: the next reading decides, as today.
- Mode Solar, where a cloud takes nothing back of what the user asked: the wait of today, unchanged. With A17, a `$FE` that is never answered gives the external stop back there too: so it was before this change, it errs on the side of a car that waits, and the scenario "Cloud in mode Solar" says "the link stays up".

**A change of mode by the user** (found in group 3). When the sun decides afterwards, it decides at once, as from Normal to Solar today (INV1): the law itself holds 6 A until the start is read, and an unanswered resume waits for the sun, also when the change ends a Boost. When nothing decides afterwards (mode Scheduled outside the slots), it is an end of Full like the others: latched, then an unanswered resume is cancelled.

A resume by command, cut by the end of a slot, could be said to stand as under a cloud. One rule for every end of Full is smaller, and errs on the side of a car that waits, with "paused externally" on the screen.

### D7. Boost

None, until a time, or until unplug: in the charger, monotonic, RAM, no clock needed. "Until unplug" is a choice of its own (owner), not the longest time. Started without a car, it runs until the next car leaves.

- **Accepted** when `resume_check` would accept with Boost in force and no reached session limit, except that the minimum off time defers instead of refusing (the state shows the countdown, as for Off to Normal). Then `decide_resume`, and the undo of a button resume is dropped, as for a resume. The check must run on a resolution made **with the Boost applied**: `resolve_now` holds the solar cap of the last turn, and `command()` looks again at the older resolution. Otherwise a Boost at night answers "gate closed", or is accepted and does nothing (design review).
- **Refused behind load shedding at 0 A**, like a resume: the answer names it. Once running, a Boost outlives a shedding pause.
- **Sent again, it is a new resume** (owner's rule for a reached limit): after the limit was reached it ends the limit and the charge goes on without one; before, the limit stays and will stop the charge. A refused one leaves the running Boost and the limit as they are. The choice on the screen says so while a limit is reached.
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

The settings, the session limit and the schedule are three parts of the one value that `UserWriter` compares and writes (`m2-session-limits` D6). User record v3 = v2 plus the schedule.

**The version follows the value** (A11): v3 with a schedule that is not at its default or mode Scheduled, v2 with a session limit only, else v1. Before the image mark no version newer than the one read is written (v1 if none was read): what does not fit is left out of the candidate itself, and mode Scheduled is written as Off, the only mode that never charges at the wrong time. An image that reads v3 reads v2 and v1, so a schedule cleared before the mark gives v1 at once and nothing is left to convert. After the mark the comparison by value stores the rest. The code of `m2-session-limits` already keeps a limit for a record read in v2 or later (`limit_fits` asks `may_write`, A11); the schedule needs the same test with its own version.

**Mode and slots in one record.** `UserWriter` compares and writes one value: settings from core 1, schedule from core 0. But core 1 judges a mode by the schedule read at the start of its turn, and core 0 a schedule by the last mode published: inside one turn both can say yes (A12), and one value then holds mode Scheduled with no schedule. The pair can only form with the schedule turned off first: once core 0 has observed mode Scheduled, it refuses to turn the schedule off. While the two do stand together, saving a schedule that is still off is refused too, so the user turns it on or chooses another mode.

| Option | RAM, classic | Result |
|---|---|---|
| **Reduce when writing (chosen)**: the candidate writes mode Scheduled as Off when the schedule beside it is off, or has no slot or zone; such a pair is refused when read | 0 B | INV9 holds for every order and cut, since the pair is judged where it is written. Off waits for nothing. Until the user chooses, nothing charges (D1), and the screen says why |
| Core 1 accepts the schedules too, by revision | about 110 B for a second copy, as much again in the view it publishes [est] | No bad pair, but a schedule waits for the control turn and fails when it stalls |
| Core 0 reserves the schedule while a command for mode Scheduled is under way | about 8 B [est] | No bad pair, but the reservation must outlive a client that goes away, until the deadline of its command |

**Urgent changes of mode.** By what they may buy, the modes are Normal, Scheduled, Solar, Off. A change down this list is stored at once, a change up at most once per 10 s, as today for Normal. Scheduled to Solar is therefore urgent, like Normal to Solar: otherwise a power cut brings back a mode that buys at night (A16). After a cut the mode restored is the last one chosen, or one that buys less.
*Alternative:* leave Scheduled to Solar within 10 s and say what comes back. It saves a quarter of the writes in the last row below, a continuous attack.
*Alternative:* both directions at once. Nothing then bounds the writes of an alternation.

| Case | Writes a day | Sector erases a day [est, 0.02 per write of about 140 B; too low, see the measured table] | Lifetime |
|---|---|---|---|
| Normal use: a few mode changes, one session limit, 3 h of charging | 45, of which 37 for the meter | 0.6 | centuries |
| Slot edges, goals, Boosts, time samples | 0 | 0 | |
| Automation that changes a limit every second | 2,880 | 58 | about 23 years |
| Hostile change of mode without a pause (Normal, Scheduled, Solar, Off in every 10 s) | 34,560 | 691 | about 1.9 years of continuous attack (2.6 without the urgent Scheduled to Solar; before this change about 5 with a v1 record, about 4 with a session and a temporary limit in it) |

**Measured** (task 2.4, wear run of `nova-nvs`, 10,000 writes of each record; the range goes from a unit whose other records are small to one where they are at their largest; from an empty partition, so about 1 % better than later on [est]) [L1]. The lengths are those of the longest record of a run:

| User record | Erases per write | Every second (2,880 writes a day) | Hostile change of mode (34,560) |
|---|---|---|---|
| Two slots, "Europe/Paris", 53 B | 0.0165 to 0.0178 | 28.8 to 26.7 years | 2.4 to 2.2 years |
| Largest, 129 B | 0.0357 to 0.0385 | **13.3 to 12.4 years** | 1.1 to 1.0 years |
| Largest with a zone name of 1 byte, 90 B | 0.0256 to 0.0274 | 18.6 to 17.4 years | 1.5 to 1.4 years |

Normal use stays above 1,800 years in every case. The estimate above was too low: 0.036 to 0.039 erases per write for the largest record, not 0.02. That record misses the target of 20 years for a change every second, and the 1.9 years that the owner accepted for the hostile row; the typical record holds both. The remedy planned first, the zone name out of the record, is not enough alone.

| Option | Result |
|---|---|
| **Accept the figures of the largest record (recommended)** | v3 stays as it is. A change every second for 12 years is not a use |
| A longer pause before a limit or a schedule is stored, about 50 s instead of 30 s | 20 years for a change every second; a power cut loses up to 50 s of changes; the hostile row does not move |
| A smaller record: 4 bytes per slot, a zone name of 32 bytes at most, packed clock changes | 22 B less together: 14.7 to 15.8 years [review 2.5] |
| The zone name in a record of its own | About 20 years [review 2.5], for one more record to write, erase and recover |

Nothing cheap reaches 20 years, hence the recommendation.

**Accepted by the owner on 2026-12-25:** the figures of the largest record, the first line of the table. v3 stays as it is. The wear test holds that record to floors just under the measures, 12 years and 1 year.

### D9. API, state

`GET`/`PUT /api/v1/schedule`, two Boost commands, `schedule` and `boost` in the state (spec `local-api`). The document of the slots is not in the state: it is read once and again when `rev` moves, like the installer resources. `duration_s` of a Boost is required, null meaning until unplug; `boost` is null or `{"left_s": ...}`, with null for no time. `next_minute` is worked out by the charger (D2), so that the UI, and later Home Assistant, do not repeat the slot rules. It says when `in_slot` changes, not that a charge will start: with `goal_reached` the screen announces no slot.

The router hands the body of the `PUT` over unparsed, and one synchronous function parses it: measured on `release esp32` by probe 0.2, a parsed schedule in the routed call grew every HTTP task (pools +2,640 B, static +3,408 B) and the firmware no longer linked.

### D10. UI

- **Settings, Schedule**, first in the list because it needs no PIN: switch; slots (days as seven toggles, two native time fields); goal; sun option; time zone and charger time; save. "Clear the schedule" puts everything back to its default in one request; it is there as long as something is stored, with the switch off too.
- **Charge screen:** fourth mode "Scheduled" ("Programmé"); the banner of the spec; Boost as a second button beside the main action, which opens a small choice: a duration, or until unplugged.
- **One control for every duration and energy** (owner, 2026-12-25): the goal and the duration of a Boost use the control of the limit dialog (`m2-session-limits` 4.5: value, − and +, slider), not another list or field.
- French words: "Programmation", "Plage", "Boost", "Charger maintenant, sans attendre le soleil ni l'horaire".
- Help topics: `schedule`, `goal`, `time_zone`, `boost`. Guides: a page `scheduled-charging.md` in both languages with three examples (cheap night hours; sun by day and top-up at night; "I need the car now"), and the vocabulary in one table: current limit (A), session limit (from when it is set), goal (from plug-in), Boost. Three warnings: after a power cut the goal can be passed by up to 5 minutes of charging; if a car was swapped while load shedding, or another cause, held the charge after a power cut, Nova takes it for the first one, and Boost or a higher goal charges it; how to go back to an older version.

### D11. Budgets

| Item | After `m2-session-limits` [measured, its D9, unless est] | This change [est] |
|---|---|---|
| UI gzip, limit 110,592 B | 104,765 B, its task 4.5 not counted | + 5.5 to 6.5 KB: **at or just over the limit**. The outside review adds about 0.4 KB of it: "Clear the schedule", schedule off in mode Scheduled, goal reached with sun, Boost without the session limit |
| Image `release esp32`, gate 1,372,864 B | 1,290,528 B | + 25 to 30 KB, about 50 KB left |
| Image `release esp32s3` | about 56 KB left [est] | about 27 KB left |
| State buffer | 2,944 B | + 176 B at most: 3,120 B, + 176 B per stream and per reply, + 352 B on the upload reserve |
| Heap, classic, 3 streams | about 64,100 B for a need of 62,056 B [derived] | about 63,500 B for 62,400 B |
| The same on the real board | | update of `release esp32` accepted beside 3 open streams, all three kept to the end (2026-12-25, 4 MB board, `5a68e1a`) [measured, L3 by the agent, to be confirmed by the owner] |
| Heap, esp32s3, 2 streams and an upload | 224 B over the need | about 880 B more needed, so about 650 B **short**, so `MAIN_BYTES` of the esp32s3, its heap, is raised (its main stack has room); probe 0.2 |
| Outside review (0.7) | | static RAM, state, commands: 0 B; code below 1 KB; the UI texts above |
| Static RAM, classic | at the floor | + 400 to 700 B (schedule on core 1, in the level cell, and in the writer: the probe had four copies there, the code of group 2 has three), from `MAIN_BYTES`; probe 0.2 |

**Measured by probe 0.2** (2026-12-25; throwaway code on `b32b1859`: the real types, 6 slots and a 40-byte zone name, the whole `Schedule` on core 1, the `PUT` body unparsed in the call, `STATE_BUF` 3,120 B; the slot and local time logic of D2 and D3 is not in the images).

| Item | Before (`m2-session-limits` D9) | Probe |
|---|---|---|
| Static RAM, `release esp32`: main stack over its 32,768 B floor | 1,040 B (built again: 1,040) | + 768 B of statics: 272 B with `MAIN_BYTES` unchanged, 1,040 B with 768 B taken from it [measured, L1 size] |
| Static RAM, `test esp32` | 1,024 B | + 736 B: 288 B unchanged, 1,024 B with 736 B taken [measured, L1 size] |
| Static RAM, `test esp32s3` | 59,160 B | + 736 B of statics and 4,096 B of heap: 54,328 B [measured, L1 size] |
| Where the statics go, `release esp32` | | `config` manager + 432 B (four copies of 108 B), charger + 144 B, level cell 108 B, published view 20 B, revision 4 B [measured, L1 size] |
| The parsed schedule in the routed call instead (D9) | | HTTP task pools + 2,640 B, static + 3,408 B: `release esp32` did not link [measured, L1 size] |
| Frame of `control::build` | 2,288 B | 2,304 B, all three images [measured, L1 size] |
| Image `release esp32` / `test esp32` / `test esp32s3` | 1,290,528 / 1,324,240 / 1,349,088 B | 1,316,512 B (56,352 under its gate) / 1,350,384 / 1,375,568 B: about + 26 KB [measured, L1 size] |
| Heap, esp32s3, 2 streams and an upload | 62,280 B free for 62,056 B: 224 B | 65,848 B for 62,408 B: **3,440 B**, upload accepted, 3 streams refused [measured, L2] |
| Heap, esp32s3, held upload beside 3 streams | 55,848 B for 49,768 B | 59,240 B for 50,120 B: 9,120 B [measured, L2] |
| Heap, classic, 3 streams | about 64,100 B for 62,056 B | 62,600 to 62,800 B for 62,408 B: 200 to 400 B; beside 2 streams, the requirement, about 6.8 KB [derived, L3 to confirm] |
| Stack high-water, esp32s3 | main 17,596 B, 22,052 B with MQTT | main 17,596 B, 22,100 B with MQTT, of 87,032 B; core 1 2,808 of 7,936 B; no `PUT` of a schedule was sent [measured, L2] |

**`MAIN_BYTES` of this change** (`heap.rs`): esp32 `release` - 768, esp32 test images - 736, esp32s3 + 4,096. These are the figures of the probe, whose writer held four schedules; the real one holds three (in force, stored, in flight: + 324 B instead of + 432 B). The final values come from the real build (task 4.3): take what gives the classic margins of 1,040 and 1,024 B again.

**Measured on the real build** (task 4.3, 2026-12-25; core, config, API, glue and the UI of group 5).

| Item | Figure |
|---|---|
| Image `release esp32` | 1,334,496 B, 38,368 under its gate (`main`: 1,290,528, so + 43,968 B with the UI) [L1 size] |
| Image `release esp32s3` | 1,360,688 B, **12,176 under its gate** [L1 size] |
| Image `test esp32` / `test esp32s3` | 1,368,208 / 1,393,344 B [L1 size] |
| Static RAM, `release esp32` | 1,040 B over the floor (main stack 33,808 B) with `MAIN_BYTES` - 944; - 768 left 864 B, so the statics grew 944 B, not the probe's 768 [L1 size] |
| Static RAM, `test esp32` | 1,024 B (33,792 B) with `MAIN_BYTES` - 944 [L1 size] |
| Main stack, `release` / `test` `esp32s3` | 88,024 / 86,904 B [L1 size] |
| Frames | `control::build` 2,416 B; `api::schedule::put` 5,184 B (main stack) [L1 size] |
| Heap, esp32s3 | 2 streams: 65,816 B free for the 62,408 B of an upload (3,408), accepted; 3 streams: 59,208 B, refused; held upload beside 3 streams: 59,208 for 50,120 (9,088) [L2, `test_stream_heap.py`] |
| Heap, classic, 3 streams | 62,424 to 62,624 B for 62,408 B: **16 to 216 B**; beside 2 streams, the requirement, about 6.6 KB [derived from the probe's row and the 176 B more of statics, L3 to confirm] |
| Stack high-water, esp32s3 | main 22,532 B with MQTT, 18,624 B after `PUT`s of the largest schedule, of 86,840 B; core 1 2,792 of 7,936 B [L2] |
| Worst command on core 1 | 35 us with 6 daily slots in a zone with summer time (`slots_run_worst_us`, bound 1,000) [L2] |

**Room left** [derived from the rows above]:
- Core 1 keeps the whole `Schedule`. Without the zone name it would save about 88 B of classic static RAM; not needed.
- Schedule: one byte of `Schedule` costs 5 B of classic static RAM (three copies, charger, level cell). 12 slots instead of 6 (+ 180 B) would about use up the 3-stream figure of the classic.
- State buffer: one byte costs 5 to 6 B of an upload's margin (twice in the reserve, once per stream and per reply). esp32s3, 2 streams: about 680 B over 3,120 B still fit. Classic, 3 streams: 35 to 80 B; beside 2 streams: about 1 KB.

**The UI limit.** Measured before any code by a prototype (task 0.3), with the shared pieces of `m2-ui-size`. If it does not fit, the limit becomes 118,784 B (+ 8 KiB), accepted by the owner on 2026-12-24 for that case only: the image has the room. More than that is asked again. **Measured (0.3, real code of group 5 after its review, 2026-12-25): 111,509 B**, + 6,744 B against `main`, so the limit is now 118,784 B, with 7,275 B left.

## Invariants (each has a test task)

- INV1. With the schedule off and no Boost, every decision is the one of today, in the three modes. Checked once against the code before this change: 30,000 random sequences on both, commands, faults, lost answers, reboots and power cuts included, gave the same 55 million frames, gates and currents [L1].
- INV2. In every turn the permitted current is at most the lowest cap other than the solar one, Boost or not.
- INV3. The schedule, the goal, the clock and the end of a Boost never end a user pause or an external stop. An external stop is in force again when the decision leaves Full before the start command that was to end it has a final answer.
- INV4. A slot start gives at most one `$FE` with a final answer (a lost one may be repeated), and none within 30 s of the last pause.
- INV5. In mode Scheduled with an unknown time and no Boost, nothing charges but by the solar rules.
- INV6. In a slot or not depends only on the present local time and the slots: same time, same answer, whatever happened before.
- INV7. No Boost survives a restart, an unplug, a pause or a change of mode.
- INV8. No flash write is caused by time, a goal, a slot or a Boost: the user record is written as often as without them, the end of a reached session limit apart, and the meter as often as for the same charge in mode Normal.
- INV9. No stored record holds mode Scheduled with a schedule that is off or has no slot or zone, for any order of commands and schedule changes and a power cut at any step.
- INV10. A change to Off is stored as fast as today, and so is every change to a mode that buys less (D8).
- INV12. While a start of Nova's is in progress, 15 s at most, a decision that was Full stays Full, unless the user chooses a mode in which the sun decides, and Sun stays Sun when nothing would decide after it and solar charging is enabled. No decision becomes Full because of it. A resume accepted while only the start keeps the decision is never cancelled by its end.
- INV11. Local time in Rust equals the browser's for every zone with a yearly rule, for three years.

## Failure modes, by step

Steps: S1 schedule saved; S2 slot starts, `$FE`; S3 slot ends, `$FS`; S4 waiting; S5 Boost; S6 the clock.

| Step | Error | Power cut | Restart of Nova | Concurrent request | Client gone | Stale or lost input |
|---|---|---|---|---|---|---|
| S1 | Invalid: 422, nothing changed. Write fails: it applies, unsaved, warning as today | Within 30 s: the previous schedule is back, unless a change of mode was stored since. A mode that buys more, chosen within 10 s of another change of mode: the previous one is back | Planned: a change of mode that is due is stored first; a schedule alone is not waited for (A15), as at a power cut | Two clients: last one wins, `rev` shows it to the other. Turned off while mode Scheduled is chosen, in the same turn: both accepted, no charge, sun included, stored as Off (D8) | Accepted: it applies | n/a |
| S2 | `$FE` refused: "paused externally", as today: the car is not charged in the morning, the screen says it | Clock unset: S6 | Before `$FE`: pause handed over, clock unset, then the slot. No confirmed pause to hand over (Nova alone lost power): "paused externally", a resume is needed, as today | Pause, Off before `$FE`: they win | n/a | Heartbeat or state stale at 22:00: the gate holds, the charge starts 30 s after it reopens |
| S3 | `$FS` lost: sent again | The controller starts locked, Nova pauses at boot | `$FS` at boot: outside the slots, or time unknown | Boost at 06:00:00: judged in order, either way at most one cycle | n/a | Link down at 06:00: the car goes on at the fallback current until the link is back. Nova cannot do better |
| S4 | n/a | Car still connected: waits again, by the present time. The controller is put to sleep and unlocked (`m2-session-limits` D4b), so a car that leaves or comes is seen; not with the delay timer of the controller enabled, whose lock stays while it waits, nor while another gate is closed, load shedding at 0 A included. A car swapped under the lock is taken for the first one: its kWh count on toward the same goal, and a reached goal or limit holds it. Boost, a higher goal, or a departure that Nova sees (two readings) end that | Handed over | Resume: accepted, waits. Boost: starts | n/a | Unplug and plug-in while waiting: a new session, the goal counts from 0 |
| S5 | Refused: nothing changed, the reason is named; a Boost that runs goes on. Stopped just after `$FE`: D6b; without an answer, an external stop is back | Lost | Lost | Two Boosts: the last time wins. Boost and Off: the last command wins | It runs to its time | Unplug not seen (cars swapped during a link cut): it runs to its time, or, without a time, until the next unplug that is seen. The screen shows it all along |
| S6 | Wrong but plausible time from the server: wrong hours, until a right sample, asked 1 h later at the soonest. Not a protection | Unset until a sample: outside the slots | Same | Zone changed: applies at once | n/a | No answer from the time server after a start, or no server set: no slot at all; the screen says it, Boost and the sun work |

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

Additive; `api_version` unchanged; no record rewritten by the update. Before going back to an older image, in this order, the car connected or not:
1. Choose Off. In any other mode a pause of Nova's ends by itself, and turning the schedule off would start the charge.
2. For an image older than `m2-session-limits`, remove the session limit too.
3. Press "Clear the schedule" (goal, sun option and zone alone also keep the new format).
4. Wait one minute and check that no "Settings not saved" warning shows. The write is due 30 s after the change and a failure raises that warning, so its absence is the proof; a "saved" field would serve only here.

Otherwise that image starts in mode Off at 6 A with "user settings lost". After the install, choose the mode again.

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
| "Clear the schedule" | Asks for a confirmation: nothing brings the slots back |
| Boost stopped before the controller answered its start | An external stop stays in force: a resume is needed (D6b) |
| Wear under a continuous hostile change of mode | About 1.9 years accepted, for a change to a mode that buys less stored at once; then 1.0 to 1.1 years with the largest record, accepted on 2026-12-25 (D8) |
| UI size limit | 118,784 B (+ 8 KiB) accepted if the prototype of 0.3 shows that 110,592 B is not enough |

Defaults announced, no objection so far: 6 slots, to the minute; a slot belongs to the day it starts; Boost refused in Off, not offered in Normal; a pause ends a Boost. **Changed, then confirmed by the owner on 2026-12-24:** the end of a slot or of a Boost without sun stops at once, instead of holding 6 A for 5 min (D6).
