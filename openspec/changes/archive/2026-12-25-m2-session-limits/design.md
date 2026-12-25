# Design: m2-session-limits

## Context

Nova counts energy and charging time on core 1 (`charger/energy.rs`, RAM, from boot) and keeps the session on core 0 (`energy.rs` `Meter`, saved every 5 min while it changes). Charging is decided on core 1, by one resolver: caps min-combined, gates AND-ed. The limit dialog of the web UI already shows a disabled third choice, "Session limit · Planned".

Crates touched: `evse-core` (limit, gate, commands), `rapi` (boot lock), `config` (user record), `api` (routes, state). `firmware/esp32` only wires them. No domain logic there.

Evidence levels: [code] read in this repository at `d9a86584`; [L1], [L2], [L3] as usual; [est] estimated, to be measured.

| # | Fact or assumption | Evidence |
|---|---|---|
| A1 | `EnergyCounters` gives core 1 the energy, the charging time, the debounced presence and the values at the last plug-in, but starts at 0 at every boot | `charger/energy.rs` [code] |
| A2 | The saved meter (`session_mwh`, `session_time_s`, `session_open`) is read from flash before core 1 starts | `ConfigManager::boot_energy` [code] |
| A3 | An unplug is seen while the controller sleeps: the EV-connected flag is valid in state A and sleeping | `vehicle_presence` [code], controller header comment. To be confirmed on hardware (6.2) |
| A4 | `Gates` is a `u8` with 7 of 8 bits used: one more gate fits | `constraints.rs` [code] |
| A5 | The user record is v1, about 25 B. Its writes are compared by value: Off at once, a limit-only change within 30 s | `manager.rs` `UserWriter` [code] |
| A6 | A compile-time assert wants the version that this image writes for the user record to be in `ROLLBACK_SAFE` | `formats.rs` [code] |
| A7 | An 8th record kind does not fit the proofs of the record map (7 kinds fill one page) | `nvs-map/src/map.rs` [code] |
| A8 | One user write costs at most 0.0099 sector erases | `m1-config` D6 [L1] |
| A9 | Widest state document 2,838 B in a buffer of 2,880 B. A hub slot is 1,016 B, bound 1,024 B, and holds a whole `ChargerState` with the user settings | `render.rs`, `ws.rs` [code, L1] |
| A10 | UI 103,112 B of 110,592 B; `release esp32` 92,864 B under its gate; classic main-stack margin 1,040 B, floor 1,000 B | `m2-solar-divert` D11 [L1] |
| A12 | A boot-locked controller only answers RAPI: it never reads its pilot, so it says nothing of the car. Nova sends `$SB` for a run target only, so the lock lasts as long as a closed gate | `open_evse/main.cpp:2507`, `rapi/src/link/mod.rs` `boot_lock_release_due` [code] |
| A13 | `$SB` only clears the lock. A controller asleep with its relay open then reads its pilot, updates the EV-connected flag and stays asleep. While locked it never read the pilot: the flag is clear, car or not. If its delay timer is enabled, the timer then wakes it about once per second for its whole time window: the controller boots before the timer is read, so it starts in 0x00 and does not sleep by itself | Tags 8.2.3 (the version of the test charger) and v9 [code]; probe 0.3, relay lock and rewritten flag [L2]; hardware: 6.3 |
| A14 | `UserSettings` is inside every `Settings` event: queues of 32, 16, and 8 per hub slot | `types.rs`, `shared.rs`, `ws.rs` [code], design review |
| A11 | Only a pause by Nova for a gate, confirmed by a reading, is handed over to the next run | `own_pause_to_hand_over` [code] |

## Goals / Non-Goals

**Goals:** stop after a time or an energy, exactly enough for a user (seconds, a few Wh); one obvious way to go on; a limit that a power cut does not lose; nothing written while it counts.

**Non-Goals:** a protection (the installer maximum and the controller are); a limit repeated for every session; counting what Nova cannot read; schedule and Boost.

## Decisions

### D1. A gate, not a cap

The limit is a permission: `Gate::SessionLimit`, last in the list, the 8th and last bit of `Gates`. It inherits everything that gates already do: `$FS`, the 30 s minimum off time, the resume dwell, the hand-over across a Nova restart (A11), the status "paused by Nova (gate)".
*Alternative:* a cap of 0 mA. It would read as "below minimum current", and would mix with solar's "waits for the sun".

