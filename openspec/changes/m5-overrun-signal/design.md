# Design

## Context

Load shedding computes a cap from power or current readings. A reading that arrives late leaves the overrun in place for that long. Many sources can say "over the limit" sooner than they can say by how much. This change adds that one bit, for any source and any country.

Decided by the owner (2026-12-30), not reopened here: the signal is optional and only lowers; it never replaces a reading; a reading is used if one comes, else 6 A after a delay (10 to 60 s), then a pause after the same delay again, but the charge stays at 6 A while recent readings are within the limit; no rise while it is on; then the usual rules. Shedding on readings alone still lowers at once.

The default of 15 s was agreed by the owner on 2026-12-30, from the measurements below.

A 3 kVA supply is not a use case (owner, 2026-12-30: nobody runs a car charger on one). The tightest case is a full 6 kVA supply.

### Why these delays

Time before a trip, by the documents that the coordinator quoted. They were not read again for this design.

| Supply | Overrun | Time to trip |
|---|---|---|
| France, Linky (Enedis-NOI-CPT_54E v3, §7) | 1.4 times | 250 s |
| same | 2.5 times | 40 s |
| same, 6 kVA already full plus a 7.4 kW car | computed | 24 s |
| same, 12 kVA | computed | 70 s |
| Portugal (E-REDES DEF-C44-506/N) | S/Sc | 50 / (S/Sc − 1.2) s |
| Netherlands (DSMR 4.2.2) | | 30 s |

Measured on the owner's installation on 2026-12-30, five overruns:

| | Measured |
|---|---|
| Signal to the first reading over the limit | 12 s once, 0 to 0.7 s four times |
| That reading, cut within about 1 s, to the end of the signal | 7 s four times, 12 s once |
| Current of the car settled after the cut | about 5 to 7 s |
| Time between two readings | 3 to 30 s |

A delay of 10 s would have dropped to 6 A for nothing in 2 of the 5: before the reading that came at 12 s, and before the end that came after 12 s. A delay of 15 s would not in any. Hence 15 s.

| A 7.4 kW car at 6 A after the signal, at most | Delay 15 s | Delay 10 s |
|---|---|---|
| No reading over the limit: delay + 1 s + 7 s of the car | 23 s | 18 s |
| A first reading over the limit just before the end: 2 × delay + 1 s + 7 s | 38 s | 28 s |

The tightest case is a full 6 kVA supply, 24 s. The first row is just inside it with 15 s. The second row is not, with either delay. In that case the reading has made a cut, but the cut is only as large as that reading says: one that is barely over the limit, for example measured while the overrun was starting, leaves most of it. Each later reading over the limit cuts again, so a meter that sends every few seconds does not reach this case. The help gives both figures and says that 10 s gives more margin on 6 kVA, at the price of a few drops to 6 A that were not needed. The delay counts from the receipt of the signal: the lag of the source itself is unknown to Nova.

Restarting the delay is still right: in the five measured overruns the cut made by the reading was enough each time.

## Facts

Paths are relative to the repository. Lines are those of `a04e1d09`.

