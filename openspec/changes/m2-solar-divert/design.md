# Design: m2-solar-divert

Safety-relevant (current, persistence of the mode, pause and resume): `safety-reviewer` gates this design (task 0.6) and the diff.

## Context

Load shedding already turns a signed grid power into a current cap, with pairing of each reading and the vehicle's current, freshness per input, and pauses that survive a restart. Solar charging needs the same chain with another aim: bring the grid power to a chosen value instead of keeping it under a limit. Upstream has had solar divert for years and its users report failures; "Upstream failures" lists each one and what prevents it here.

**Built before this change:** `m2-measurements-page` (archived 2026-12-23) owns the page and the resource `installer/measurements`; the topics stay in the `mqtt` record. This change adds two measurements to it (D8). `m2-online-help` (on `main`, archived before this change is): this page follows its rule of one short line per field and uses its "?" button (D10).

Crates: `evse-core` (the law, the cap, the mode), `config` (records), `api` (contract), `firmware/esp32` (glue), `web-ui`, `tools/nova-nvs`.

## Assumptions

Evidence is source (file:line, read 2026-12-23), documentation, or a measurement with its level. SIM is a throwaway model of this design (see "Simulation"), not a test of code. "Unverified" rows that a decision rests on have a task.

| # | Fact | Evidence |
|---|---|---|
| A1 | Each grid reading keeps the range of the vehicle's current around it, extended every turn until the next reading | `crates/evse-core/src/shedding/inputs.rs:194`, `ev_current.rs` (10 s low, 7 s high window) |
| A2 | The shedder records the current and evaluates the inputs even while shedding is disabled | `shedding/shedder.rs:214-220` |
| A3 | A cap from power is `ev + (limit - grid) / (V x phases)`, floor division; shedding raises it only in a turn with a new reading, to the lowest of a window and of the reading before | `shedder.rs:98-131`, `move_cap` |
| A4 | An empty `Window` bucket reads as "no limit" | `shedding/window.rs` |
| A5 | Input states come from one refresh delay, passed to `observe` and `evaluate`; two spaced readings make an input live | `inputs.rs` (`N1_SPAN_MS`) |
| A6 | The current asked by Nova is 0 while the controller is **held** asleep or paused, 6 A when the link is down. It is already above 0 on a sleeping controller once the start is decided (`Start::Wake`), while `$SC` or `$FE` still waits | `charger/mod.rs:1039-1062`; `link/reconcile.rs:74-77` |
| A7 | `BelowMinimum` closes when the permitted current is under 6000 mA; caps tie in declaration order; 6 caps today | `constraints.rs:95-116`, `:350` |
| A8 | A closing gate cancels a resume decision and latches the external stop again; a pause by a gate is handed over across a restart, panic and watchdog included, whatever the mode | `charger/mod.rs:1011-1036`, `:286-308`; `run_state.rs:502-513`; `m2-pause-across-restart` A8 to A11 [L3 for restarts] |
| A9 | The code compares with `Mode::Normal` at the mode command, the pause and the resume time of the charger, and at three places of the configuration | `charger/mod.rs:525-539`, `:555`, `:1285`; `config/src/manager.rs:433`, `:1811`; record conversion `record.rs:820`, `:864` (`main`, 84cecb2e) |
| A10 | `$FE` goes out only when no `$SC` is pending or rate-limited; the boot lock is released only once the `$SC` of the target was answered with the current in force, `$NK n` included | `crates/rapi/src/link/reconcile.rs:74-77`; `link/mod.rs:874` |
| A11 | `$FS` and `$FE` without a vehicle move neither the relay nor the EEPROM: `Sleep()` and `Enable()` change the state and the pilot only, the relay closes in state C | `../open_evse/firmware/open_evse/J1772EvseController.cpp:710-728`, `:748-768`, `:1917-1938`; same code at 8.2.0 and 8.2.3. L2 2026-12-23 (task 0.3, bcd24070): five pauses and resumes without a vehicle, five `$FS` and five `$FE`, all `$OK`, no `$GS` at 0x03, every `$SC` with ` V`, no flash write (`flash.ops` 0, `nvs` bytes identical). The simulator sends no `$AT` there and skips 0x00: that window is not covered |
| A12 | The installer record is at version 3 and at most 22 B; a record can be written in the oldest version that holds its values | `config/src/record.rs:30-45`, `:250-256`; `config/tests/shedding.rs:275` |
| A13 | A record is at most 560 B, the encoder refuses more, and the refusal names the field `record`. Raising the limit or adding a kind was rejected with figures | `config/src/record.rs:25`, `:546-556`; `m2-measurements-page` D1, A3, A4, A8 |
| A14 | The MQTT record is 17 B fixed, at most 215 B of connection texts, and 1 + 52 B per topic: 550 B with six topics, 656 B with eight. A newer version makes this one record unreadable to an older image, broker included | `m2-measurements-page` A2, A6 |
| A15 | The user record must keep version 1 to stay readable after a rollback; an unknown mode makes it unreadable, which gives mode Off | `config/src/formats.rs:86-93`; `manager.rs:721` |
| A16 | State buffer 2,688 B, widest document 2,613 B. The upload reserve is asserted at compile time and depends on that buffer | `api/src/render.rs:33`; `m2-load-shedding` D10, D12; `firmware/esp32/src/ota.rs:114`, `storage.rs:261` |
| A17 | `release esp32` image 1,252,368 B, 120,496 B under the gate of 1,372,864 B; classic main-stack margin 1,040 B, floor 1,000 B | `main` with `m2-online-help`, coordinator, 2026-12-23 [L1 size] |
| A18 | UI 99,060 B of 102,400 B on `main`, 3,340 B free. Only the compressor of the gate (zopfli) counts; `size.mjs` (zlib) says about 4,100 B more. The built help cost 1,762 B, its prototype 608 B | `firmware/esp32/ui_pack.rs`; coordinator, 2026-12-23; `m2-online-help` F15 [L1] |
| A19 | Home Assistant's standard signs: grid positive = import, battery positive = discharging | https://www.home-assistant.io/docs/energy/faq |
| A20 | Quantities: 6 today, their "configured" bits are a `u8`. Two more fill it | `evse-core/src/measurement.rs:15-41` |
| A21 | A battery's own controller keeps the grid within some tens of W of 0 | **Unverified.** SIM tried a constant error up to 150 W. Real homes: `v1-real-charger-validation` |
| A22 | Nova publishes the charge power on `<base>/power_w`, at most once per 5 s and at least once per 60 s, when it is known | `openspec/specs/mqtt/spec.md`, "Nova publishes a minimal state at a bounded rate" [L1] |
| A23 | The recorded solar days upstream have no licence of their own next to them, so the repository's GPL-3 applies | search of the repository, 2026-12-23; not legal advice |
| A24 | Two more quantities, the solar settings and 300 B of state cost 704 B of static RAM: settings cell 336, `CHARGER` 296, readings 40, solar cell 32. A `GridInput` is 64 B, not 48 | Task 0.2, 2026-12-23, bcd24070 [L1 size]; stack and heap on esp-emu S3 [L2]. Not in the probe: the state cell between the cores (D10), rendering the `solar` object, `CapSource::Solar`, the solar store job, the third mode. Free heap of the classic chip: not measured (L3) |
| A25 | `BelowMinimum` closes on the minimum of all caps and does not say which one caused it; the resolution holds every cap and every closed gate | `constraints.rs:95-116`, `Resolution` |
| A26 | A resume is refused with any gate closed, and a gate that closes cancels a pending one and latches the external stop again. From Off, a closed gate ends only the user pause | `charger/mod.rs:524-541`, `:1011-1036`, `:1225-1246`; `run_state.rs` `cancel_resume`, `leave_off` |
| A27 | A pause is handed over to the next start only when the status is a pause by Nova for a gate and a sleep reading confirmed it after an accepted `$FS` | `charger/mod.rs:286-308` |
| A28 | A stop on a controller already read asleep makes no transition, so Nova cannot see it. It latches an external stop only on: awake then asleep with no `$FS` of Nova's, a first reading asleep after a reboot, or an `$AT FE` while the link is down | `run_state.rs:305`, `sleep_reported_while_down`, `controller_rebooted` |
| A29 | The watch on a wake that exists is not limited to Nova's starts: a fault, 0x00 after 0xFE (delay timer, unowned button) and a console `$FE` set `closure_unseen`, and 0x00 never ends it. `wake_unconfirmed` is also set by a console `$FE` and ends at 0x00 | `run_state.rs:255-280`, `wake_sent`, `enable_sent`; `charger/mod.rs:664-697`; main spec "A wake counts as charging until its outcome is seen" |
| A30 | With `$GG` silent for more than 2.5 s, the range's low is 0 and its high keeps the last value, cut at the commanded current | `ev_current.rs:15`, `:59-86`; `is_silent` |
| A31 | The shedder reads the commanded current, `$GG` and the readings, never the reason of the command. A pause or a lower current from solar is the same input as one from the user limit | `shedding/shedder.rs:84-95`; `charger/mod.rs:1039-1062` |
| A32 | After `$FE`, the controller stays in 0x00 for 25 ms (state A) or 250 ms. `$GS` is polled every 5 s, a reply is awaited 2 s, a reading is too old after 3 periods, 15 s | `../open_evse/firmware/open_evse/open_evse.h:548-551`; `rapi/src/link/config.rs`; `charger/inputs.rs:8` |
| A33 | A user pause is RAM only. After a power cut the controller boots in 0x00, not 0xFE, so nothing latches a stop: in mode Normal it charges again after 30 s, today | main spec "Explicit pause and resume commands", "Power restore with the boot lock"; `run_state.rs` `on_state` |
| A34 | A Linky with production gives two unsigned apparent powers in VA, computed every second: drawn when the active power is 0 or more, sent when it is negative. So the sign of "drawn minus sent" is the true direction, and near 0 W the value is the reactive power of the house, not 0 | Enedis-NOI-CPT_54E v3 (kept unchanged by Enedis-MOP-CPT_002E, 2025), 6.2.3.10, https://www.enedis.fr/media/2035/download |
| A35 | The reactive power of a home at rest is 100 to 300 var | **Unverified**, a plausible range used in SIM (D2b). Real homes: `v1-real-charger-validation` |

## Goals / Non-Goals

**Goals:** one number to follow, one delay before a stop, no way to keep charging without sun, load shedding untouched.