### D2. Core 1 counts, from the session's own value

Core 1 decides, so it must not depend on core 0 being alive. `EnergyTracker` gains the restored session (A2) as its base, given once at creation, and answers "session so far" as (Wh, s):
- since the last plug-in seen in this run: counters minus their value at that plug-in;
- before any plug-in in this run: restored value plus counters, if the restored session was open; otherwise the counters since the first presence.

These are the rules of `Meter`; a property test feeds both with the same readings and compares them.

The limit is `{kind, target, from, reached}` with `from` = session so far when it was set, 0 with no vehicle. `used = session so far - from`, and 0 while the debounced presence is "no vehicle": the counters still hold the last session then. Presence still unknown (just after boot): the restored session is taken as going on.
*Alternative:* count on core 0 and send "reached". One more message on the control path, late or lost when core 0 stalls.

`m2-schedule-boost` uses the same "session so far" for its goal.

### D3. Reached, and what ends it

At `used >= target`, `reached` becomes true and stays so: it is a fact of the past, not recomputed. The turn that sees it closes the gate. Overshoot: one `$GG` period and one `$FS`, about 3 s, under 10 Wh at 11 kW.

| Event | Limit not reached | Limit reached |
|---|---|---|
| Unplug (session closed) | ends | ends; the gate opens; the sleeping controller is woken after the dwell, ready for the next car |
| Remove, replace | ends, replaced | same; the charge resumes after the dwell |
| Resume, short press | unchanged | ends, then the normal rules (minimum off time, solar wait) |
| Off, then another mode | unchanged | ends when Off is left |
| Pause, mode change, fault, link cut, controller reboot | unchanged | unchanged |

**Resume.** `resume_check` ignores `SessionLimit` in the closed gates, so the answer is the one that would be given without the limit; the limit is dropped only when the resume is accepted, in the same call. The generalisation of D6b of `m2-solar-divert` is direct: the remaining test is still "solar alone closes the gate".

A refusal for another closed gate does not name `session_limit`: the resume would have ended it.

**Button.** The same check. The undo of a button resume (factory reset hold) gives back the pause of the user or the external stop, not the limit: the reset ends with everything erased anyway.

**Several reasons at once.** A reached limit comes first on the screen: "Resume without limit" ends it, then the charge waits for the sun if it must (the resume is judged without the limit).

### D4. Who saw the car leave

The rule "a plug-in never finds a reached limit" must hold after any mix of power cut and unplug. "Presence" is always the debounced one of the energy tracker, which skips the readings of a locked controller. `vehicle_connected` of the state must not be used: with the lock on it says "no" with a car there (probe 0.3), and a reached limit would end before `$SB`. At the first presence known after a boot:

| First presence | Limit reached, or `from > 0`, or saved session open | Otherwise (set before a plug-in) |
|---|---|---|
| Vehicle | in force | in force, counts from the session's start |
| None (two readings) | ends | waits for the plug-in |

A session saved closed (car plugged in less than 5 min before the cut) with a car there at the boot: the limit counts in full for that car, and a reached one holds it back until a resume. Both are the safe side.

Left over, accepted: the car plugged in less than 5 min before a power cut and gone during it. The limit then waits for the next car; the screen shows it. Another car plugged in during the power cut looks like the first one, as for the meter. When Nova alone loses power, the hand-over note is lost and the sleeping controller is "paused externally", as today: the unplug ends the limit, not that stop, so the next car needs a resume. The guide says it.

### D4b. A locked controller cannot say that the car left

Found by the design review. After a power cut the controller starts with its boot lock and reads nothing (A12). With a gate closed Nova keeps the lock, for hours. The car leaves unseen, the limit stays reached, and the next car does not charge. Solar has the same blindness at night, without a lasting effect; the energy meter already merges two sessions there.

So Nova releases the lock of a controller that **it has itself put to sleep and that only waits**: every closed gate is "session limit reached", or the lack of sun alone. After the minimum off time: `$FS` accepted, 0xFE read after it, then `$SB`. The controller sleeps on and watches its pilot (A13).

Any other closed gate keeps the lock: none of them needs to know if the car left, and `config` forbids a release with an unreadable installer record (safety review). `m2-schedule-boost` adds the schedule gate to the list.