| # | Fact | Evidence |
|---|---|---|
| F1 | A reading carries its receipt time, never its measurement time | `crates/evse-core/src/measurement.rs:113–143` |
| F2 | `Quantity` has 12 values; the bit masks are `u16` and checked at compile time | `measurement.rs:23–43` |
| F3 | The vehicle quantities follow the 8 measurements, and code relies on the order `topics.zip(Quantity::ALL)` | `measurement.rs:67`, `crates/api/src/mqtt/dispatch.rs:336` |
| F4 | A payload above 32 bytes is `too_long`; other failures have their own codes | `measurement.rs:102, 216–220` |
| F5 | An input is live again after two valid readings 5 s apart, and stale by age | `crates/evse-core/src/shedding/inputs.rs:14, 193–202` |
| F6 | The dynamic power limit may come from a retained message and never expires | `shedding/inputs.rs:267–276` |
| F7 | A reading over its limit lowers the cap in the turn that reads it, for a live or a waiting input | `shedding/shedder.rs:298–316, 353–358` |
| F8 | The cap rises in two places only: restart after a stop, and the rise filter | `shedding/shedder.rs:338–351` |
| F9 | `stopped` is derived from the output, and restarts the rise filter | `shedding/shedder.rs:366–386` |
| F10 | The shedding cap is always in the minimum of the caps, whatever the mode | `crates/evse-core/src/charger/mod.rs:1777–1797` |
| F11 | The control loop evaluates at least once per 1000 ms | `charger/mod.rs:129` |
| F12 | A cap below 6000 mA closes the gate "below minimum"; a wake needs no closed gate | `crates/evse-core/src/constraints.rs:392`, `charger/mod.rs:1606` |
| F13 | Resume dwell and minimum off time are 30 s each | `crates/evse-core/src/charger/types.rs:36, 41` |
| F14 | Only the hand-off builds readings; a structural test holds it | `crates/api/tests/grid_readings_built_by_dispatch.rs` |
| F15 | A retained message is tested for permission before it is parsed | `mqtt/dispatch.rs:395–402` |
| F16 | The snapshot already carries a setting (`range_unit`) in the same critical section as the readings | `mqtt/dispatch.rs:65–80` |
| F17 | A store of the meter or MQTT settings changes the revision and clears readings | `mqtt/dispatch.rs:211, 240` |
| F18 | An HTTP report has at most 8 members, stored in vectors of 8 | `crates/api/src/input_report.rs:141`, `crates/api/src/mqtt/resource.rs:153` |
| F19 | The mask of HTTP inputs in the record is a `u8`, all 8 bits used | `crates/config/src/schema.rs` (`WithHttpInputs`) |
| F20 | An optional entry of a record may never carry an input of load shedding | `openspec/specs/config/spec.md`, "Safety settings are never optional entries"; `schema.rs:35–37` |
| F21 | Shedding cannot be enabled without a limit | `crates/config/src/validate.rs:128–132, 235` |
| F22 | No measurement is stored before the image is marked valid | `crates/config/src/manager.rs:2039, 2057, 2069` |
| F23 | The state document has 2 bytes free in the worst case (3,434 of 3,436); a longer buffer raises the OTA heap reserve, 45,208 B | `crates/api/src/render.rs:46`, `firmware/esp32/src/ota.rs:101–115` |
| F24 | The widest measurements document is 2,828 B; the longest PUT is 658 B of 1,024 | `crates/api/tests/handlers/installer_measurements.rs:592`; the PUT: measured by task 0.2 of `m3-http-inputs` (its archived `design.md:20`), no test holds it; `crates/api/src/guard.rs:10` |
| F25 | A measurement topic refused by the broker ends the session; the topics of the car are optional, asked one at a time after the connection, and a refusal only records the last error | `firmware/esp32/src/mqtt.rs:863–890, 898–906, 232–243, 1001–1023` |
| F26 | The page shows the shedding reason only in a fallback | `web-ui/src/SheddingStatus.svelte` |
| F27 | The web UI has 117 B left of 131,072 B on `main` | probe 0.1; limit in `firmware/esp32/ui_pack.rs` |
| F28 | Lag of the readings behind the signal: 12 s once, 0 to 0.7 s four times | history of the owner's Home Assistant, five overruns, 2026-12-30 |
| F29 | The owner's car settles about 5 to 7 s after a cut | same source |
| F30 | `release esp32` is 1,402,736 B on `main` (20,128 B left) and 1,407,872 B with this change: +5,136 B, the web UI's +101 B included, 14,992 B left | the first from the coordinator; the second measured in 4.2 |
| F31 | Room in the web UI with this change and the cuts of D9: 115 B free | probe 0.1, 2026-12-31, before the two texts of the delay were changed |
| F32 | The signal ends 7 s after the cut four times, 12 s once | same source as F28 |
| F33 | The current of the vehicle that goes with a reading is the highest of the 7 to 8 s before its receipt, never above the current it was told | `crates/evse-core/src/shedding/ev_current.rs:11–13, 59–95, 115–131` |
| F34 | The guide forbids a timer that sends the last value again | `docs/en/home-meter.md:52` |
| F35 | One invalid field refuses the whole HTTP report | `openspec/specs/http-inputs/spec.md`, "Partial reports" |
| F36 | The Charge banner says that the last meter values left no room, whenever the fallback `min` pauses, unless the user, Off or a wait for Start holds it | `web-ui/src/lib/shedding.ts` (`sheddingBanner`), `SheddingStatus.svelte` |

## Goals / Non-goals

Goals: act before the reading when it is late, with the exact amount when it is not; a bounded and visible effect when the signal is wrong; no change at all without the signal.

Non-goals: see "Out of scope" in the proposal.

## Decisions

### D1. One more quantity, `grid_overrun`

`Quantity::GridOverrun` goes after the 8 measurements and before the vehicle values (F3). It then has a topic, an HTTP source, an age, an error and a revision like the others, through the same single hand-off (F14).

- MQTT: `on`, `true`, `1`, `off`, `false`, `0`, any case, spaces trimmed. This covers the Home Assistant states and most scripts. `unavailable` and `unknown` are errors, so not on. No new error code: the row says "cannot be read".
- HTTP: `true`, `false` or `null` only. A JSON sender can write a boolean, and one form is easier to document.
- **The subscription is optional**, like those of the car (F25): a broker that refuses this topic must not end the session that carries the readings. The refusal shows as the last error on the MQTT page.
- One message is enough. The rule of two readings (F5) protects a rise, and this input never raises.

