## Context

The schedule is a pure function of the time: "in a slot or not at every instant", never an edge that is counted. A delay drawn at the edge and kept in memory would break that rule at the first restart.

Reviewed on 2026-12-27 by an `architect` that had not written it; its corrections are in this text.

**Base texts.** This change starts from the specs as they are once `m3-cable-current-detection`, `m3-settings-by-subject` and `m3-controller-installer-tools` are archived, in that order. Two modified requirements take the text of `m3-settings-by-subject`: "Schedule resource" (`local-api`) and "Safety settings are never optional entries" (`config`). The other ones take the text of `openspec/specs/`.

## Facts

L1 = read in Nova's source or covered by its host tests.

| # | Fact | Evidence |
|---|---|---|
| F1 | One table decides from `in_slot`, the goal and the sun option. The goal is a condition of its own. Boost, the sun, a resume and the wait of Nova all read this table | `evse-core/src/charger/decision.rs`, `decide` (L1) |
| F2 | `in_slot` and `next_change` are pure and work on whole minutes; the offsets of a zone are whole minutes too | `evse-core/src/schedule.rs` (L1) |
| F3 | The slots are judged once a minute; the next change is kept from one minute to the next while it is ahead and the clock does not jump | `decision.rs`, `Slotted::follow` (L1) |
| F4 | `next_change` judges up to 504 instants, outside the critical section of the commands. Its time on the chip was never measured | `schedule.rs`; `tests/l2/test_schedule.py`, "command time" (L2). Time on the chip: unverified. No decision rests on it: D6 adds at most one more call at an edge, and none with the option off |
| F5 | The device identifier is the last 3 bytes of the MAC, read from efuse at any moment. Chargers of one batch have neighbouring values | `firmware/esp32/src/storage.rs`, `device_id` (L1); neighbouring values: how a manufacturer gives MAC addresses, unverified, and D2 does not rely on them being apart |
| F6 | `ConfigManager` does not keep the identifier. The charger is built in `control::build` | `config/src/manager.rs`, `load`; `firmware/esp32/src/control.rs` (L1) |
| F7 | `PUT /schedule` takes the whole document, and every field is required: a missing one is 400 | `api/src/dto.rs`, `ScheduleUpdate` (L1) |
| F8 | The user record has one optional entry, number 1. An absent entry reads as its default, an invalid one makes the record unreadable, an older image drops it | `config/src/schema.rs`, "Rules" (L1) |
| F9 | The rule of the optional entries excludes a permission gate, and "waiting for the schedule" is one | the same rules; `config` spec (L1) |
| F10 | The banners of the Charge screen, the MQTT topics and the Home Assistant card take the time of the start from `next_minute` | `web-ui/src/lib/schedule.svelte.ts`; `api/src/mqtt/publish.rs`; `openevse-nova-card/src/view.ts` (L1) |

## Decisions

### D1 The delay is computed, not drawn
Everything is counted in UTC minutes, so a clock change neither shortens a delay nor repeats it. `edge(t)` is today's `next_change`, given as an instant.

- `start(t)`: from `t`, walk back at most `window` minutes while in a slot. The first minute whose previous one is in no slot is the start. None found: no delay.
- `opens(start) = start + mix(seed, start) mod (bound + 1)`, with `bound = min(window, (edge(start) − start) / 2)` in whole minutes, rounded down, or `window` when no edge is ahead.
- In force: in a slot, and `t ≥ opens(start(t))`.
- Next change: during a delay, `opens(start)`; outside the slots, `opens(edge(t))`; otherwise `edge(t)`.

The instant of the start is the key: no local date, nothing to store. The same start gives the same delay on every path.

Rejected: a delay drawn at the start (lost at a restart, or one flash write per slot); a count in local minutes (a slot from 01:50 would pause its own charge when 03:00 becomes 02:00).

### D2 The seed is the device identifier, well mixed
`ChargerConfig` gets `schedule_seed: u32`, 0 by default, set in `control::build` from the identifier (F5, F6). `config` does not change for it. By F5 a sum or a remainder of neighbouring values would give neighbouring delays, so `mix` is the finaliser of splitmix64 on the seed and the start: a few multiplications, no crate.

Predictable is fine here: the aim is to spread starts, not to hide them.

### D3 At most half of the time in the slots
The bound of D1 is half the time from the start to the next moment outside every slot. Slots that touch or overlap count as one run, whatever their number, and the real length counts on the night of a clock change. A window longer than the slot can so never remove the whole charge.

### D4 An optional entry of the user record
`random_start_min`, number 2. An older image drops it and starts at the planned time, which is inside the hours that the user chose. By F9 the rule of the optional entries gets this exception, in the spec and in `schema.rs`.

The entry makes the user record longer, so the flash wears a little faster. Measured (L1) for the largest schedule: 11.9 years with a change every second (12.0 before) and 0.99 year with every mode in every 10 s (1.0 before), both far from any real use. The owner agreed on 2026-12-28 to lower the two floors of the test to 11.8 and 0.98 year. A typical record keeps its 20 years.

### D5 A required member of the document
As every other field (F7): a missing `random_start_min` is 400. Reading it as 0 would turn the option off without a word.

### D6 No cost while nothing changes
With a window of 0, the code path and its cost are those of today. Otherwise, while the next change kept by F3 is ahead, the state of the previous minute still holds: `follow` keeps both, and the walk of D1 runs only at an edge, after a restart, a clock correction or an edit. Slots that cover the whole week have no next change, so they are recomputed every minute as before, now with up to 61 more slot checks; the same holds for a few minutes in the repeated hour.

### D7 `in_slot` says what is in force
During the delay `in_slot` is false and `next_minute` is its end. So the banners, the MQTT topics and the card are right as they are (F10), with no new topic, no new entity and no new text on the Charge screen.

## Invariants

- I1 In force implies in a slot: the option never permits a charge that the slots do not.
- I2 For the same schedule, zone and seed, the answer depends on the instant alone.
- I3 A delay never ends after `bound`, and the end of a slot is the same with and without the option.
- I4 `next_change` is the first instant at which the answer changes.

Each one is a property of task 1.1.

## Failure modes

| Failure | Result |
|---|---|
| Restart, power cut | same delay (I2) |
| Clock unknown | outside every slot, as today |
| Clock corrected during the delay | judged again at the new time |
| Clock change during the delay | real minutes (D1): neither cut short nor repeated |
| Slot or window edited during a charge | the present minute can fall inside a delay: the charge pauses, 60 min at most, as with any edit that takes the present time out of a slot |
| Mode Scheduled chosen, or a Boost that ends, during the delay | the charge waits for the end of the delay |
| Short slot and a goal | less time: the goal may not be reached; the guide says it |
| Older image after a rollback | planned time (D4) |
| Entry out of its range | the user record is unreadable: mode Off, the rule of today |

## Risks / Trade-offs

- [Someone sees no charge at 22:00] → the real time is shown, and the option is off by default.
- [Size of the UI] → one field and two texts per language, about 0.3 kB by an estimate on the present `app.js`, for 909 B left. This change fits the present limit; task 1.6 stops if it does not.