**Non-Goals:** prediction, battery state of charge, control of the battery, phase switching, a number of phases per vehicle (owner, 2026-12-18), and a minimum current of the car. Some cars (Zoe) charge badly at 6 A and want 8 to 10 A: a later change for the whole charger, load shedding included (owner). The guide states the limit. The solar cap is not a protection: a wrong value costs energy, never safety.

**Not in this change: a trial start for zero-export homes** (owner, 2026-12-23: the home automation publishes the available power instead). Such an inverter hides its spare power, so Nova would have to charge at 6 A for about 2 minutes and look whether the house starts to import. SIM, zero export without a battery, one try per 30 minutes: 7.1 of the 9.1 kWh lost each day, 1.0 bought, but 13.8 relay cycles a day (max 21). A later change would need an allowed import of one amp to climb (about 300 W on one phase), the battery power in homes with a battery (without it, the trial empties the battery at night), and a probe of how fast real inverters ramp up: at 60 s the trial fails.

## Decisions

### D1. The law: an aim, not a PI controller

| Reference | Sun alone, `T0` | With the accepted power, `Ta` | Falls when |
|---|---|---|---|
| grid surplus | `I_ev + (aim - G') / (V x phases)` | `T0 + accepted / (V x phases)` | `G' > aim` |
| solar power for the car | `max(S, 0) / (V x phases)` | `(max(S, 0) + accepted) / (V x phases)` | the target is lower than the cap, always |

**`target = max(T0, min(6000 mA, Ta))`**, with both references. `G'` is the grid power corrected for the battery, and `aim` is 0 W, or an export of 200 W with battery first (D2). `S` is the received value, taken as it is. The voltage is the one in force when the reading is taken.

**Accepted grid power buys the 6 A minimum and nothing more** (owner, 2026-12-23). It fills the gap up to 6 A; above, the car takes the sun alone. SIM, at 1,000 W: 10.2 kWh a day, 2.1 bought; applied at every current, 14.3 and 5.7. Charging at 16 A with sun and grid together is mode Normal with a 16 A limit: the car takes the sun first anyway. The guide says so.

**Enough sun.** A reading is enough when `target >= 6000 mA`, or, with the grid surplus, when `target < 6000 mA` but `G' <= aim + accepted` **and** the car draws 1 A or more. Both tests use the highest current of the pair, like a fall. While `$GG` is silent that value is only the last one known (A30), so the 1 A test then fails; the target test keeps it for 15 s only (below). In the second case the car proves that 6 A buys nothing that was not agreed, and the low target is only a measuring error. Everything else is "not enough" and belongs to the hold (D4). Both halves are needed, SIM:

| Rule under 6 A | 1,500 W steady, current sensor 10 % low, 3 h | No car drawing: 6 A offered without the sun for it |
|---|---|---|
| keep 6 A while nothing is imported | 1 start | 200 min a day |
| hold on any target under 6 A | **26 starts** | 37 min a day |
| **hold on import, or under 1 A** (chosen) | **1 start** | **37 min a day, the hold itself** |

**A lost `$GG` proves no sun for long** (code review of group 3, task 3.8). The first version kept the last current in the target test without a limit, "because a car that draws shows as import". A full car draws nothing and shows nothing: with 16 A as the last value and 0 W on the grid, the charge never paused. Now, once the last valid `$GG` is more than 15 s old (the time of a doubt, no new number), the current counts as 0 A in this test: only the export proves the sun. The first such reading begins a doubt, so the cap is 6 A, then the hold decides.
- *Why 15 s and not the 2.5 s of "silent":* the window of the highest current goes back 7 s, so a shorter time would drop values that were really measured, and a few lost replies would send every charge to 6 A for 60 s.
- *A car that goes on in full sun* gives back what it does not take at 6 A: the export shows 6 A or more again, the doubt ends, and the current rises once, to the sun less 6 A. No pause with a hold of 300 s; with 0 s, none with a meter of 10 s, but one is possible with a slower meter or a car that needs more than 15 s to go down.
- *Cost:* a sun of 6 to 12 A with `$GG` lost looks like a full car. The charge pauses after each hold and starts again: 9 starts in the worst hour at 300 s, 30 at 0 s (`charger_solar_bounds.rs` [L1]), under the bounds of D4. Before, it went on without a pause.
- The recorded current (`EvCurrent`) and the shedding cap do not change (INV8).

**A doubtful reading** (added in group 3) is not enough, but shows that **nothing is bought**: `G' <= aim + accepted`. The grid meter may show the car before `$GG` does, because `$GG` is the mean of a past second, read once per second. The spare power then looks gone while the car takes it. Such a reading gets 15 s before it counts (D4).

With solar power for the car no meter can prove it, so only the first half applies. Left over: at 240 V with 230 V set, a surplus steady between 1,380 and 1,440 W really buys some watts, so the hold runs out about every 7 minutes. Bounded by D4; a voltage topic removes it.

**Departure from the plan** (M2 item 3, "bounded PI controller"). The vehicle's current is measured, so the target is computed in one step instead of being approached: the measured current plays the part of the integral. There is no gain to tune, no wind-up when another cap limits the car, and a reading applied twice gives the same target, because it is always paired with the current of its own time (A1). Whole amps give a dead band of about 230 W on one phase, 690 W on three. A PI would need gains that fit meters from 1 s to 60 s: the source of upstream's tuning settings.

**The two rows need two fall rules.** With the grid, a car that draws less than allowed must not lower the cap. With the second reference there is no measured current in the law; the grid's rule used there never falls (found in SIM).

### D1b. The two references, and which home each fits

The second reference is **not a panel measurement**: it is the power that the car may use, whoever worked it out. Checked, no rule assumes otherwise: a negative value is normal (the house uses more than the sun gives) and counts as 0; it is never compared with the grid; no rule ties it to daylight, and losing it at night is only `no_data`.

Its name is "Solar power for the car" ("Puissance solaire pour la voiture"), `solar_power` in the API. The line under it says that Nova does not subtract the house (D10).

A zero-export inverter turns the panels down to the present load: 5 kW possible, house at 500 W, production reads 500 W. The unused sun is on no meter.

| Home | Grid surplus | Solar power = raw production | Solar power = worked out by the home automation |
|---|---|---|---|
| Export visible at the house meter | **Works** (default) | Works, buys more: the house is not subtracted | Works |
| (a) Export exists, the house meter does not show it | Never starts | **Works**, the house is not subtracted | Works, better if the house is subtracted |
| Export limited under 1,380 W, or 1,580 W with battery first (4,140 and 4,340 W on three phases) | Never starts by itself. **Works** once accepted grid power fills the gap to 1,380 W (not with battery first) | Do not use: the panels are turned down | Works |
| (b) Zero export, no battery | Never starts | Do not use: starts only by chance, when the house itself takes 1.4 kW of sun | **The only way** |
| (c) Zero export with a battery | Battery first: never starts. Car first: only while the battery charges | Do not use: only while the battery charges | **The only way** once the battery is full |

The page and the guide promise the bold cells and no more.

SIM, kWh a day to the car (bought for it), starts a day: six solar-only days, raw production 9.5 (2.0) against grid surplus 6.5 (0.4); case (b), a right computed value 6.6 (0.4), 5.2 starts, against 0 with the grid surplus; export limited to 1,000 W, 0 without and 7.9 (0.8) with 400 W accepted, because the panels open up once the car draws.

**What the guide must say about a computed value:**
- `available = what the panels could give now - the house without the car`. What they could give: an inverter that reports its potential power, a production forecast for the hour, or an irradiance sensor scaled to the panels. **A curtailed production is not it.**
- **Leave the car out of the house.** A house meter includes it. Subtracting it makes the charge stop itself: 32 starts a day (max 56) instead of 5 in SIM. Nova publishes the car's power (A22), so the automation can remove it.
- The battery: subtract what it needs to go first; leave it out for the car to go first. Not both the automation and Nova: with this reference Nova ignores its own battery setting.
- Nova adds the accepted grid power up to 6 A, so the automation must not.
- Two chargers: the automation splits the power between them.
- Publish at a fixed interval, and only while the source itself is alive: a timer that repeats an old forecast or a dead sensor keeps the car charging from the grid. A forecast is an estimate: subtract a margin.
- Every recipe is marked "not verified on hardware".

### D2. Home battery (grid surplus only)

| Setting | `G'` | aim | Battery power |
|---|---|---|---|
| none | G | 0 W | not used |
| car first | G + D | 0 W | needed |
| battery first | G, or G + max(D, 0) when it is configured | -200 W, accepted power not used | optional; needed once configured |

With the other reference the setting has no effect, is hidden, and stays stored.