Rejected: a separate route or a separate cell (second path for the same rules); a JSON payload on MQTT (raw topics everywhere else).

### D2. When the signal is on

On means: the latest message is live, readable, says on, and is at most 900 s old.

- **Retained messages are dropped on this topic, whatever "use retained values" says.** A retained message has no age. An old `ON` would hold the charge at 6 A after each reconnection, and an old `OFF` could end a true signal and so raise the cap, which the retained rule forbids. The option of the installer stays true for readings.
- **900 s without another `ON` ends it.** A source that dies, or an `OFF` missed during a broker restart, costs 15 minutes, not days. A source that sends `ON` with each of its messages keeps it on.
- **An error or null ends it.** The owner's rule: absence triggers nothing.
- **A restart or a store of the meter settings ends it** (F17). Nothing is persisted.
- **Losing the broker does not end it.** The readings are also gone then, so ending it would raise the cap at the worst time. The 900 s bound applies.

| Option | Cost | Decision |
|---|---|---|
| No limit in time | a missed `OFF` holds 6 A or a pause until someone looks | rejected |
| The refresh delay (90 s by default) | a source that sends on change only is ignored after 90 s, during a real overrun | rejected |
| 900 s | a true overrun longer than 15 min needs a repeated `ON`; the readings and their fallback still act | chosen |

The guides ask to send the signal with every meter message, on and off alike, not retained. That keeps a long overrun on, and repairs a missed `OFF` at the next message. They forbid a timer that repeats the last state, as they do for the readings (F34): a sensor that died while on would then never reach the 15 minutes. The signal must come from the message of the device that measures it. If two senders feed it, the last message wins.

### D3. The two steps, and what a fresh reading is

Let D be the overrun delay.

- `start`: the receipt of the signal that came on, or the moment shedding was enabled if that is later.
- The first live reading over a set limit received with the signal or after it, and before step 1, moves `start` to its receipt, once. One received before the signal does not, even if the same control turn sees both.
- **Step 1**, at `start + D`: the cap in force is lowered to 6000 mA at most.
- **Step 2**, from D after step 1: in the first turn in which a needed input is not live, the signal pauses the charge. The pause holds until the signal ends, even if the meter comes back. While every needed input is live, the signal alone keeps 6 A.

"Live" is the existing rule of load shedding (F5): recent by the refresh delay, no error, and two readings after an interruption.

So 6 A comes at 2 × D at most. The pause comes at D after step 1, or when the last reading becomes stale if that is later.

**Why only a reading over the limit restarts the delay.** A reading has no measurement time (F1). One received 3 s after the signal may have been measured before the overrun. Letting it stop a step would keep the car at full current during the overrun. A reading over the limit needs no such care: it shows the overrun, and shedding has just cut the exact amount (F7). D is then the time that the cut needs to reach the source and end the signal.

**A reading from before.** A reading over the limit received with the signal or after it, but before load shedding was enabled, uses up that one restart: `start` stays at the enabling. Step 1 then comes sooner, not later.

**Why only once.** A meter that keeps reporting an overrun would otherwise put step 1 off for ever. Its readings go on lowering the cap by themselves.

**What a reading over the limit does at 6 A.** Nothing new is needed. Readings go on through ordinary shedding, which takes the car at 6 A at most once about 8 s have passed since the fall (F33). A reading over the limit then always gives a cap below 6 A, so a pause, in the turn that takes it (F7). As D is at least 10 s, this covers every reading received after the second delay. The pause holds while the signal is on, because nothing rises.

**Why the signal does not judge the readings itself.** A rule such as "pause if the latest reading since the fall is over the limit" would look at readings received just after the fall, but measured before it, at 32 A. A meter of 30 s has perhaps one reading in that time, so the outcome would depend on its phase: a pause when a message falls there, 6 A when none does. Ordinary shedding sizes such a reading with the current the car really had, and the next reading decides.

**Why no reading has to be trusted.** A reading within the limit measured before the overrun never cancels the fall to 6 A, and gives no permission later: it only keeps the meter live until it is stale. If the meter then says nothing more, the charge pauses at that moment. The phase of the meter changes when the outcome comes, not the outcome, except for a reading that is still marked by the old current (known cost below).

**The price.** In a real overrun, a meter that is slow or has just died keeps 6 A until its next reading, or until the refresh delay after its last one: 90 s by default, 600 s at most (`crates/config/src/validate.rs:73`). That is 1.4 kW per phase used. On a full 6 kVA supply it is 1.23 times the limit, below the 1.4 times that Linky holds for 250 s. If the limit set in Nova is higher than the one of the signal, live readings keep 6 A for as long as the overrun lasts. The help therefore asks for the same limit in both.