- *What the lock protects:* a controller that starts charging before Nova is ready. Here Nova is ready, its heartbeat is set, and the controller sleeps. From then on it is in the state of any ordinary pause: a wake of its own is paused again within 1000 ms, and without Nova the heartbeat applies.
- `TargetKind::Pause` carries the request. The charger gives it only in that case, with the button owned by Nova: the conditions of the hand-over (A11). An external stop, a user pause and mode Off keep the lock, as every present scenario asks.
- In the link the release keeps **every** condition of `boot_lock_release_due`, plus: no pending clear of a missed heartbeat, and a capacity read back not above the cap of the pause. A rebooted controller starts at its stored maximum; a wake must not find it there. A `$GS` that shows 0x00 with the lock after a `$FS`, answered or not, tells of a reboot that Nova did not see, or of a lost `$FS`: the current is set again before `$SB` anyway (D4c).
- **The 0xFE reading is at most 1000 ms old when `$SB` leaves** (safety review of 1.9). A `$SB` that crosses an unseen reset is run in 0x00 and starts the charge. For a run target somebody asked for a charge; here nobody did. With readings every 5 s the release thus follows a `$GS` at once. A frame of the debug console makes the reading worthless.
- **A controller with its delay timer enabled (flag 0x1000 in the same `$GS`) keeps its lock** (safety review of 1.9). Unlocked, the timer would wake it each second of its window: hours of wakes and `$FS`, a relay that may close on one lost `$AT`, a minimum off time that never ends, and a charge at the heartbeat fallback if Nova dies. Price: on such a unit a car that leaves under the lock is not seen, and the next one needs a resume, as with any other closed gate.
- **This `$SB` is not a start.** Today any `$SB` clears the undo of the button and sets the "start in progress" of the sun (`poll_transmit`). For a pause target it only keeps `wake_sent`, the safe side for the off time. Otherwise a second press, meant as "stay paused", would let the next slot start the car.
- *Gained too:* the screen knows if a car is there, and such a pause can be handed over to the next Nova run.
- *Alternative:* open the gate until the car is seen. Each power cut would then close the relay for a moment, and a car swapped during the lock would still be taken for the first one.
- **Probe 0.3, 2026-12-24: go.** On the chain [L2]: `$FS`, 0xFE locked without the car, `$SB` 30 s later, 0xFE unlocked with the car; twice, once with the car gone; no `$FE`, nothing but 0xFE. Not proven there: a relay that stays open, a real boot in 0x00, the flag of a real sleeping controller (the simulator freezes it, the relay copied the source), the delay timer. All in 6.3.
- *What changes for solar:* after a power cut at night the start is `$FE` alone, no longer `$SB` then `$FE`. Two solar tests and the test oracle that forbids `$SB` during a solar pause change with it, on purpose (1.7).
- *Left over, accepted:* a reset in the last second before `$SB`, itself unseen. `$FS` answers the boot notice at once, before the relay closes; only a line dead in Nova's receive direction from that very moment lets the charge go on, at the heartbeat fallback after 30 s. And a reboot between the resync's `$GC` and the first `$FS`, all its notices lost: the capacity rule does not see it, the next `$GG` or `$GC` corrects it within 30 s, and `$SB` alone wakes nothing.

### D4c. The current is set again before every start

Found by a random case of 1.11 and its review; older than this change, on `main` too. Nova trusted a current applied before; a controller that has reset unseen since is back at its stored maximum, 32 A for a target of 6 A:

- `$SB` starts a charge in 0x00: about 1 s above the target with the voltage check, up to 10 s without it and with `$AT` lost.
- `$FE` after a pause, on a unit without boot lock nor voltage check, with `$AT` lost: the controller has restarted by itself and Nova's `$FS` paused it, nothing said "reboot". Until the next `$GC`: at most 5 s after Nova reads the 0x03, longer when that `$GC` fails.
- `$FE` after a change of service level (automatic L1/L2 detection, or its LCD menu) during a pause: the controller takes the stored maximum of the new level, without any reset. Found by the wider test oracle of 1.12.

Load shedding, the user's limit and the installer maximum are exposed alike: the link knows only the target.

So `$SC` with the target goes right before each `$SB` and `$FE`, applied or not. Under a pause: the lower of its cap and the current last read, 6 A at least, since a pause never raises a known current. Cost: one frame per start, about 50 ms. When something came between the two, the same `$SC` waits its 1000 ms: a line or a turn that is always slow must not fill the link with `$SC`.