**The hole (upstream #184).** A battery keeps the grid at 0 W by itself. With an aim of 0 W, once the car charges, the battery takes less, the grid stays at 0 W, and nothing tells the car to give way. SIM (nine days, 10 kWh battery at 20 %, 30 s meter): if the battery exports a constant 50 W, it ends the day at 30 % instead of 89 %, with 6.7 kWh lost to the car (panels x 2).

**The fix.** Aim for a small steady export. A battery with room takes that export, so the car goes down about 1 A per reading, holds, then pauses. When the battery is full or at its maximum power, the export stays and the car may charge. The reserve must exceed the battery controller's own error.

| Battery's constant export error | aim 0 W | 100 W | **200 W** | 200 W with battery power |
|---|---|---|---|---|
| 0 W: energy taken from the battery, kWh/day | 0.54 | 0.35 | 0.27 | 0.16 |
| 50 W | **6.72** | 0.39 | 0.32 | 0.18 |
| 150 W | **8.47** | **7.15** | 0.37 | 0.20 |
| 0 W: energy to the car, kWh/day | 11.6 | 10.9 | 10.5 | 10.4 |

**200 W is a design choice**, not a setting, confirmed by an independent model: it costs the car 0.4 kWh a day against 100 W and stays right with an error of 190 W, where the battery ends the day as full as without a car. From 16 A the car needs 100 s with a 10 s meter, 300 s with a 30 s meter, to reach 6 A, then the hold: 0.19 and 0.35 kWh taken once.

- **Accepted grid power is not used with battery first**, and the UI hides it. It asks for the opposite of the reserve, and the battery would supply it, not the grid.
- **Battery power is optional**: the grid meter is enough for the reserve. With it, a discharge lowers the car at the next reading instead of 1 A per reading, and a battery that empties itself into the grid (tariff programs) does not start the car: 2.7 kWh in one hour without it, 0 with it.
- **A start** needs the reserve plus 6 A, 1,580 W of export on one phase, for the whole 60 s. A 2 kW load that switches every 20 to 90 s never started the car in SIM, with a battery answering in 3 s or 30 s.
- **Car first** may use the battery to supply the accepted power; the guide says so.
- Grid and battery values out of step by 15 s cost 1 % of the energy.
- **A water-heater diverter** hides the export like a battery. With battery first it keeps its priority until it is hot; the guide names it.

Rejected: a state-of-charge threshold (one more topic and setting, and the balance is still wrong under it); comparing the battery's charge with its rating (it varies with temperature and charge).

### D2b. Meters that give VA (the Linky)

The project counts 1 VA as 1 W. For load shedding this only errs on the careful side. For solar it does not: a VA is at least a W **in both directions**, so an export is overstated, and near 0 W the meter shows the reactive power of the house, with a sign that flips (A34). With a constant reactive load Q, the reading is `±sqrt(P² + Q²)`.

- **The start is hardly early.** At 1,380 VA with 300 var, the real surplus is 1,347 W: 33 W less.
- **At constant sun the current moves up and down**, because the reading jumps from +Q to -Q. This costs changes of current, not energy.
- **The reserve of battery first can fail.** A battery that sends 50 W out reads 206 VA with 200 var: the reserve of 200 W looks met, and the car keeps power that the battery should get.

SIM, nine days, constant Q, the true watts counted as bought. Batteries: 10 kWh, 30 s meter, panels x 2, a constant export error of 50 W; the battery's own power in W.

| Setting | Meter in W | 100 var | 200 var | 300 var |
|---|---|---|---|---|
| no battery: kWh to the car (bought) | 6.6 (0.45) | 6.6 (0.45) | 6.6 (0.46) | 6.4 (0.47) |
| no battery: starts, changes of current a day | 5.2, 58 | 5.2, 75 | 5.3, 186 | 5.9, 265 |
| car first: kWh taken from the battery | 0.55 | 0.66 | 0.95 | 1.42 |
| battery first, grid meter alone: kWh taken from the battery | 0.32 | 0.31 | **5.96** | **6.17** |
| battery first, with battery power | 0.18 | 0.18 | 0.21 | 0.28 |

Battery power does not close the hole. When the sun falls from 6 to 3 kW, with a battery limited to 3 kW and the same error of 50 W, the car takes the charge that the battery should get, and no discharge shows it: the battery gains 6.6 kWh instead of 11.8 from 200 var, with or without battery power.

**So: no battery and car first work with a Linky as they are. Battery first needs a grid value in W.** No new setting:
- a home battery has its own grid meter, in W and with a sign, because it regulates on it. That is the value to publish;
- without it, the home automation takes 300 off the VA sent to the grid before it publishes them (drawn power unchanged). In SIM this gives the battery its 11.8 kWh back at 200 and 300 var, for about 1 kWh a day less to the car.

Rejected: a "my meter gives VA" switch (Nova cannot know Q, so it would only be the same 300, hidden); a larger reserve for everybody (it costs homes with a meter in W).

**What the guide and the help say:** publish one signed value, drawn minus sent, never the two values on two topics; prefer a meter in W when there is one; with battery first, only a value in W, or the correction above. **Words on the page:** "W or VA" in the labels, values in W, as `m2-online-help` decided with the owner.

### D3. Falling, rising, starting

State of the module: the tracked target, the 60 s window of low targets, the phase (`waiting` or `following`), the time of the first enough reading since the last that was not, and the start of the hold.

- **Fall:** in the turn that takes a needed reading, by the rule of D1, computed with the **highest** current of the pair. Only a new reading moves it.
- **Fall of a car that follows slowly** (deviation 1, added in group 3): for 15 s after the cap fell, the highest current is also the latest `$GG` as read, not cut at the commanded current. *Why:* the recorded high is cut there and goes back 7 s only, so a car that needs 10 s to go down caused a second fall at a constant sun. *Bound:* it can only delay a fall, by 15 s at most, with the grid reference only, and it never raises anything (test `a_current_read_too_high_delays_a_fall_by_15_s_at_most`).
- **Rise and start:** in such a turn too, to the lowest target, computed with the **lowest** current, over 60 s and since the reading before the newest one of **each** needed topic. The window is seeded with 0 when waiting begins and while an input is not live (A4).
- **Each topic proves for itself** (safety review of group 3). A new reading of any needed topic lowers the cap and begins a doubt or a hold, but it says nothing about a topic that has not spoken since: counted for both, a battery that repeats 0 W every 10 s turned one good reading of a 75 s meter into 60 s of sun, and the charge never paused in 4 h (2.8 kWh bought; now 300 s and 58 Wh). *Cost:* a start or a rise needs two readings of the slower topic, so nothing up to a period of 30 s, and 120 s at most instead of 60 with a battery every 60 s. The end of a hold needs its first reading after the 60 s: 90 s at most with a period of 30 s, 120 s with 60 s.
- **A value counts until the next one arrives** (task 7.1). The window held the values received only: a meter that publishes on change, quiet for 61 to 90 s after a low value, opened the cap 5 s after the sun came. Now each new reading of a needed topic first counts the target that was in force until it arrived. *Cost:* a start or a rise comes one meter period later at most, measured from the first good value: 60 to 65 s with a meter of 1 or 5 s, 70 s at most with 10 s, 90 s with 30 s, 120 s with 60 s (60 s before, for the last three). On the recorded days: 7.0 instead of 7.1 kWh with a 10 s meter, 6.8 instead of 7.1 with 30 s, 6.6 instead of 7.0 with 60 s, for as many starts or fewer and as much bought or less. The bounds of D4 are the same, measured again: 38 and 10 starts in the worst hour at holds of 0 and 300 s.
- **The window is 60 to 65 s long** (deviation 3): 13 buckets of 5 s, the one that it begins in taken whole. *Why:* a fixed 52 bytes instead of every reading of a 1 s meter. *Bound:* never under 60 s; a start or a rise comes 5 s later at most.
- 60 s is not a setting. SIM, mean of the nine days as recorded, hold 300 s, 10 s meter:

| Time before a start | Car, kWh/day | Bought, kWh/day | Starts/day, mean (max) | Same with panels x 2: kWh, starts |
|---|---|---|---|---|
| **60 s** | 6.6 | 0.45 | 5.2 (10) | 18.3, 5.1 (13) |
| 120 s | 6.0 | 0.31 | 4.4 (8) | 17.3, 5.4 (14) |
| 300 s | 5.0 | 0.21 | 4.9 (8) | 14.8, 7.1 (12) |
| 600 s | 4.2 | 0.16 | 3.4 (6) | 12.8, 4.3 (7) |

An independent model gives 6.4 kWh, 0.38 bought and 5.0 starts for the chosen row.

A longer time loses up to a third of the energy and does not reliably cut the starts. The hold does: 0 s gives 10.8 starts a day (max 21, 48 with double panels), 300 s 5.2, 600 s 3.3. So the setting that the owner chose is the right one, and the guide says to raise it for cars that give up after several pauses (#587, #684).

### D4. The hold

**When it applies.** Only to a charge that runs, or whose start command has left:
- the last state read is awake and Nova asks for a current. **Awake is 0x01 to 0x03 only** (deviation 2; the first draft said "not 0xFE nor 0x00"). *Why:* in a fault or in an unknown state (0xFF) no current flows, so there is no charge to hold. *Bound:* less current than the draft, never more: the cap is 0 or what 60 s of sun proved, and a charge after the fault needs 60 s again if its cap fell to 0; or
- **a start of Nova's is in progress**, a latch of its own in the charger.

"Asked above 0" alone is not enough: it is already true while `$SC` waits before `$FE` (A6), so a hold would keep the gate open and `$FE` would go out without sun. There, a reading that is not enough, or a missing one, gives 0 mA and `waiting`: the `$FE` never leaves.

**The latch "start in progress".** The watch that exists cannot serve (A29): at night, a delay timer that wakes the controller would have opened the solar gate for a whole hold, and a controller that stays in 0x00 would never have ended it.
- **Set** only when a `$FE` or `$SB` of Nova's own is taken by the UART, never by a console frame, a local wake or a fault. A re-sent `$FE` does not move its start.
- **Cleared** by the first reading after the reply that is not 0x00 (awake: the hold goes on from the state; asleep: "paused externally", as today), by a controller reboot, by any other closed gate, by a user pause, Off or an external stop, and **15 s** after it was set.
- **Why 15 s:** it is the age at which a state reading is too old (A32), so no new number. It leaves room for one lost poll: 2 s of `$FE` unanswered + 5 s + 2 s of a lost `$GS` + 5 s = 14 s. The controller itself needs 250 ms. After it, a controller still in 0x00 is treated as not started: without enough sun, 0 mA and `$FS`.

- **A lost `$FE`** (deviation 4): a 0xFE read after a `$FE` without an answer keeps the latch. *Why:* the reading may be older than the wake, and the link sends the `$FE` again. *Bound:* the same 15 s. The link's later try comes about 30 s after the first ones, so without sun the start is over by then (0 mA, `$FS`). In sun nothing is lost but time: a new 60 s and the dwell.

**The doubt** (coordinator, 2026-12-23, after two measurements). With a 1 s meter without delay and a hold of 0 s, a steady surplus started the charge 37 times an hour, each stopped by the first reading that showed the car before `$GG` did; with a hold of 300 s each start spent 61 s in a hold. The rule, at any time of a charge:
- A doubtful reading (D1: not enough, nothing bought) puts the cap at 6000 mA and gives no verdict for **15 s, counted from the first one** since the last enough reading. It is not counted as enough either: the 60 s that end a hold begin again. Nothing rises: the reading is in the 60 s window like any other.
- **A new enough reading of the grid power ends the doubt**, without a hold. A battery power reading does not: it would pair the old grid power with the current that the car has begun to draw since, and take that for sun. It does not wait for the battery either, so a slow battery topic does not turn the doubt of each start into a hold.
- **The hold starts, or goes on, at once** at a reading that shows a purchase, at a missing or stale one, and at the end of the 15 s, with whatever is known. It counts from the first doubtful reading, so a hold of more than 15 s is not longer than before (INV6), and a shorter one lasts 15 s here.
- Everything else acts at once: a closed gate, a pause, Off, load shedding, every other cap. The reference "solar power for the car" does not use `$GG`, so it has no doubt.

*Why any time, and not only after `$FE`:* cars often take 20 to 30 s to draw. Host model, 1 s meter, `$GG` 1 s late, 1,450 W, hold of 0 s, cars that begin to draw 0 to 45 s after the start, at 1 A/s, 3 A/s or at once: 1 start in all. Counted from `$FE`, a car 20 s late had 31 an hour; judged at the first `$GG` measured after the wake, every car had 35 to 37, because that `$GG` rightly shows 0 A.

**What "nothing is bought" means for a home battery.** `G'` and the aim are those of the law (D2), so the power that a battery gives to the car is a purchase wherever Nova can see it:

| Setting | Doubtful when | The battery feeds the car |
|---|---|---|
| none | `G <= accepted` | Not seen, as in the whole law: the setting says that there is none |
| car first | `G + D <= accepted` | A purchase, above the accepted power, which D2 lets the battery supply |
| battery first, its power configured | `G + max(D, 0) <= -200 W` | A purchase: each watt that it gives must be covered by one more watt of export |
| battery first, its power not configured | `G <= -200 W` | A battery that regulates the grid to 0 W does not leave this export while it gives power. One that empties itself into the grid is not seen (D2) |

A battery power that is configured and missing or too old is a missing input: no doubt, the hold at once.

**What it costs at worst:**
- **One doubt:** 6 A for 15 s that the meter does not show, if a car begins to draw just after the reading of a slow meter: 6 Wh on one phase, 17 on three.
- **Doubt, enough, doubt:** each enough reading gives the next doubt its own 15 s, so the 6 A have **no limit in time** while an enough reading comes in every 15 s. No reading of such a series shows a purchase, the relay does not move, and the first one that shows a purchase starts the hold. In practice this is a full car with a surplus that moves around 1,380 W; a car that draws its 6 A buys at each low reading, and holds. The simulations of D1 to D6 were run without the doubt.
- **A full car, or one under 1 A, with a steady surplus that is too small:** the hold ends as before, one pause and no start. A car that takes 1 to 6 A and buys nothing is enough sun (D1), as before; if it buys, it holds.

**Left over:** a car that takes more than 7 A at once, within the delay of `$GG`, goes back to 6 A until the next rise.

**No vehicle when mode Solar is entered** (code review of group 3, task 3.8). 0x01 is awake without a vehicle. Chosen at night in that state, mode Solar gave a hold, and a car plugged in during it drew 6 A without sun. So entering mode Solar, or entering it again after a change of settings (D6), with 0x01 as the last state read gives no hold: 0 mA and `waiting`, with sun too. *Cost:* one `$FS`, then one `$FE` after 60 s of sun and the dwell; the relay does not move (A11). The rule is for the entry only:
- a charge that already runs in mode Solar keeps its hold when 0x01 is read, because a wake may go through it (0x00, 0x01, 0x03);
- a start of Nova's in progress goes on;
- so an offer that the sun has made without a vehicle keeps its hold too, and a car plugged in during it draws 6 A until its end, one hold time at most.

The bounds on `$FE` are the same: an entry can only remove current, and each start needs its 60 s and the dwell. Only a person can enter again.

**What it does.** A reading that is not enough (D1) and not in doubt, or a needed input that is not live (D5) starts the hold: the cap is 6000 mA until the hold time has passed, then 0 and `waiting`. One timer serves both causes. It is the only delay before a stop, and since it starts at the earliest with the charge, it is also the minimum charge time. While a start is in progress the cap stays at 6000 mA even with a hold of 0 s: that lasts until the next state reading, 15 s at most, and a cap of 0 there would add a relay cycle or leave the controller asleep with nobody holding it. When Nova asks for 0 (any other pause), the hold ends and `waiting` begins: a hold never starts a charge.

**What ends it.** A live reading that is enough, when the newest one of **each** needed topic came at least 60 s after the **first** enough grid power (or solar power for the car) since the last reading that was not enough, with no missing value between. Counting from the last bad reading would let one good reading end it: a 75 s meter that alternates bad and good then kept the car at 6 A for 4 h in SIM, 2.8 kWh bought; with this rule the charge pauses after 5 minutes.

Worst case, missing data included: 60 s window + 30 s dwell + hold. That is 9.2 cycles per hour at 300 s and 40 at 0 s (SIM, worst patterns of sun or of bad readings: 9.2 and 36). On the recorded days: 13 per day at most at 300 s.

**What it does not bound.** A bit more than 60 s of sun in every 5 minutes ends each hold just in time, so the car stays at 6 A as long as that lasts (SIM, 4 h: 6.7 kWh, 4.4 bought). INV6 allows it: the sun is really there each time, and the user chose the hold time. The same holds for a feed that fails for less than the hold.

### D5. Missing data

A needed input that is not live never starts or raises anything. During a charge it uses the hold: 6 A, then the pause. The state is `no_data` with the shedding reason from the first turn, so the user reads the true cause while the car still charges. When readings come back, the same timer goes on until 60 s of them were enough.

The first draft paused at once. An `unavailable` every 2 minutes then opened the relay 30 times an hour in full sun. With the hold, SIM, 10 s meter: 1 start in 4 h, and the charge goes on. A dead feed costs one hold at 6 A, 0.12 kWh at 300 s. Bad and good readings that alternate faster than 60 s never end the hold and never allow a start: the charge pauses and stays paused. That includes an `unavailable` every 2 minutes with a meter of 30 s or slower, because two readings and 60 s no longer fit between two failures. **With a hold of 0 s, a bad value every 2 minutes prevents any start, with a 10 s meter too** (deviation 5). *Why:* two readings, the window and the dwell of 30 s do not fit between two failures, and without a hold each failure pauses at once. *Bound:* no charge and no relay cycle, nothing bought, and the reason is shown; a hold of 300 s charges through it. Slower alternation can repeat the hold (D4). Load shedding is a protection and keeps its own fallback: `stop` still pauses at once.

**One look per control turn** (code review of group 3, task 3.9). Nova keeps only the latest reading of each topic (spec `mqtt`) and judges it once per turn:
- A bad value that a good one replaces before the same turn is not seen, neither by the hold nor by a start. Accepted: the charge then rests on a valid value. A counter of bad values would only add pauses.
- A grid power and a battery power received before the same turn are one reading, dated by the grid power. If the battery power alone made it enough, the 60 s that end a hold count from that grid power, and not from the next one as in two turns. Accepted: both values were valid at that moment, and the difference is one meter period.

**A restart has no hold**: in mode Solar, Nova starts in `waiting` with 0 mA. The timer is in RAM, so restarts in a row could otherwise charge at 6 A all night. An MQTT settings change keeps the timer and goes through the hold.

**The refresh delay is shared with load shedding.** It describes the meter, not the use, and the inputs keep one run state for one delay (A5). Both pages show it and both write the same field. Rejected: a second delay (two states per input, two settings to explain).

### D6. Entering and leaving mode Solar

- Outside mode Solar the cap is `Absent` and the module is reset.
- **Without a vehicle** (0x01), it starts in `waiting` with 0 mA (D4), and so does a change of settings, which then ends a hold that runs.
- **During a charge**, it starts in `following` with the target of the newest reading: the current falls at once, the hold runs, then the pause. No condition depends on who started the charge (#387, #283). A change of the reference, the battery setting, the accepted grid power or the phase count drops every target and enters again the same way, but **a hold that runs keeps its start**: settings saved again and again cannot prolong it (INV6).
- **From Off**, a resume decision as for Normal, in `waiting`: see D6b.
- **Between Normal and Solar** no pause ends.
- Every place of A9 treats Solar as Normal, through one helper, "the mode allows charging".

### D6b. A resume without sun

Today a closed gate refuses a resume, and a gate that closes cancels it (A26). In mode Solar that locks the car out: paused at 17:00, Resume at 21:00 is refused, and the sun of the next day changes nothing. From Off it is worse: Solar always starts at 0 mA, so an external stop could never end, even at noon.

- **"Solar alone closes the gate"** is a pure test on the resolution (A25): `BelowMinimum` is the only closed gate, the lowest cap without Solar is at least 6000 mA, and the reason is not `option_off`: then no sun would ever count, and the resume is refused. No new gate, no new state.
- **Accepted.** Resume, a short press and Off to Solar are accepted when no gate is closed or solar alone closes it. The 30 s rule and every other refusal stay. If load shedding is under 6 A too, it is not solar alone: refused, as its spec says.
- **Converted.** In the control turn, when solar alone closes the gate, a pending resume is not cancelled: it becomes Nova's own pause for a closed gate. The user pause and the external stop are over, nothing stays pending, and `resume_ends_stop` is cleared, or a later cancel would bring the old stop back. From there the known rules apply: sun for 60 s, dwell, `$SC`, one `$FE`. The same happens when a cloud comes between an accepted resume and its `$FE`. Any other closed gate cancels as today, and the external stop is back.
- **Once `$FE` has left**, solar does not close the gate while the start is in progress (D4), so there is nothing to convert. If the 15 s pass with no outcome, a decision still pending is converted like before `$FE`. Another gate that closes then follows the rule of today: no final answer, the external stop stays; a final answer, the next reading decides. The three requirements that say "a closing gate leaves the external stop" get the solar exception (`charge-control` delta).
- **A later stop wins when Nova can see it**: a pause or Off in Nova always; a stop at the controller only if it was read awake first, after its reboot, or reported while the link is down (A28). The controller sleeps during the wait, so its own timer that "stops" it changes nothing Nova can read, and the sun starts the charge. The same is true today of any pause by Nova. Nova owns the button, so its press is a decision of the user, not a stop (below).
- **A resume by mistake can be undone in place.** While the charge waits for the sun, its dwell included: the screen offers "Stay paused", which sends the pause command; and a second short press does the same **if the first one had ended a user pause or an external stop**. Both give a user pause, whatever was there before: an external stop comes back as a user pause, which holds at least as well, since a local wake ends an external stop but not a user pause when Nova owns the button. The mark is the button's undo that exists today (`button_resume_undo`), kept until `$FE` leaves instead of cleared; the factory reset may still use it, on the safe side. A press while nothing was paused by the user changes nothing: someone who presses to start the car in the evening must not lock it out of the morning's sun.
- **Across a restart of Nova alone:** the pause is Nova's, so the existing hand-over applies when a sleep reading confirmed it after `$FS` (A27). If not, "paused externally": a refusal to start. A user pause always gives "paused externally", so it lasts.
- **Across a power cut:** every pause is lost, the user's too (A33). The controller boots in 0x00, Nova's `$FS` makes the pause its own, and the sun starts the car, as mode Normal starts it today after 30 s. Only **Off** is stored. The guide says to choose Off for a stop that must last. Storing the user pause would be a change of its own, for both modes.
- **The user is told**: the answer is 200, the banner says that charging starts when there is enough sun.

A charge can thus start hours after the resume, with nobody near. That is what mode Solar means, and it already does so after each night. `safety-reviewer` checks it (0.6).

Rejected: a second press that always pauses while waiting (one press to start the car would keep it off the next day); keeping the decision pending until the sun comes (a state that lives for hours, beside the pause that says the same); refusing with a clearer message (the car stays uncharged until someone is there in full sun).

### D7. Option, mode and their storage

- **Solar settings:** `installer` record v4 = v3 + `{enabled, reference, accepted_w, hold_s, battery}`, at most 29 B, written as v4 only when they differ from the defaults (A12), so a unit that does not use solar can always go back. Rejected: a record of its own (a new kind, A13), the user record (A15). They need the installer PIN; the choice of the mode is free for everyone (owner).
- **Mode:** a third value in the user record v1. An image older than this change reads it as a lost record: mode Off, 6 A, warning `user_settings_lost`. That is a stop, never a charge. A solar option can only be stored after the image marked itself valid, so a first trial boot never meets it.
- **Mode Solar is refused while the option is off** (`solar_off`), and **turning the option off is refused in mode Solar** (`solar_mode_active`). Rejected: switching to Normal (an unattended full-power charge, and Nova never changes the mode by itself), switching to Off (a silent stop). The checks sit on two cores, so mode Solar with the option off can still happen: 0 mA, reason `option_off`.
- The charger receives the solar settings as a level each turn, as for shedding. Factory reset stores Off first: unchanged.
- Flash: one write per change made by a person, 0 per day otherwise.

### D8. What this change adds to `m2-measurements-page`

Two measurements, `battery_power` and `solar_power`, each with one topic of at most 52 B: `battery_power_topic` and `solar_power_topic` in the measurements resource, two rows on the page. A PUT without one of these fields keeps the stored topic, as for the received power limit, so a client that does not know them erases nothing.

On the page, `placeRows` gets the measurements used by load shedding and by solar together, and both change places rows only from stored settings. So the page also waits for `installer/solar` before it shows its rows. The marks "Too old" and "Refused by Load shedding" (`problem`) come from the inputs of load shedding only and stay so: for solar, the Solar page says that no recent value arrives.

**Storage:** `mqtt` record v4 = v3 + the two topics, written as v4 only when one is set. A unit without them keeps v3, readable by the image before.

**The texts may not fit together** (A13, A14). The record stays at 560 B:
- eight topics of 52 B always fit when host, client id, user, password and base topic take 119 B or less together;
- with all of these at their longest, eight topics share 320 B, 40 B each.

Past that, either PUT (measurements, or MQTT with topics stored) can be the one refused. Today the error names `record`, a field no page has. It becomes 422 `texts_too_long` with `over_bytes`, and both pages say how many characters to remove, and that the texts of the MQTT and Measurements pages count together. Nothing is stored, and no single field is marked.

The solar settings themselves are 7 B in the installer record (D7), 22 B become 29 B.

### D9. Code layout

`evse-core/src/solar.rs`: settings, state, `evaluate`, cap, status. It uses `GridInput`, `EvRange`, `Window` and the power arithmetic where they are, in `shedding::`, made visible in the crate; battery power and solar power are two more `GridInput` of `GridInputs`. The shedder keeps owning the inputs and lends them. No trait, no shared "controller".

**Is the shedding cap still safe when solar pauses or lowers the charge?** Yes. In homes that use both, that cap can be higher in mode Solar than in mode Normal at the same moment, and rightly:
- The cap estimates limit minus house load, from readings that include the car. A review case, "the same 8,000 W reading gives 10,347 mA at 6 A and 20,347 mA at 16 A", describes two different houses. With one house at 4,320 W, the real `Shedder` gives 20,347 mA at 16 A, at 6 A and paused.
- Nothing is new for the shedder (A31): a solar cap acts on it like a user limit or a pause that an automation changes. Its rules for a vehicle that starts, slows down or stops already cover it, and a solar pause does not set its "shedding stop", so the rise filter still applies.
- After a solar pause with the house at 4,000 W of 9,000 W, a load of 7,500 W lowers the cap from 21,739 to 6,521 mA in the turn that reads it.

Measured on the real `Shedder` at commit 674e0960, throwaway harness [L1]: random house loads, a random current from 0 to 32 A in place of the solar cap, changed every 5 to 300 s (harsher than any sun), 3,000 runs of 4 h per case without rise filter, against the same loads in mode Normal.

| Meter period, delay | Worst single overload, Normal / Solar | Longest over the limit by more than 1 kW |
|---|---|---|
| 1 s, 0 s | 11.1 / 11.0 Wh | 8.5 / 10.2 s |
| 10 s, 2 s | 32.0 / 30.7 Wh | 19.5 / 22.2 s |
| 30 s, 4 s | 73.4 / 72.0 Wh | 67.2 / 66.8 s |

Total time over the limit is about a third of mode Normal's (102 against 306 s in 4 h on average, 10 s meter, 60 s filter, 300 runs), because the car draws less. The 2 to 3 s more in two cases are not a rule. The safety review ran its own closed loop on the real `Shedder`: 1,500 runs of 4 h per case, solar starts and drops timed on the house steps. The worst energy is never above Normal's, and it reads the difference as sampling:

| Longest over the limit by more than 1 kW, four meters from 1 to 60 s | Normal | Worst solar |
|---|---|---|
| 1st (fastest) | 9.75 s | 9.25 s |
| 2nd | 26 s | 22.75 s |
| 3rd | 66 s | 66.25 s |
| 4th (slowest) | 128.5 s | 122.75 s |

No new case for the breaker. Task 3.4 keeps the comparison as a test.

**Compared run by run** (code review of group 3, task 3.8), it is not only sampling. The same loads give more than 5 % more energy in the worst overload with the random solar cap in 36 of 1,500 runs with a 1 s meter, 3 with 10 s, 5 with 30 s and 13 with 60 s [L1]. Cause: the shedding cap falls by the highest current of the 7 s before the reading. When the solar cap has just lowered the car, that current is too high, and the shedding cap falls too little until the next reading after the 7 s. Example (1 s meter): solar takes the car from 30 to 26 A, the house takes 4,900 W more 4 s later, shedding asks for 13 A instead of 9, and 830 W too much last 7 s: 3.1 Wh against 2.7. A lower user limit does the same, and so does a fall of the shedding cap itself in mode Normal. The worst of these 1,500 runs is about the same in both modes, which is a sample and not a bound: 5.3 and 5.5 Wh (1 s), 22.5 and 21.9 (10 s), 61.2 and 62.3 (30 s), 113 and 109 (60 s). The test asks for 95 % of the pairs within 5 %, and for no pair above the worst run of mode Normal by more than 5 %.

**The bound** (safety review, task 7.4). A solar fall in the 7 s before a reading can delay the correction to the first reading received once the current of before the fall is out of the window, usually one meter period more. A lower user limit or a car that slows down does the same in mode Normal. Worst alignment, limit 9,000 W, a cap that falls from 32 to 16 A and a house that goes from 1,000 to 9,000 W: 7.8 Wh in 9 s against 3.8 Wh in 2.75 s with a 1 s meter, 30.9 Wh in 22 s against 24.8 in 13 (10 s), 94.3 Wh in 64 s against 69.8 in 35 (30 s), 186 Wh in 124 s against 131 in 65 (60 s) [L1]. The real solar law with the grid surplus does less: no more energy than mode Normal from 10 s on, 4.15 against 3.83 Wh with 1 s; with the solar power for the car, 11 % more at most. The test `scenario_load_just_after_a_solar_fall` holds this bound at every alignment, which random loads can miss.

`CapSource::Solar` is last, so shedding wins a tie: at 0 mA the user reads the reason that protects the house.

### D10. API and UI

State object `solar` with `enabled` (any client must know if the mode can be chosen), `state`, `reason`, `hold_left_ms`, `grid_power_w`, `battery_power_w`, `solar_power_w`; `limits.caps.solar`; `installer.solar_rev`. The target is shown once, as the cap: upstream shows a raw and a smoothed current that disagree (#685).

In the code (group 5): the solar view has its own cell between the cores, beside the snapshot, as the shedding view does. When the snapshot is older than its maximum age (core 1 stalled), the three power values are `null`: they are not live. The hub slot of a stream was full (1,024 B), so it holds the sum of the four installer revisions (each only increases) and one digest of the shedding and solar views; it is 1,016 B on the host. The solar settings cross to core 1 in one cell with the shedding settings (`GRID_SETTINGS`, task 5.4), written whole from one read of the configuration and read once at the start of a turn: core 1 never pairs the refresh delay of one store with the settings of another.

The settings page turns each live input into a sentence, "Right now: 1,200 W go to the grid", to compare with the meter: a reversed sign is the most common setup mistake (#106, #387).

From 1,380 W of accepted grid power (4,140 W on three phases) the car charges at 6 A without any sun, at night too, with either reference. This is what the setting asks for; the page and the guide say it.

On three phases, the page says that charging starts at about 4,100 W of surplus, also for a car that uses one phase only: Nova does not know the car's phases.

A week without sun leaves the car uncharged. The waiting banner says that the car is not charging, and to choose Normal to charge now. No notification in this change.

While the charge waits for the sun, the main button is "Stay paused" ("Maintenir la pause", the label that exists), and "Resume" after it (D6b).

The refresh delay goes up to 600 s and is shared: the Solar page says that a longer one makes load shedding react later when the meter stops.

**One short line per field, at most 90 characters; the rest is in the help** (rule of `m2-online-help`, owner 2026-12-23). The lines:

| Field | English | French |
|---|---|---|
| Enable solar charging | Charges the car with your spare solar power, in mode Solar of the Charging screen. | Charge la voiture avec votre surplus solaire, en mode Solaire de l’écran de charge. |
| What Nova follows: power sent to the grid | Nova follows what your meter shows going to the grid. | Nova suit ce que votre compteur montre partir vers le réseau. |
| What Nova follows: solar power for the car | Nova uses this value as it is: it does not subtract the house. | Nova prend cette valeur telle quelle : il ne retire pas ce que la maison consomme. |
| Home battery: battery first | Nova leaves about 200 W to the grid, so that the battery keeps priority. | Nova laisse partir environ 200 W au réseau, pour que la batterie reste prioritaire. |
| Home battery: car first | The power that charges the battery counts for the car too. | La puissance qui charge la batterie compte aussi pour la voiture. |
| Accepted grid power (W or VA) | Only to reach the 6 A that a car needs. Above that, the sun alone. | Seulement pour atteindre les 6 A qu’il faut à une voiture. Au-dessus, le soleil seul. |
| Keep charging when the sun drops | Charging goes on at 6 A, partly from the grid, then pauses. | La charge continue à 6 A, en partie sur le réseau, puis se met en pause. |
| Meter value is too old after | Shared with Load shedding: longer, it reacts later if the meter stops. | Partagé avec le délestage : plus long, il réagit plus tard si le compteur s’arrête. |
| Measurements, battery power | In W or VA (not kW). Positive if the battery supplies the house, negative if it charges. | En W ou VA (pas en kW). Positif : elle alimente la maison. Négatif : elle se charge. |
| Measurements, solar power for the car | In W or VA (not kW). Your panels’ output, or a power worked out by your home automation. | En W ou VA (pas en kW). Production des panneaux, ou puissance calculée par la domotique. |

**Notices**, only when they apply, never moved to the help: the car charges at 6 A without sun, at night too (accepted grid power of 6 A or more); charging starts at about 4,100 W on three phases; a missing measurement; the option cannot be turned off in mode Solar; a save drops the solar charge to 6 A. The live sentences and the banners stay whole. The live sentences are hidden while the page has no live state from the charger. The hold banner reads "Not enough sun: 6 A for {time} more, then a pause." ("Pas assez de soleil : 6 A pendant encore {time}, puis pause."), and a screen reader hears it without the countdown; the waiting banner reads in French "Pas de charge. Démarre seul avec assez de soleil. Normal charge tout de suite."

**Help topics**, each `docs/help/en/<topic>.md` and `docs/help/fr/<topic>.md`:

| Topic | Beside | What it answers | Guide section |
|---|---|---|---|
| `solar` | Enable solar charging | What it does, the order of the steps, the check of the sign | solar, quick setup |
| `solar_reference` | What Nova follows | Which one for which home; panels that never export | solar, which reference |
| `home_battery` | Home battery | Battery first or car first; a battery that stays low; battery first needs a grid value in W | solar, home battery |
| `accepted_grid_power` | Accepted grid power | Up to 6 A only; charges at night from 6 A; 16 A with sun and grid is mode Normal | solar, accepted grid power |
| `solar_hold` | Keep charging when the sun drops | Clouds, 0 for none, longer for cars that give up | solar, clouds |
| `battery_power` | its Measurements row | Sign, when it is needed | recipe, battery power |
| `solar_power` | its Measurements row | Production or computed power, the car left out of the house | recipe, solar power for the car |

The names are added to `topics` in `web-ui/src/lib/help.ts`; each button is a `Help` in a `.with-help` row. Two existing texts change, in both languages, within the 1,500 characters of the check:
- `refresh_delay`, whose button is on the Solar page too: with solar charging, 6 A for the hold time, then a pause;
- `grid_power`: "drawn minus sent" for a Linky with production, and VA is not always the careful side: battery first needs W (D2b). The guide has the same sentence (recipe, "W or VA").

The window says only "This help comes from GitHub." (owner): no solar text adds to it.

**UI size: solar does not fit in 102,400 B.** 3,340 B are free (A18). A throwaway build with the lines above in both languages, the page, the two rows, three modes and the banners, without tests or polish, adds 4,330 B with the compressor of the gate [L1]: about 1,800 B of page, 1,800 B of texts, 700 B elsewhere. That is 103,390 B, 990 B over, before the corrections of the reviews and without `m2-nova-icon`, which takes its share too. Reviews tripled the cost of the help from prototype to product (A18), so 104,000 to 106,000 B are plausible. Sharing the form fields with Load shedding saves only 70 B, and no text is left to cut that prevents nothing.

Since then `m2-ui-size` brought `main` to 98,070 B, icons and app included: 4,330 B are free, exactly what the throwaway build added, so nothing would be left for the corrections. The 110,592 B stay, as a limit and not as a target.

The image is not the limit: 120,496 B are free under its gate. The owner accepted 110,592 B on 2026-12-23 (Q2).

### D11. Budgets

"Today" is `main` at 7f0f3d22; "This change" is measured with the glue of task 5.4, before the UI of group 6 (esp32s3 rows on esp-emu, L2).

| Item | Today | This change |
|---|---|---|
| Image `release esp32` (gate 1,372,864 B) | 1,251,952 B [L1] | 1,275,296 B, + 23,344 B, 97,568 B under the gate [L1]. Group 6 adds its UI: + 4,330 B by prototype, + 11,532 B at most |
| Image `release esp32s3` (same gate) | not rebuilt | 1,301,312 B, 71,552 B under [L1] |
| Image `test esp32`, `test esp32s3` (gate 1,572,864 B) | 1,284,992 B, 1,310,000 B | 1,308,192 B, 1,333,120 B [L1] |
| Static RAM, classic (main stack over 32,768 B) | `release` and `test` 1,040 B, 40 B over the floor of 1,000 B | 1,040 B in both, with 912 B (`release`) and 928 B (`test`) off `MAIN_BYTES`; `emu` 5,904 B. At most 1,280 B were allowed. Of them: `config` manager 352 B, `control` charger 336 B, solar view 48 B, readings 40 B, PUT verdict 24 B, settings cell 12 B, the rest section growth [L1] |
| Static RAM, esp32s3 | | + 928 B; main stack 59,448 B over 32,768 B on `test`, `MAIN_BYTES` unchanged [L1] |
| Main stack high-water (limit 24,448 B) | 20,920 B used at most | 21,956 of 92,152 B; core 1 2,760 of 7,936 B (`test esp32s3`) [L2]. Classic: L3 |
| Heap, classic | 3 streams, lowest column of `m2-load-shedding` D12: 68,088 B; MQTT and one stream: 78,680 B [L3] | derived, not measured: about 66,600 B against a full need of 61,928 B; about 77,580 B against the bar of 73,728 B. Measured in 9.4 on `release` [L3]: 64,584 B with 3 streams, 77,320 B with MQTT and one |
| Heap, esp32s3 | 75,400 B free, 6,176 B per stream | 75,208 B, 6,368 B per stream [L2] (table below) |
| State buffer | 2,688 B | widest state 2,838 B (task 5.3 [L1]), so 2,880 B: + 192 B per stream and per reply, + 384 B on the upload reserve |

**UI measured (task 6.3, 2026-12-23, compressor of the gate [L1]):** 103,112 B, +4,739 B over `main` at 98,373 B (6.2 +4,139 B, 6.3 +600 B), 7,480 B free under 110,592 B. Images after the merge, with the UI: `release esp32` 1,280,000 B, 92,864 B under the gate; `release esp32s3` 1,306,080 B, 66,784 B under.

**Upload reserves with 2,880 B** (the rows of `m2-load-shedding` D12, worked out again in task 5.3). HTTP headroom of the read cache 2 x (2,048 + 2,880) + 512 = 10,368 B; hot reserve 32,768 + 10,368 = 43,136 B; held reserve 43,136 + 960 (slot table) = 44,096 B, the figure that `ota.rs` asserts; full reserve 44,096 + 24 x 512 = 56,384 B. With the work block of 5,544 B: held need 49,640 B, full need 61,928 B, the figures of `tests/l2/test_stream_heap.py`.

Measured on `test esp32s3`, `test_stream_heap.py` whole (task 5.4, L2; on the classic chip esp-emu runs no network task, so the file skips there and its free heap stays L3):

| Rows of `/debug/stats` | Free |
|---|---|
| Idle; 1, 2, 3, 4 streams | 75,208; 68,840, 62,472, 56,104, 49,736 B |
| Upload running beside 2 streams, hold not proven (MQTT off or yielded) | 52,496 B |
| Held upload running beside 3 streams | 42,720 B |
| 3 streams and an upload with the link cut | 503 `busy`, streams kept |

At `Block::take`, derived from those rows as in D12 (the row plus the stats request's buffers, 4,928 B, less the upload connection's 4,432 B): beside 2 streams, hold not proven, 62,968 B, margin **1,040 B**; beside 3 streams, held, 56,600 B, margin 6,960 B. So `MAIN_BYTES` of esp32s3 stays as it is.

## Simulation

Throwaway Python model of D1 to D5 with a 1 s step, meters of 1 to 60 s with 2 s of delay, a vehicle that follows at 1 A/s or 0.2 A/s, and a battery that regulates the grid to 0 W. Data: the nine recorded days of `divert_sim/data` with a step of 2 minutes or less, as recorded and with double panels; house load derived from the recorded grid power for three days, invented for the six solar-only ones. The numbers compare rules; they do not predict a real home. They were run again on 2026-12-23 with the rules of D1, D4 and D5 as they now stand; the trial start (Non-Goals) and the upstream comparison are from the first run. Task 7.2 replays the same days through the real code.

- Meters of 1, 5, 10, 30, 60 s: 6.6 kWh a day each, 5.2, 5.2, 5.2, 5.7, 5.0 starts (max 13). A slow vehicle changes less than 1 %. Slower meters need a longer refresh delay: 75 s, 6.4 kWh and 4.6 starts; 120 s, 6.1 and 4.8; 540 s, 5.3 and 2.8.
- Accepted grid power 0, 300, 500, 1,000 W: 6.6, 7.6, 8.3, 10.2 kWh to the car, of which 0.5, 0.7, 1.0, 2.1 bought; 5.2, 6.0, 6.8, 5.8 starts.
- `unavailable` every 2 minutes on the recorded days: 5.7 starts (max 11) and 5.4 kWh; pausing at once gave 94 starts and 0.1 kWh.
- Nobody plugged in, or a full car: 5 pauses a day (max 10, 13 with double panels).
- Grid power averaged by the meter over 60, 120, 300 s: 5.3, 6.0, 5.7 starts, 0.49, 0.58, 0.91 kWh bought, and 63, 108, 166 changes of current a day against 58.
- Two chargers in mode Solar on one meter: 32 starts a day for one of them (max 56) and 2.8 kWh bought, against 5.2 and 0.5.
- Reversed sign: the current climbs to its maximum, 65 of 72 kWh bought.
- A single-phase car on a three-phase charger, panels x 5: 0.3 kWh bought a day, no oscillation, but 4.1 kW are needed to start.
- **Upstream**, own model written from audit 2.2 and the issue texts. On recorded days its energy is about the same as Nova's (grid 6.5 against 6.6 kWh; raw production 9.9 against 9.5): what it loses, it loses in the failures. Surplus to 0 at 16 A: Nova stops after 310 s; upstream after 630 s, still at the old current all that time in the frozen case (0.65 against 0.13 kWh bought). A 30 s reading applied again every 5 s: the current reaches 23 A for a surplus of 8.7 A.

### The real code on whole days (tasks 7.1 and 7.2, 2026-12-23) [L1]

The real `Charger` with the fake controller, a step of 500 ms, `$GG` 1 s late, a car at 1 A/s. Tests: `charger_solar_days.rs` (invented days) and `charger_solar_recorded.rs` (upstream's days, read in place, run by hand; one missing directory and it says why it skips).

**Recorded days**, grid value every 10 s and 2 s late, hold 300 s, mean per day: kWh to the car (bought), starts (max). The house load of the six solar-only days is invented, and not the one of the model.

| | Real code | Model above | Upstream, model from audit 2.2 |
|---|---|---|---|
| Grid surplus, nine days | 7.0 (0.4), 5.2 (10) | 6.6 (0.45), 5.2 (10) | 7.7 (0.6), 5.0 (12) |
| Same with double panels | 18.7 (0.4), 5.4 (14) | 18.3, 5.1 (13) | 20.6 (0.6), 2.9 (7) |
| Raw production, six solar-only days | 9.7 (1.7), 3.8 (7) | 9.5 (2.0) | 10.1 (1.8), 2.8 (7) |
| Grid surplus, meter of 1, 5, 30, 60 s | 7.1, 7.1, 6.8, 6.6 kWh; 5.2, 5.2, 4.0, 4.0 starts | 6.6 kWh each; 5.2, 5.2, 5.7, 5.0 starts | |

Failures 2, 3 and 5, same tests:

| Case | Nova | Upstream's model |
|---|---|---|
| Surplus from 16 A to 0 | stops after 302 s at 6 A, 120 Wh bought | after 553 s: 216 Wh at 6 A, 564 Wh when frozen at 16 A |
| Surplus from 32 A to 0 | 302 s, 141 Wh | 963 s, 394 Wh: the smoothing alone |
| 8.7 A of sun, a 30 s reading applied again every 5 s | 8 A at most | 32 A |

The audit does not say what upstream asks for under 6 A, so both ways are shown. It says that the 600 s of minimum charge run beside the smoothing, so the 16 minutes come from 32 A here, not from two delays one after the other. The PV ratio is 1.

**Invented days**, a clear day and two of broken clouds, panels of 6 kW (12 on three phases, 9 with a battery); each cell has the three days:

| Home | Starts | From the sun, kWh | Bought, kWh | Changes of current |
|---|---|---|---|---|
| meter 1 s, 4 s late | 1, 20, 15 | 35.1, 16.1, 16.3 | 0.0, 2.2, 1.8 | 51, 520, 540 |
| meter 10 s, 4 s late | 1, 20, 14 | 35.1, 15.6, 15.9 | 0.0, 2.3, 1.9 | 55, 229, 246 |
| meter 30 s, 4 s late | 1, 20, 14 | 35.1, 15.2, 15.6 | 0.0, 2.7, 2.2 | 52, 138, 155 |
| meter 60 s, 4 s late | 1, 20, 14 | 35.1, 13.6, 14.2 | 0.0, 3.0, 2.8 | 49, 120, 132 |
| car at 0.2 A/s | 1, 20, 14 | 35.1, 15.1, 15.4 | 0.0, 2.6, 2.3 | 53, 239, 274 |
| meter on change of 10 W | 1, 20, 15 | 35.1, 16.0, 16.2 | 0.0, 2.1, 1.8 | 49, 473, 482 |
| meter on change of 50 W | 3, 10, 12 | **2.4, 1.8, 2.2** | 0.0, 0.6, 0.5 | 6, 50, 50 |
| three phases, car on one | 1, 5, 4 | 58.9, 27.5, 27.2 | 0.0, 1.4, 1.2 | 47, 561, 555 |
| three phases, car on three | 1, 20, 17 | 70.6, 32.9, 31.5 | 0.0, 6.0, 5.4 | 33, 159, 168 |
| 200 var | 1, 20, 14 | 35.3, 15.8, 16.0 | 0.0, 2.2, 1.9 | 371, 318, 345 |
| 300 var | 1, 20, 15 | 34.1, 15.5, 15.7 | 0.1, 2.2, 1.9 | 607, 372, 419 |
| 300 var, 300 VA off | 1, 19, 13 | 33.7, 14.8, 14.8 | 0.0, 2.0, 1.6 | 36, 203, 217 |
| car first | 1, 13, 10 | 54.1, 27.6, 27.3 | 0.1, 0.3, 0.3 | 61, 324, 321 |
| car first, battery power every 60 s | 1, 20, 16 | 53.3, 24.8, 24.6 | 0.1, 0.4, 0.4 | 162, 334, 296 |
| battery first | 1, 21, 20 | 44.0, 17.6, 17.6 | 0.0, 0.1, 0.1 | 45, 215, 251 |

"From the sun" includes what the car takes from a battery. A meter on change of 50 W is often quiet for more than the 90 s of the refresh delay, because the car itself keeps the grid power steady: each silence is a missing value (D5).

**Constant sun and load:** no change of current in the second hour, one start, and the current that the sun allows, without a battery and with a full one behind battery first (meters of 1 to 60 s, cars of 0.2 and 1 A/s, holds of 0 and 300 s, accepted grid power, three phases). The hole of D2b is there from 200 var, and closed by the 300 VA.

**Two limits found with car first, accepted** (the guide and the help text ask for the default hold of 300 s) (figures of throwaway scans over meters, delays and batteries). The grid power and the battery power are never measured at the same moment. While the battery gives way to a car that starts or rises, an older grid power joined with a newer battery power shows a purchase that is not there. Seen with a surplus of 1,500 W: the car takes 1,380 W, the grid value of 4 s ago says +501 W and the battery value of 3 s ago -489 W, so 12 W look bought.
- *At constant sun the current can move by 1 A*, down at such a reading and up after 60 s: up to 18 changes in 10 minutes, no relay cycle, 4 % of the energy on average in the worst set of meters.
- *With a short hold and a small surplus (1,400 to 1,700 W) the charge stops and starts*: up to 34 starts an hour at 0 s, 22 at 60 s, 15 at 120 s, 11 at 180 s, none at 240 s or with the default 300 s. The 40 an hour of the bound hold. The doubt (D4) does not help, because it needs a reading without a purchase. Ignored test: `car_first_without_a_hold_starts_once`.

## Upstream failures and what prevents them here

| # | Upstream failure | Here | Scenario or test |
|---|---|---|---|
| 1 | Charge never stops if divert did not start it (#387, #283, #691) | D6: the cap applies to any charge | "Mode Solar always decides the charge it finds", "Nova restarts during a solar charge" |
| 2 | Current frozen above the surplus (#513) | Every reading can lower it, to 6 A, and 6 A without the sun for it ends with the hold (D1) | "Cloud"; INV2 |
| 3 | Two delays in series, 16 min and more | One delay, the hold | "Cloud longer than the hold" |
| 4 | Raw and smoothed currents disagree (#685) | One target, no smoothing setting | contract test |
| 5 | Old reading applied to a new current, or a reading of the other type used (#901, #1409) | A1, D3; one reference | "Reading held for 30 s", "Slow vehicle", "Both topics received"; INV3 |
| 6 | Dead or very slow feed (#1397, #203, #199) | D5: 6 A for one hold, then a pause; the screen says at once that the value is too old | "Meter stops", "Slow meter", "Bad value every two minutes" |
| 7 | Full current at the start (#388, #312) | A10 | "Wake in the morning" |
| 8 | Relay clicks without a car (#774) | A11: no relay. 1 to 13 `$FS`/`$FE` pairs a day without a car (mean 5), no flash, no EEPROM: a rule on vehicle presence is not worth its states | L2 task 7.3 counts them |
| 9 | Cars that give up after pauses (#587, #684) | Hold, for missing data too, and 60 s before a start; at most 10 starts/h at 300 s. A car that needs more than 6 A is a later change | "Worst case", "Bad value every two minutes" |
| 10 | Mode lost at restart (#481, #1342) | Mode in the user record | "Mode Solar restored" |
| 11 | Hidden timers win (#676, #812, #492) | The banner names what decides, and a resume works without sun too (D6b) | "Paused by the user in mode Solar", "Resume at night in mode Solar" |
| 12 | Reversed sign (#106, #387), wrong voltage topic | Sentence on the page, and a check step in the guide's quick setup. No automatic warning (R8) | "Exporting" |
| 13 | Battery never charges again (#184) | D2 | "Car charging when the battery wants power" |

Not relevant: smoothing settings (none here); the shaper waking the car (shedding has its own rules). Accepted limit: a hybrid inverter that dislikes a drop from 24 to 6 A (#685); a slower fall would buy grid power for every other home.

## Invariants (each has a test task)

- INV1. The solar cap rises only to a value that no target in force in the last 60 s, or since the reading before the newest one of any needed topic, is under (3.2).
- INV2. After a reading with `G' > aim`, the cap is at most `I_high + (aim - G') / (V x phases)` or 6000 mA; with the other reference, at most `S / (V x phases)` or 6000 mA. So accepted grid power never gives more than 6000 mA (3.2).
- INV3. Turns without a new needed reading never lower the target; the hold is the only fall by time (3.2).
- INV4. With any needed input not live, the cap never rises and is at most 6000 mA, 0 mA when no charge runs and no start of Nova's is in progress (D4). An input that is not needed changes nothing (3.2, 3.3).
- INV5. The cap never goes from 0 to above 0 in a turn where that time holds a target under 6000 mA or an input that was not live (3.2).
- INV6. The cap is 0 mA at the latest one hold time after the first reading that was not enough or input that was not live, unless enough live readings came since, with no other between, and the newest one of each needed topic is at least 60 s after the first grid or solar power among them. A start in progress may push this to 15 s after its command, and a doubt to 15 s after its first reading, never more. The readings of a doubt that ends with an enough one do not count (D4). No change of settings restarts the time (3.3).
- INV7. In mode Solar the permitted current is never above the lowest of the other caps of the same turn (3.4).
- INV8. For the same readings, `$GG` and commanded current, the shedding cap is the same with solar as without, turn by turn (3.4).
- INV9. Without an accepted resume, a solar pause never ends a user pause or an external stop. No resume decision is still pending after a control turn that ends with a closed gate (3.5).
- INV10. No `$FE` or `$SB` before the `$SC` of the solar target is answered with the current in force, and none while that current is above the target. A raise refused with a lower current (`$NK n`) lets the start go on at that current; it is asked again later (3.5, 3.9).
- INV11. Mode Solar with the option off gives 0 mA (3.4).
- INV12. With battery first and a grid value in W, a battery that has room and regulates the grid to a value between -150 and +150 W gets its full charge back within the descent and one hold (7.1).
- INV13. No cap proven under one reference or battery setting is used under another, nor one proven with another accepted grid power or phase count (3.3).
- INV14. A resume is accepted behind a closed gate only when every cap but the solar one is at least 6000 mA, no other gate is closed and the option is on (3.5).
- INV15. No first `$FE` or `$SB` of a start leaves in a turn, or after a turn, whose newest needed reading is not enough or not live, until 60 s of enough readings, of each needed topic, have passed again (3.3).
- INV16. A wake that is not Nova's (delay timer, button, console, end of a fault) never raises the solar cap from 0 mA (3.3).
- INV17. During a doubt (D4) the cap is at most 6000 mA. A doubt without a new enough grid power lasts 15 s at most, and a reading that shows a purchase above the accepted power, from the grid or from a battery whose power is measured, ends it (3.3).
- INV18. Mode Solar entered with 0x01 as the last state read, and no start of Nova's in progress, gives 0 mA until 60 s of enough readings (3.8).
- INV19. A vehicle current without a valid `$GG` for more than 15 s never makes a reading enough (3.8).

## Failure modes, by step

Steps: S1 a reading is taken; S2 the current falls; S3 the hold ends, `$FS`; S4 the start, `$SC` then `$FE`; S5 the mode command and its record; S6 the solar settings record; S7 a resume without sun (D6b). The record of the topics keeps the failure modes of `m2-measurements-page`, plus the refusal of D8, which stores nothing.

| Step | Error | Power cut | Restart | Concurrent request | Client gone | Stale or reordered input |
|---|---|---|---|---|---|---|
| S1 | Bad payload: error, 6 A for at most one hold, reason shown. With a hold of 0 s: a pause at once, and no start if it comes back every 2 minutes | Readings are RAM: 0 mA, two new ones and 60 s needed | Same | Measurement settings stored: all inputs reset, 6 A for at most one hold | n/a | Retained: never live. Grid and battery out of step: at worst a fall to 6 A, held, back after 60 s |
| S2 | `$SC` refused: the link sends it again, the cap stays low | Controller boots locked; Nova asks 0 | Controller heartbeat falls back to 6 A, Nova asks 0 at boot | A lower user limit or shedding: the minimum applies | n/a | Current unknown (`$GG` silent): the low target uses 0 A, so a rise needs an export; after 15 s the old current proves no sun, so 6 A and the hold unless the export allows 6 A (D1). A car slower than the fall, or a `$GG` too high: the next fall comes 15 s later at most |
| S3 | `$FS` lost: sent again as for any pause | Boot lock holds; two readings, 60 s and the dwell before a start. A user pause is lost (A33): only Off is stored | Pause handed over (A8) | Resume by the user: accepted, waits for the sun (S7). Mode Normal at the same time: the charge goes on in Normal, as asked | Same | A sunny reading after `$FS`: a new 60 s and the dwell |
| S4 | `$SC` refused without the current in force: no `$FE` (A10). Refused with it (`$NK n`), not above the target: the start goes on at that current. `$FE` refused: "paused externally", as today | Locked, then as at boot | Before `$FE`: pause handed over. After: 0 mA at boot, `$FS`, then a normal start. One more relay cycle | Pause, Off or shedding before `$FE`: cancels it | n/a | Surplus or reading lost before `$FE` leaves, `$SC` pending included: no `$FE`. After it has left: 6 A and the hold; if nothing is bought, the hold begins 15 s after the first such reading at the latest, counted from it. `$GG` lost or late: the same. No outcome read in 15 s: 0 mA, `$FS`. A 0xFE after an unanswered `$FE`: the same 15 s after the command, then the start needs a new 60 s and the dwell |
| S5 | Write fails: the mode runs unsaved, reported as today | Before the write: the old mode at boot. Normal to Solar is written at once, like Off, so this lasts about 1 s | A restart that Nova plans waits for the write, as for Off | Option turned off at the same time: 0 mA, `option_off` | The mode was accepted: it applies | Repeated command: no change |
| S6 | Write fails: old settings run and stay | Old or new record, never a mix (`nvs-map`) | Same | Shedding or limits PUT: one writer at a time, each keeps the other's fields. Reference, battery, accepted power or phases changed during a charge: enters again, the hold keeps its start (D6) | The write ends; `solar_rev` shows it | A form older than the stored settings: the page marks the changed fields |
| S7 | The later `$FE` refused or without effect: "paused externally", as today. Pressed by mistake: "Stay paused" or a second press | Pause and resume are both lost: the pause is Nova's after its `$FS`, and the sun starts the car, as the resume asked | Handed over if confirmed after `$FS` (A27), else "paused externally": no start | Pause or Off after it: they win. A stop at the sleeping controller: not seen, the sun starts the charge (A28). Another gate closes before the conversion: cancelled, the stop is back. Two resumes: the second changes nothing | The resume was accepted: it applies | A button press replayed: at most a second resume. No reading: still 0 mA, no start |

Damaged installer record: charging is already stopped by the missing installer maximum. Damaged user record: mode Off.

## Risks / Trade-offs

- **R1. A battery with an error above 200 W** (A21) loses its charge to the car once the car charges. Battery power is only a part of the answer: Nova then sees the battery empty itself into the car and stops that, but not the charge that the battery does not get. SIM, 250 W, sun falling from 6 to 3 kW: the battery gets 2.5 of 12.5 kWh with it, 0.6 without. The guide tells how to see it (the battery stays low on sunny days) and to use mode Normal or Off until it is full. Real errors are measured in `v1-real-charger-validation`.
- **R2. A car bought at 6 A.** Holds buy about 0.5 kWh a day on the recorded days. It is the owner's choice, and adjustable to 0.
- **R3. Shared measurement code.** INV8, the comparison of D9, and the shedding suite unchanged.
- **R4. RAM of the classic chip.** Probe 0.2 before any code; the levers are those of `m2-load-shedding` D12.
- **R5. A car asleep after a long night** may ignore the morning's pilot. Only real vehicles can tell.
- **R6. No solar panels on the bench.** L2 and fed topics cover the logic, not a real roof.
- **R7. Zero-export homes depend on their home automation** (D1b). A wrong or repeated value buys grid power; the hold and the refresh delay bound a lost value, not a wrong one. Said on the page and in the guide.
- **R8. Reversed sign, or a meter that does not see the car:** the current climbs to the installer maximum or the load shedding cap and buys from the grid. No automatic warning: with a home battery the grid power does not move when the car starts, so a test would cry wolf. The guide's quick setup has a check step: start a charge and see the page's figure move toward "from the grid".
- **R9. Two chargers in mode Solar on one meter** chase each other. The guide: one at a time in mode Solar, or an automation that splits the power.
- **R10. A meter that sends averages** over more than about a minute makes the current swing. The guide: send raw values.
- **R11. A stop at the charger during a solar wait is not seen** (A28). Nova owns the button, so only the controller's own timer or menu is concerned. The guide: choose Off in Nova.
- **R12. A pause does not survive a power cut** (A33), in both modes. The guide: Off for a stop that must last.
- **R13. Battery first with a meter in VA** loses the battery's charge to the car (D2b). Nova cannot see it: the help, the guide and the check "the battery stays low on sunny days" (R1) are the only defence.

## Migration Plan

Additive: defaults for old records, `api_version` unchanged. Before going back to an older image: choose Normal, set the other fields of the solar page back to their defaults, then turn the option off (once it is off the page hides them, and one that is not at its default keeps the newer record). Otherwise the older image finds an installer record of a newer version. After an update over Wi-Fi it then never confirms itself: no charge, limits and updates refused (409), until a restart brings the newer image back. If mode Solar was stored, the mode is then Off and the user limit 6 A. Only an image flashed by USB lets the installer save the limits again. **Clear the topics of battery power and solar power for the car too**, before the update: with one of them stored, the older image cannot read the MQTT record and loses the broker and every topic, load shedding's included. The guide says both.

Later work is not blocked: OCPP profiles are one more cap; schedules can choose the mode; HTTP measurements feed the same inputs.

## Owner decisions

| # | Question | State |
|---|---|---|
| Q1 | The fixed 200 W export of battery first | Design choice, confirmed by an independent review; not a setting |
| Q2 | "The web page may use 102,400 bytes of the firmware. 99,060 are used, and solar needs at least 4,300 more. May the limit go to 110,592 bytes? The firmware keeps more than 100,000 bytes free." | **Yes** (2026-12-23), on these corrected figures |
| Q3 | Solar settings behind the installer PIN, mode Solar free for everyone | Yes, 2026-12-23 |
| Q4 | Accepted grid power | Bought only up to 6 A, both references, 2026-12-23 |
| Q5 | Minimum current of the car | Later, a change of its own, 2026-12-23 |
| Q6 | Fed topics on the test charger (group 9): publishing to the owner's broker | **Open.** Ask on the day; nothing is published without a yes |

Decided 2026-12-23: the Measurements page comes first, as its own change; the second reference; the home automation publishes the available power for zero-export homes, no trial start.