**Why 10 s at least.** The car needs 5 to 7 s to follow (F29) and the source has to see it. With less, a pause could come before the 6 A could end the signal, and a reading taken before the car has slowed could count against it. No supply in use needs less.

**Known cost: a late reading can turn 6 A into a pause.** Nova takes a reading's car current from the 7 to 8 s before its receipt, never above what the car was told (F33). A reading received more than about 8 s after the fall is therefore matched with 6 A. If the car had not finished slowing down when it was measured, the house seems to use the difference. If that reading is over the limit, the cap goes below 6 A and the charge pauses, until the signal ends. This happens when the lag of the meter plus the time the car needs to slow down exceeds about 8 s. In that window the phase of the meter does matter. The same happens today after any cut by a reading, and the error is always towards less current. It is not corrected here: crediting the car with its old current for longer would hide a real rise of the house, and change ordinary shedding, which the owner wants as it is. If it is common with the owner's meter and car, or if a current is too high or a charge does not resume, the design is reopened.

Measured in the closed loop (task 2.6, `charger_overrun_plant.rs`): a 9 kW limit, a house of 3, 5 or 7 kW, a car that goes from 32 A to 6 A in 5 or 7 s, a signal 4, 8 or 12 s late, a delay of 10 or 15 s. Phases of the meter in which the charge paused although 6 A was right:

| Lag of the meter | Reading every 30 s (30 phases) | Every 3 s (3 phases) |
|---|---|---|
| 4 s | 0 to 2 | none |
| 8 s | 3 to 6 | all with a house of 5 or 7 kW, none with 3 kW |
| 12 s | 7 to 10 | the same, but 1 with 3 kW, a signal 4 s late and a delay of 10 s |

- The more the house takes and the slower the car, the higher the count. The lag of the signal and the delay hardly change it.
- Without the signal, the 30 s meter never pauses these charges. The 3 s meter pauses the same ones: this is ordinary shedding, not the signal.
- With a lag of 4 s, as with the owner's meter, and a car that slows in 3 s, no phase pauses (S10); if it slows in 5 s, 1 phase of 30 at most.
- When 6 A does not end the overrun, the charge pauses in every phase, by the first reading received after the second delay at the latest. A reading measured while the car slows down can show too much room, and the pause then waits for the next one.
- A meter that dies, at any second from 90 s before the signal to 60 s after it: the pause comes when its last reading is stale, or at the end of the second delay if that is later.
- Every charge resumed once the signal was off and the readings showed room.

Rejected: any reading after the signal stops the steps (unsafe, above); a pause whatever the readings say (a stuck signal would stop every charge; the owner decided otherwise on 2026-12-30); the signal judging the latest reading itself (depends on the phase of the meter, above); resuming a paused charge when the meter comes back while the signal is on (relay cycles with a meter that comes and goes); a second setting for the pause (one more control for no known need).

### D4. Where it acts

In a new small file `shedding/overrun.rs`, owned by the `Shedder`: the last `ON`, the signal and its steps, the pause and its wait, the time of the last restart. The `Shedder` keeps the ceiling and the part of the signal in the present pause: none, the 6 A of an earlier restart, or the signal itself. All in RAM.

- While on, and during the wait after a pause by the signal, `move_cap` skips both rises (F8), the restart after a stop included, and restarts the rise filter each turn. Falls go on. Nothing is thus gathered behind the ceiling, and a whole filter time runs after the end.
- Step 1 lowers `cap_ma` itself, so the 6000 mA stay after the end of the signal and rise by the filter.
- Step 2 reads the same `live` flag as the fallback. With the fallback `stop` the charge is then paused already; with `min` it goes from 6 A to 0. With `stop` it is recorded as a pause by the signal all the same, so the wait follows.
- "No rise" and the pause act on the result of `Shedder::cap`, retained readings and fallbacks included: a ceiling that is the minimum of its previous value and the present one, and 0 in the pause. In the first turn that sees the signal it starts from the cap of the turn before, so that a reading of the same turn cannot raise it. If shedding was off in the turn before, there is none.
- The ceiling is dropped when the signal ends. After a pause by the signal it is kept at 0 until the rise filter time has passed (7 s at least, as for a rise), with or without live readings. The cap is then at most 6000 mA, whatever `stopped` says, and rises as after any restart below.
- A new `ON` during the wait holds 0 while it lasts. It starts the wait again only if it was on for D, counted from its receipt, and a needed input was not live in a turn from D on. Any other one leaves the end of the wait where it was, or ends the wait at its own `OFF` if that is later. A signal that flickers, or that comes back again and again while the meter is live, can thus not hold the pause for ever.
- `stopped` (F9) is computed before that ceiling, so a pause by the signal is not a stop by the readings. A stop during which the signal was on, whether it had acted or not, restarts at min(computed cap, 6000 mA). The `Shedder` remembers it while the cap is below 6 A, whatever holds it there (a reading, a retained one, a fallback, the signal), and is cleared when it is back at 6 A.
- **The restart is at 6 A for the longer of the rise filter and 40 s.** `$FE` comes after the resume dwell and the minimum off time, 30 s each, which run at the same time as the filter. With a filter under 30 s the cap was already back up, and the relay closed at up to 32 A. 40 s are these 30 s and 10 s for frames without an answer or sent again. A compile-time check keeps the constant above both. The shedder does not look at the relay. No change with a filter of 40 s or more.
- **A signal that ends after step 1, without a pause, counts for one more rise filter time.** A reading measured at 32 A may still arrive then and pause the charge. That stop restarts at 6 A, like one under the signal. A store of the settings after step 1 does the same.
- A stop that begins while a restart is held at 6 A restarts at 6 A too, but does not start that time again: only a new signal, its wait, or a stop within the filter time after it does. Otherwise a house that crosses the limit more often than the filter time would keep the 6 A of one short signal for hours. The `$FE` of such a later stop may then leave above 6 A, as it does without this input. Any other stop without the signal ends as today, at the computed cap.
- If the meter came back from the fallback `stop` while the signal was on and before step 2, that stop is over: 6 A when the signal goes off, for the time above.
- Shedding disabled: the signal is ignored and its state is reset.