- *Alternative, a fresh `$GG` or `$GC`:* the first says nothing on a unit without the voltage check, the second needs a `$SC` after it.
- *Not covered:* a controller without boot lock that resets during a charge restarts by itself at its stored maximum, whatever Nova sends. The voltage check or `$AT` tells within about 1 s; without both, the next `$GC` corrects it within 30 s.
- *Not covered:* a reset between the answer to `$SC` and the next frame: some milliseconds, or the length of a stall of core 1, since Nova counts from the moment it reads the answer. And a controller built with `PP_AUTO_AMPACITY`, which sets the cable's own current when a car connects.

### D5. After a restart

`used` is worked out again from the saved session, so it is at most one save period (300 s of charging) behind: no write while counting. If the restored session is lower than `from` (cut before the save, meter reset by the installer, damaged meter record), `from` becomes the restored value and the limit counts again in full. That is stored once, so a series of restarts cannot repeat it for ever: the next boot finds `from` equal to or lower than the session.
*Alternative:* treat a lost meter as "reached". It would leave a car empty in the morning for a damaged record.

A limit reached is stored at once. A power cut before that write ends: up to 300 s more charging, then it is reached again.

### D6. User record v2, written only when needed

v2 = v1 plus an optional limit (kind, target `u32`, from `u32`, reached), at most 12 B more. **The limit is not a field of `UserSettings`** (A14: 16 B more in each of 56 queued events): the charger publishes it in a view of its own, like `SolarView`, under the same settings revision. A write takes the latest of each, and a difference of revision never delays an Off. `config` joins both into the value that `UserWriter` compares and writes; `m2-schedule-boost` adds the schedule there. The pattern of the installer record applies: the record is written in the oldest version that holds its value, so v1 without a limit.

- Before the image mark: the version read is kept (`FormatGate`). If it is v1 and a limit is in force, the limit is left out of the candidate itself (`UserWriter::candidate`), so that `user_done` records what is really stored, and the mark makes the limit unsaved again. `user_write` picks the version from the value, for an absent record too, never "the current one". **Off never waits.**
- With the installer maximum at 0 mA, `hold_limits` keeps the stored currents, as today; the limit is stored as set.
- The assert of A6 becomes: v1 is in `ROLLBACK_SAFE`, and a value without a limit is written in v1.
- A record of an unknown kind (A7) is not an option, and the meter record is the wrong place: core 0 writes it every 5 min, and the limit is a user setting.

| Moment | Writes |
|---|---|
| Set, reached, ended | 1 each: reached at once, the others at most 30 s late; nothing while counting |
| Two uses a day | 6 writes, about 0.06 sector erases of about 2.5 in total for a day with 18 h of charging |
| An automation setting a new limit every second | 1 write per 30 s, the bound of today: 2,880 a day, about 51 years; about 35 with a temporary limit in the record too |

