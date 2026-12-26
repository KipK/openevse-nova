## Context

The schedule is a pure function of the time: "in a slot or not at every instant", never an edge that is counted. A delay drawn at the edge and kept in memory would break that rule at the first restart.

## Decisions

### D1 The delay is computed, not drawn
`delay = hash(charger seed, local date of the start, minute of the start) mod (window + 1)`, in whole minutes, with the window reduced to half the slot. The same start always gives the same delay, on every path, with nothing to store. The seed is the device identifier: two chargers differ, a restart does not. Predictable is fine here: the aim is to spread starts, not to hide them.

### D2 Only a real start is delayed
A start counts if the minute before it is in no slot. This handles slots that touch or overlap, and a full week. `in_slot` becomes "in a slot and not inside the delay of a start". `next_change` uses the same function, so the time shown is the time applied.

### D3 The half-slot bound
A window longer than the slot could remove the whole charge.

### D4 A comfort entry
`random_start_min` is an optional entry of the user record. An older image ignores it and starts at the planned time.

### D5 An absent member means 0
The `PUT` replaces the whole schedule today; the new member follows that rule.

## Failure modes

| Failure | Result |
|---|---|
| Restart, power cut | same delay (D1) |
| Clock unknown | outside every slot, as today |
| Clock corrected during the delay | judged again at the new time |
| Change to summer time during the delay | the delay is counted in real minutes from the start of the slot |
| Slot moved by the user | another start, so another delay |

## Risks / Trade-offs

- [Someone sees no charge at 22:00] → the real time is shown, and the option is off by default.
- [`next_change` costs more] → at most six slots; its present time budget is checked again.