Rejected: a separate cap source beside load shedding. It would need its own opt-in, status, reason and restart rule, and the "no rise" rule would have to reach into the shedder anyway.

### D5. The signal without a power meter

Not a mode of its own. Shedding still needs a limit (F21) and its readings: without them nothing says how far the current may rise again, and the car would swing between full current and a pause. With a limit, no meter and the fallback `min`, the charge runs at 6 A and the signal can pause it, without extra code, at the price of the cycle described in the risks. A mode that rises again step by step after a signal can be a later change; nothing here blocks it.

### D6. Storage and API

The topic, its HTTP choice and the delay go in the MQTT record, as fixed fields of a new version 0x82: the content of 0x81, then the HTTP choice (1 B), the topic and the delay (1 B). An optional entry is forbidden (F20), and the mask has no free bit (F19). 0x80 and 0x81 stay readable, and are still written while the signal has no source and the delay is 15 s. The limit of 560 B is unchanged; texts that do not fit are refused with the present error. Measured (0.2): with the longest connection texts and empty topics, 242 B in 0x80, 243 B in 0x81, 246 B in 0x82; eight equal topics fit up to 39 B each, nine up to 34 B. A record already full to 3 B from the limit cannot take the signal: the submission is refused and the stored record stays. The image before this change reads 0x82 as a newer version.

The delay sits beside its source so that an unreadable record loses both. It reaches core 1 in the snapshot of the readings, like `range_unit` (F16).

API: `grid_overrun_topic` and `grid_overrun_delay_s` in the measurements resource. A client that omits them keeps the stored values. `http_inputs` accepts `grid_overrun`. Additive, so `api_version` stays.

Rejected: the installer record (a second record to version); a refactoring of the MQTT record.

### D7. What the user sees, without a longer state document

`shedding.reason` is `overrun_signal`:

- while `shedding.state` is `active` and the signal is on, or its pause still waits;
- in a fallback, while the signal puts the cap below the one of the fallback: its pause with the fallback `min`, and the wait after it. Otherwise the reason of the fallback is shown.

The page would else explain that pause by old meter values (F36). The Charge banner and the Load shedding section name the signal instead, by the sentences that exist for the other reasons: "Paused: the limit exceeded signal. Resumes by itself." If the user, Off or a wait for Start also holds the charge, the banner names the signal and promises no resume.

The worst-case state document is a fallback with the longest reason, `settings_unreadable`, which is longer than `overrun_signal`. So `STATE_BUF` and the OTA reserve do not move (F23). The MQTT topic `shedding_reason` and its Home Assistant sensor get the new value at no cost.

The Measurements row shows Yes or No with its age, which is how a stuck source is found. The measurements document grows to about 2,990 B and still fits (F24, checked in 3.4).

### D8. Interactions

| With | Effect |
|---|---|
| User limit, schedule, Boost, solar | minimum of the caps, as today (F10); Boost does not go around it |
| Solar divert | uses its own inputs; its surplus time restarts after a pause, unchanged |
| Fallbacks | both apply, the lower wins; the signal never starts one |
| Dynamic power limit | unchanged; a reading is compared with the limit in force |
| 6 A minimum, dwell, minimum off time | unchanged; the pause goes through the gate "below minimum" (F12, F13) |
| Vehicle wake, short charge at plug-in | not started during the pause (F12) |
| Session, energy, history | the session goes on, as for any shedding pause |
| Start of `m5-manual-start` during a pause by the signal or its wait | accepted, changes no cap, and waits for it; without a car seen it ends after 60 s, by the rules of that change |
| Badge during the same | accepted as today, changes no cap, and waits; the permission ends after 60 s without a car seen |
| Resume during the same, without `manual-start`, once the start is given, or in place of a badge | refused, as behind any closed gate |
| Charge started while the signal is on | starts at the cap in force, or waits if the signal has paused |
| Firmware update, factory reset | no new rule |