Wear of one user write in v2, measured (`tools/nova-nvs/tests/wear.rs`, 10,000 writes, L2 fixture's unit and unit with every record at its largest) [L1]: 0.0086 to 0.0092 sector erases with the largest session limit (21 B record), 0.0124 to 0.0134 with a temporary limit too (34 B, the largest user record). In v1 it stays 0.0062 to 0.0099 (`m1-config` D6), so A8 does not hold for v2. Mode toggled without pause (2 writes per 10 s, limit and temporary limit in the record): about 6 years of continuous attack, against 8 today.

### D7. API

`POST commands/session-limit` with `duration_s` or `energy_wh`; `POST commands/clear-session-limit`; `session_limit` in the state (spec `local-api`). Access: user, like pause. `Command::SetSessionLimit(LimitValue)` and `ClearSessionLimit` in the queue; `LimitValue` is 8 B, no larger than the temporary limit's command.
The queue, the outcome and the settings revision are those of every other command.

### D8. UI and texts

- The third choice of `ChargeLimit.svelte`: "This charge", then Time or Energy, "Apply limit" and "Remove the limit". No clock needed. The temporary limit keeps its place; the two are not merged, one is a current and the other an end.
- (owner, 2026-12-25, after a trial on the bench) One control for the current, the time and the energy, in the three choices: − value + and a slider. Until then a time had 30 min steps in one place and a list in the other, and 50 kWh took 40 presses. The time slider goes by 5 min at the start and by 4 h at the end; − and + refine by 5 min or 1 kWh.
- Charge screen: one line under the session figures, "4.2 of 10 kWh", in the place of the session energy when the limit is an energy, so that no height is added.
- Reached: the banner says it, the main action is "Resume without limit".
- One help topic, `session_limit`. A section in `docs/{en,fr}/user-guide.md`: set it, what counts, what ends it, what a power cut does.
- "Keeping the UI small" of `web-ui/README.md` applies: shared stepper and dialog. Estimate 1.5 to 2 KB of the 7,480 B free [est]. Above 2.5 KB: stop and look again, because `m2-schedule-boost` needs the rest.

### D9. Budgets

Measured in 3.3 (2026-12-24): before = `b5197d88`. With 5.1 and 5.2, on `02ef38fe` (the whole change, the UI of group 4 included), the sizes were measured again, and the static margins, the frame of `control::build` and the esp32s3 heap and stack high-water marks were found unchanged.

| Item | Before | This change |
|---|---|---|
| UI gzip | 103,323 B of 110,592 B | 104,765 B: + 1,442 B, 5,827 B left [measured, L1 size] |
| Image `release esp32` | 1,280,624 B, 92,240 B under its gate | 1,290,528 B, 82,336 B under: + 9,904 B, the UI's + 1,442 B included. `test esp32s3` 1,338,512 to 1,349,088 B, `test esp32` 1,313,568 to 1,324,240 B [measured, L1 size] |
| State document | 2,838 of 2,880 B | 2,932 of 2,944 B [measured, L1]; `FRAME_BUF` 3,024: + 64 B per stream and per reply, + 128 B on the upload reserve, `ota.rs` assert 44,224 [derived, checked at compile time] |
| Hub slot | 1,016 of 1,024 B | unchanged: the view enters the digest `shown_views` [measured in 0.2, L1] |
| Static RAM, classic | main stack over the 32,768 B floor: 1,040 B `release`, 1,024 B `test`; margin floor 1,000 B | + 288 B `release`, + 272 B `test` (HTTP connection task pools + 160, `config` manager + 64, charger + 40, published limit + 20, alignment), taken from both classic `MAIN_BYTES`: 1,040 and 1,024 B again; esp32s3 59,160 B over, heap unchanged [measured, L1 size] |
| Boot stack: frame of `control::build` | 2,336 B | 2,288 B, with `Charger::restore_session` in place and `first_resolution` always inline. Two by-value builders gave 11,952 B; in place without the inlining, 4,416 B [measured, L1 size] |
| Boot stack: main stack high-water | emulated classic boot 13,128 B; esp32s3 17,596 B, 21,956 B with MQTT (bound 24,576) | classic 13,176 B, the same with a stored reached limit (no fixture holds an open session); esp32s3 17,596 B, 22,052 B with MQTT [measured, L2] |
| Heap, esp32s3, 2 streams and an upload | 62,472 B free for a need of 61,928 B: margin 544 B | 62,280 B for 62,056 B: margin **224 B**, upload accepted, 3 streams refused. Held upload beside 3 streams: 55,848 B for 49,768 B, margin 6,080 B (6,464 before) [measured, L2] |
| Heap, classic, 3 streams | 64,584 B for a need of 61,928 B [L3, `m2-solar-divert`] | about 64,100 B for 62,056 B (- 288 B of `MAIN_BYTES`, - 3 x 64 B of streams) [derived] |

## Invariants (each has a test task)

- INV1. The limit never raises the permitted current, and with no limit in force every decision is the one of today.
- INV2. While `reached`, no `$FE` and no `$SB` that ends a held pause is sent.
- INV3. A plug-in that Nova sees never finds a reached limit, for any order of power cuts, restarts, controller reboots and unplugs.
- INV4. An accepted resume with a reached limit leaves no limit; a refused one leaves it reached.
- INV5. A limit alone never ends a user pause or an external stop.
- INV6. Without a reset by the installer, the session on core 1 and in core 0's meter differ by at most 1 Wh and 1 s, plus one publish period when Nova starts during a charge.
- INV7. A change to Off is stored as fast as today, whatever the limit, the record version and the image mark.
- INV8. No write is caused by counting.
- INV9. `$SB` leaves for a pause target only when 0xFE was read at most 1000 ms before, since the last accepted `$FS` of this controller boot, with the delay timer off, no user pause, no external stop, and no closed gate but the waits of D4b. It is never a start: no `$FE` follows it but by the resume rules, and the undo of the button stays.

## Failure modes, by step

Steps: S1 the limit is set; S2 it counts; S3 it is reached, `$FS`; S4 it ends; S4b the lock is released during the pause; S5 its record.

| Step | Error | Power cut | Restart of Nova | Concurrent request | Client gone | Stale or lost input |
|---|---|---|---|---|---|---|
| S1 | Out of range: refused, nothing changed | Within 30 s: the new limit is lost, the previous stored one may be back | Same, a planned one too: only a change of mode is waited for, as for the current limits. The page shows it after the restart | Two clients: the last one wins, both see it | Accepted: it applies | Presence unknown: counts from the session so far |
| S2 | Impossible current: time counts, energy does not (`energy-meter`) | At most 300 s of charging not counted | Same | Meter reset by the installer: the running count goes on; after a restart it begins again in full (D5) | n/a | Link down: nothing counted, and Nova cannot stop the car anyway. `$GG` silent: neither counts, the limit is late by the silence |
| S3 | `$FS` lost: sent again, as for any gate | Not stored yet (one write, about a second): up to 300 s more. Stored: `$FS` at boot, before any charge if the boot lock holds | Handed over (A11) once a reading has shown the sleep, at most one status poll (5 s) after the `$FS`; before it, "paused externally": the unplug still ends the limit, the next car needs a resume. The gate stays closed: a planned restart waits for the write, since an update waits for the end of the charge, which this limit may be (safety review of group 2) | A resume in the same instant: before `$FS` is taken it is accepted and the charge does not stop; after it, "too soon" for 30 s | n/a | Link down when it is reached: cannot be, nothing counts |
| S4 | `$FE` refused: "paused externally", as today | Limit ended, not stored: it may be back at boot, reached; the unplug ends it (D4), or a resume | Same | Remove and resume together: the second finds no limit | n/a | Unplug not seen (flag missing on some controller): the limit stays reached and the next car waits. The screen says why; Resume and the button end it |
| S4b | `$SB` refused or unanswered: the rules of today; meanwhile the limit stays reached and only a resume, the button or a new limit ends it. A controller that reboots asleep without its boot notice reads as an external stop, as today: the lock stays until a resume. Delay timer enabled: the lock stays | Locked again at the next boot, released again. Reset unseen: "Left over" in D4b | Nova alone, before the release: the sleeping controller reads as an external stop, the lock stays until a resume | User pause or Off before the release: the lock stays | n/a | Reading older than 1000 ms: no `$SB` before the next one. Lock released but the flag of the car wrong: as "unplug not seen" |
| S5 | Write fails: the limit runs unsaved, warning as today, retried each second | Old or new record, never a mix | Same | Off at the same time: Off is due at once and takes the limit with it | n/a | Damaged record: mode Off, no limit |

## Risks / Trade-offs

- **R1. A car that left empty because a limit was forgotten.** One limit, one session: unplugging always ends it, and the screen shows it all along.
- **R2. The energy is Nova's estimate**, current x voltage x phases. The guide says that the car's own figure is lower (losses).
- **R3. RAM of the classic chip**: 40 B above the floor. Probe 0.2 before any code.
- **R4. The unplug during a pause was never tested on a real controller with a car** (A3). Bench with the simulator now, real cars with the owner's chargers later.
- **R6. The boot lock** (D4b) changes a rule of the safety path for every wait, solar included. Probe, invariant, safety review, and a real controller before archiving.
- **R5. A shared charger**: anyone on the network can remove a limit. Owner's choice, the same as for pause.

## Migration Plan

Additive; `api_version` unchanged. Records are not rewritten by the update. Before going back to an older image: choose Off first (removing a reached limit starts the charge again), remove the limit, then wait 30 s with no "not saved" warning on the page. Otherwise that image starts in mode Off at 6 A with "user settings lost", and one tap on Normal restores the charge.

## Owner decisions (2026-12-24)

| Question | Answer |
|---|---|
| One change or several | Two: this one first, then `m2-schedule-boost` |
| Time only, or energy too | Both, one at a time |
| Counted from when | From the moment it is set; charging time only; from plug-in when set before |
| What ends it | Unplug always; once reached: resume, button, Boost, or a new limit |
| Restart | The limit survives; a reached one stays reached |
| Who may set it | Everyone on the network |
| The proposal, the boot lock rule (D4b) included | Agreed on 2026-12-24, after both reviews |