### D9. Room in the web UI

This change comes after `m5-round-figures` and `m5-manual-start`, both on `main`. Probe 0.1 (2026-12-31, on `a04e1d09`) built the prototype and measured it with `tools/ui-size.sh origin/main`:

| | Gzipped |
|---|---|
| Free on `main` (130,955 of 131,072 B) | 117 B |
| Additions: the row, the hint per source, Yes or No, the delay slider, the reason in the section and in the banner, the help topic | +453 B |
| The cuts below | -451 B |
| Free with the change (130,957 B) | 115 B |

The limit does not change. No further cut is needed and none is held in reserve: `setup.follow_late` and `installer.light_hint` are already shortened on `main`. None of the cuts below was made by `m5-manual-start`, so each is counted once. The gains were measured one after the other, in the order of the tables; alone, a cut can give another figure.

Removed, an existing text is used instead:

| Key | Text used instead | Gain |
|---|---|---|
| `shedding.not_confirmed` | `installer.image_not_confirmed` | 58 B |
| `energy.image_not_confirmed` | `installer.image_not_confirmed` | 39 B |
| `shedding.min_paused` | `shedding.banner.paused_min` | 85 B |
| `shedding.paused_house` | `shedding.banner.paused_house` | 22 B |

Shortened:

| Key | English | French | Gain |
|---|---|---|---|
| `installer.image_not_confirmed` | Not possible until this firmware is confirmed. Try again in a few minutes. If it is still refused, restart Nova. | Impossible tant que ce firmware n’est pas confirmé. Réessayez dans quelques minutes. En cas de nouveau refus, redémarrez Nova. | 19 B |
| `shedding.banner.paused_min` | Paused: the last meter values left no room for the car. Waiting for new ones. | En pause : les dernières valeurs du compteur ne laissaient pas de place à la voiture. Nova en attend de nouvelles. | 6 B |
| `shedding.held` | Charging is also off or paused, so it will not restart by itself. On the Charging screen, press Resume, or Switch back to Normal if the mode is Off. | La charge est aussi arrêtée ou en pause : elle ne reprendra pas toute seule. Sur l’écran Charge, appuyez sur Reprendre, ou sur Repasser en mode Normal si le mode est Arrêt. | less than in the probe: the screen is still named |
| `mqtt.invalid_base_topic` | Refused: 1 to 32 characters, no + or #, no / at either end, no leading $, no “homeassistant” first nor “set” last. Measurement topics must not be under it. | Refusé : 1 à 32 caractères, sans + ni #, sans / au début ni à la fin, sans $ au début, ni « homeassistant » en premier, ni « set » en dernier. Les topics de mesure ne doivent pas être dessous. | 14 B |
| `mqtt.try_311` | Some brokers only speak MQTT 3.1.1: try that protocol. | Certains brokers ne parlent que MQTT 3.1.1 : essayez ce protocole. | 17 B |
| `installer.reset_check_failed` | Could not check the charger. Close this window and try again. | Impossible de vérifier la borne. Fermez cette fenêtre et réessayez. | 55 B |
| `installer.invalid_extra_host_names` | Up to four lowercase names of up to 64 characters. No IP address, loopback name or .local name. | Quatre noms au plus, en minuscules, de 64 caractères maximum. Ni adresse IP, ni nom de bouclage, ni nom en .local. | 11 B |
| `installer.invalid_hostname` | Up to 32 characters: lowercase letters, digits, or hyphens inside the name. Not localhost. | 32 caractères maximum : lettres minuscules, chiffres, ou tirets à l’intérieur du nom. Pas localhost. | 19 B |
| `installer.router_hint` | If your router gives Nova a name such as nova-garage.lan, enter it here to use it. | Si votre routeur donne à Nova un nom tel que nova-garage.lan, saisissez-le ici pour l’utiliser. | 15 B |
| `developer.refusal.above_installer_max` | The current exceeds the installer maximum, the cable rating or, while paused, the current Nova applied. | Le courant dépasse le maximum installateur, la capacité du câble ou, en pause, le courant appliqué par Nova. | 42 B |

Two of them are bound by the `web-ui` spec and still satisfy it: `mqtt.invalid_base_topic` says that measurement topics must not be under it (scenario "Base topic refused"), and `shedding.banner.paused_min` says that the last meter values left no room for the car and that charging waits for new ones (scenario "Paused in the 6 A fallback"). This change does not touch `installer.light_hint`, nor `update.error_charge_in_progress`, which the spec wants to say that the upload is refused.

New:

| Key | English | French |
|---|---|---|
| `mqtt.grid_overrun` (row, and headline of the section) | Limit exceeded signal | Signal de dépassement |
| `measurements.hint.grid_overrun` | Optional. ON or OFF. It can only lower the current. | Facultatif. ON ou OFF. Ne peut que baisser le courant. |
| `source.hint_overrun` | Optional. It can only lower the current. | Facultatif. Ne peut que baisser le courant. |
| `measurements.overrun_delay` | Delay before 6 A | Délai avant 6 A |
| `measurements.overrun_delay_hint` | Then a pause, without recent meter values. | Puis une pause, sans valeur récente du compteur. |
| `shedding.why.overrun_signal` | the limit exceeded signal | signal de dépassement |

The two texts of the delay were changed after the probe, for a clearer reading.

Built (5.4, on `8a27c494`): 131,056 B, 16 B free, +101 B over `main`. The difference with the probe is `shedding.held` naming the screen, a signal alone not counting as a measurement source (the note of the MQTT page and the "MQTT is off" notice), and a settings file from before the signal keeping a source set over HTTP. A payload that is not on or off reads "Cannot be read"; the other errors keep their own text, which speaks of no number.

Existing texts carry the rest:

| Where | Key | English | French |
|---|---|---|---|
| Value on, off | `details.yes`, `details.no` | Yes, No | Oui, Non |
| Value that cannot be read | `shedding.input.error` | Unreadable | Illisible |
| Line of the HTTP field | `source.field` | Field grid_overrun, in true/false/null. | Champ grid_overrun, en true/false/null. |
| Banner and section, charge paused | `shedding.banner.paused` | Paused: the limit exceeded signal. Resumes by itself. | Charge en pause : signal de dépassement. Reprise automatique. |
| Banner, charge at 6 A | `shedding.banner.slowed` | Charging at 6 A: the limit exceeded signal. | Charge à 6 A : signal de dépassement. |

In the Load shedding section, the row name takes the place of the state of the meter values and of its cause. The delay is a child of `Source`, so that it shows as soon as a source is chosen, before a topic is typed. Help files and guides are not in the image.

## Failure modes

The steps that act: the message that sets the signal, step 1, step 2, the end of the signal, and the store of the settings. None of the first four writes flash or sends a command: they change a number that the resolver combines by minimum.

| Step | Error | Power cut | Restart request | Concurrent request | Client gone or cancelled | Stale or reordered input |
|---|---|---|---|---|---|---|
| Message received | unreadable: not on, readings still act | signal lost, off until the next live message | same | last message wins; a settings store clears it by revision | an accepted report stays, a report cut before its end changes nothing | retained: dropped. An `OFF` before a late `ON`: on for 900 s at most |
| Step 1, 6 A | `$SC` refused or lost: retried as for any cap | the boot fallback applies, then the readings | the present restart rules; the signal is off until its next live message | user limit or Boost: minimum of the caps | no client involved | a late reading within the limit does not stop it; the first one over the limit cuts and restarts the delay once |
| Step 2, pause without live readings | pause command retried as for any closed gate; an input in error is not live, so it pauses | relay state after a boot by the present rules; signal off | same | a user pause stays after the signal | no client involved; an HTTP meter that stops sending becomes stale, so it pauses | a reading measured before the overrun only delays the pause until it is stale; one over the limit measured before step 1 can pause a charge that 6 A would have kept (D3); none raises the cap |
| End of the signal | an `OFF` lost (QoS 0): the next one, or 900 s | nothing stored | nothing stored | a user pause or another cap still holds; a new `ON` during the wait keeps the pause while it lasts, and starts the wait again only after D without live readings | no client involved | an early `OFF`: 6 A at most if step 1 has passed, then the rise filter, and readings over the limit cut at once |
| Store of the settings | 409 or 422, nothing stored | old or new record, whole | waits for the write, as today | two installers: the revision rule of the resource | the store goes on or is not started, as today | a store clears the signal and the readings of the old settings; a pause by the signal ends at 6 A after the rise filter time |

Three sources of harm remain:

- A false `ON` that is sent again and again: 6 A with live readings, a pause without them. Visible in three places, removed by clearing the source.
- One gap of the meter, or one unreadable reading, once the signal has been on at 6 A for the delay: the charge pauses until the signal goes off, even if the meter is back at once. Accepted: a charge that started again with each return of the meter would open the relay again and again. The help says it.
- A false `OFF`, or a signal that never comes: Nova behaves as today.

## Invariants

Each has a test task.

- **S1** While the signal is on, the shedding cap never rises from one turn to the next.
- **S2** On for D since `start`, the shedding cap is at most 6000 mA within 1000 ms. That is at most 2 × D after the signal came on.
- **S3** From D after step 1 on: in a turn in which a needed input is not live, the shedding cap is 0 within 1000 ms, and it stays 0 while the signal is on. If every needed input has been live since then, the cap is below 6000 mA only if a reading, a retained reading or a fallback had put it there, before or while the signal was on.
- **S4** At every control turn, for the same live and retained readings, `$GG` readings, commanded currents, voltage and settings, the shedding cap with the signal is at most the cap with the signal treated as absent.
- **S5** If the signal is never on, every cap, status and command is identical to the run without this input.
- **S6** A retained message, an error, null, a message older than 900 s or one of an older settings revision is never "on".
- **S7** The signal writes no flash, sends no RAPI command itself, and does not survive a restart.
- **S8** Silence or absence of the signal never gives a fallback, and a refused subscription to it never ends the session.
- **S9** After a pause by the signal, the cap stays 0 for the rise filter time after the end of the signal, and 7 s at least, whatever the readings. It is then at most 6000 mA for the rise filter time again, and 40 s at least. After every other pause during which the signal was on, or that began within a rise filter time of a signal that had passed step 1, the cap is also at most 6000 mA for that long. So `$FE` leaves at 6 A whatever the filter, with one exception: a stop that begins during that time restarts at 6000 mA at most and does not make it longer, so with a filter under 30 s its `$FE` can leave above 6 A, as without this input, once live readings have shown room for a whole filter time (7 s at least). In exchange, after its last wait or its end, a signal holds the cap at 6 A for two of these times at most, the stops apart. An `ON` during that wait that is shorter than D, or with every needed input live from D on, does not move its end beyond its own `OFF`.
- **S10** With every needed input live when the signal comes on, loads that stay constant from that moment, a meter interval below the refresh delay, and a meter lag and a slowing time of the car of at most 7 s together, moving the phase of the meter within its interval does not change whether the charge ends paused or at 6 A.

S4 compares two computations on the same recorded inputs, like the invariant on retained readings. It says nothing about two houses that evolve differently, so the plant does not check it.

## Risks / trade-offs

- [A full 6 kVA supply plus a 7.4 kW car can trip in 24 s, computed] The car is at 6 A after 23 s at most without a reading over the limit, but after 38 s at most if the first such reading comes late and is barely over it (18 s and 28 s with a delay of 10 s). The help and the guide give these figures.
- [The signal trips below the limit set in Nova] If 6 A ends the signal: 6 A after D, end of the signal, rise after the filter, signal again, about one drop every 90 s with the defaults. If 6 A does not end it: 6 A for as long as it is on. The relay does not open in either case while readings are live (measured over one hour with a limit of 12000 W and a signal at 6000 W: no opening with a house of 2000 W and 40 drops, nor with 5500 W and one drop), but the overrun goes on in the second one. The help says that both limits should be the same.
- [A real overrun with a slow meter, or one that has just died] 6 A until the next reading or the refresh delay (D3, "The price").
- [No live readings, fallback `min`, and a signal that comes back each time the car draws 6 A] Each cycle opens the relay. A cycle takes about 132 s with the defaults: 30 s to the pause, 7 s to the end of the signal, 60 s of wait, 30 s of resume dwell, about 5 s to start. That is about 27 an hour, against about 50 without the wait. Measured over one hour (task 2.7): 27 closings, and 53 with a rise filter of 0 and a delay of 10 s. The bound of 29 is for this scenario only.
- [No live readings, fallback `min`, and a house that trips the source by itself] The signal then does not depend on the car, and can come back sooner than 7 s after the stop. Worst cycles found, measured over one hour: 36 closings with the defaults, for a signal 30 s on and 65 s off; 87 with a rise filter of 0 and a delay of 10 s, for 20 s on and 20 s off. It needs a dead meter and such a load for the whole hour. With live readings the signal alone never opens the relay.
- [A signal that flickers faster than the delay] It never lowers the charge: each end starts the delay again. It only prevents rises. Shedding on the readings still acts.
- [A source that sends on change only, with an overrun longer than 15 min] The signal ends. The guide asks for the signal with every meter message.
- [Two senders of the signal] The last message wins, as for the readings. The guide says so.
- [HTTP: an invalid field refuses the whole report, F35] The guide sends the signal in a request of its own, so that a signal that cannot be read does not cost the power reading.
- [The web UI does not fit] Probe 0.1 done: 115 B free. Measured again in 5.4.

## Migration

None on the unit: old records are read and not rewritten. A unit that has stored the signal and rolls back to the previous image after a failed update cannot have written 0x82, because nothing is stored before the image mark (F22). Going back by hand to an older firmware is not supported.

## Open questions

None.
